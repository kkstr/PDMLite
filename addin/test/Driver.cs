// Drives the add-in's real code in a hidden SOLIDWORKS against a temporary vault. See run.ps1.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Test
{
    /// <summary>Answers the add-in's questions.</summary>
    class Robot : IUser
    {
        public string Pick;
        public readonly List<string> Told = new List<string>();
        public void Tell(string message) { Told.Add(message); }
        /// <summary>The answer to yes-or-no questions, and the last of them.</summary>
        public bool Yes = true;
        public string Confirmed = "";
        public bool Confirm(string question) { Confirmed = question; return Yes; }
        public bool Discard(string question, string action) { return Confirm(question); }
        /// <summary>What was asked last, before the answers.</summary>
        public string Offered = "";
        /// <summary>Names to leave out. The rest stays as it was proposed.</summary>
        public string LeaveOut = "";
        public bool Keep;

        /// <summary>Set to answer the next questions with Cancel.</summary>
        public bool Cancel;
        /// <summary>The change of state to choose when asked which.</summary>
        public string Step;
        public string PickStep(string about, IList<string> names) { return names.Contains(Step) ? Step : null; }

        public bool Ask(FileQuestion question)
        {
            Offered = string.Join(", ", question.Files.ConvertAll(f => (f.Ticked ? "+" : "-") + f.Status.Name));
            if (Cancel) return false;
            // Dates are filled in already, and initials are the user's own to type.
            foreach (AskField field in question.Fields) if (field.Value == "") field.Value = "tt";
            foreach (FileChoice file in question.Files) if (LeaveOut.Contains(file.Status.Name)) file.Ticked = false;
            question.Comment = "From the test: Ø10 ±0.05";
            question.KeepCheckedOut = Keep;
            question.Replace = Replace && question.CanReplace;
            return true;
        }

        public string PickFile(Helper helper) { return Pick; }

        /// <summary>Whether to replace the latest version.</summary>
        public bool Replace;

        public string NewName, NewFolder, Updated;

        public bool AskName(RelocationQuestion question)
        {
            question.NewName = NewName ?? question.FileName;
            question.Folder = NewFolder ?? question.OldFolder;
            Updated = string.Join(", ", question.Users().ConvertAll(user => user.Text("name")));
            return true;
        }
    }

    static partial class Driver
    {
        static ISldWorks _sw;
        static int _failed;

        static void Check(string what, bool passed, string detail)
        {
            if (!passed) _failed++;
            Console.WriteLine((passed ? "PASS   " : "FAIL   ") + what + (passed || detail == "" ? "" : ": " + detail));
        }

        static void Equal(string what, object expected, object actual)
        {
            Check(what, Equals(expected, actual), "expected " + expected + ", got " + actual);
        }

        /// <summary>The whole way to released, as the workflow of a new vault has it.</summary>
        static void Release(VaultActions actions, IList<string> files)
        {
            if (Old) { actions.Do("release", files); return; }
            actions.Do("step:Check", files);
            actions.Do("step:Approve", files);
            actions.Do("step:Release", files);
        }

        /// <summary>
        /// The server is from before the workflow and variables. Then release is one action, nothing is written into files at
        /// check-in or release, and what needs the newer server is left out.
        /// </summary>
        static bool Old;

        static string NewRevision { get { return Old ? "new-revision" : "step:New Revision"; } }

        static void Refused(string what, string reason, Action action)
        {
            try { action(); Check(what, false, "it was allowed"); }
            catch (VaultException ex) { Check(what, ex.Message.Contains(reason), ex.Message); }
        }

        /// <summary>The version of a new part once its number is in it. An older server can only add one for that.</summary>
        static int Numbered { get { return Old ? 2 : 1; } }

        const string RealHelper = "PDMLITE_TEST_HELPER";
        /// <summary>The helper command that fails instead, if it is not that one.</summary>
        const string FailsOn = "PDMLITE_TEST_FAILS";

        /// <summary>
        /// Stands in for pdm-helper.exe, and passes everything on to it, except that the second one, which adds a part
        /// number fails. That is the only way to see what the add-in makes of it.
        /// </summary>
        static int FailingHelper(string[] args)
        {
            MemoryStream input = new MemoryStream();
            Console.OpenStandardInput().CopyTo(input);
            Stream output = Console.OpenStandardOutput();
            string fails = Environment.GetEnvironmentVariable(FailsOn);
            string[] one = (fails ?? "").Split(':');
            // Told apart by the name of the file: "check-in:Part.SLDPRT".
            if (one.Length == 2 ? args[0] == one[0] && Encoding.UTF8.GetString(input.ToArray()).Contains(one[1] + "\",\"comment") : fails != null ? args[0] == fails : args[0] == "overwrite" || args[0] == "check-in" && Encoding.UTF8.GetString(input.ToArray()).Contains("Part number added"))
            {
                byte[] error = Encoding.UTF8.GetBytes("{\"error\":\"made to fail by the test\"}");
                output.Write(error, 0, error.Length);
                return 1;
            }
            ProcessStartInfo start = new ProcessStartInfo(Environment.GetEnvironmentVariable(RealHelper), "\"" + string.Join("\" \"", args) + "\"")
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true, RedirectStandardOutput = true,
            };
            using (Process process = Process.Start(start))
            {
                input.WriteTo(process.StandardInput.BaseStream);
                process.StandardInput.Close();
                process.StandardOutput.BaseStream.CopyTo(output);
                process.WaitForExit();
                return process.ExitCode;
            }
        }

        [STAThread]
        static int Main(string[] args)
        {
            // Given a helper and a folder, this is the test. Otherwise it was started as the helper.
            if (Environment.GetEnvironmentVariable(RealHelper) != null) return FailingHelper(args);
            try
            {
                _sw = (ISldWorks)Activator.CreateInstance(Type.GetTypeFromProgID("SldWorks.Application"));
                for (int i = 0; i < 600 && !_sw.StartupProcessCompleted; i++) Thread.Sleep(100);
                _sw.Visible = false;
                _sw.UserControl = false;
                // run.ps1 watches this process's memory.
                File.WriteAllText(Path.Combine(Path.GetDirectoryName(args[1]), "solidworks.pid"), _sw.GetProcessID().ToString());
                Console.WriteLine("SOLIDWORKS " + _sw.RevisionNumber());
                Old = new Helper(args[0]).ServerList("/variables") == null;
                Console.WriteLine(Old ? "An older server." : "A server with variables and workflow.");
                string suite = args.Length > 2 ? args[2] : "all";
                if (suite == "all" || suite == "basic")
                {
                    Test(new Helper(args[0]), args[1]);
                    NumberNotAdded(new Helper(args[0]), args[0], args[1]);
                    NothingIsLost(new Helper(args[0]), args[1]);
                    Exports(args[1]);
                }
                if (suite != "basic" && !Old) Edges(new Helper(args[0]), args[0], args[1], suite == "all" || suite == "edges" ? "" : suite);
            }
            catch (Exception ex) { Check("Finished without an error", false, ex.ToString()); }
            finally { if (_sw != null) { _sw.CloseAllDocuments(true); _sw.ExitApp(); } }
            Console.WriteLine(_failed == 0 ? "ALL PASSED" : _failed + " FAILED");
            return _failed == 0 ? 0 : 1;
        }

        static void Test(Helper helper, string folder)
        {
            Robot user = new Robot();
            VaultActions actions = new VaultActions(_sw, helper, user);
            string partPath = Path.Combine(folder, "Test part.SLDPRT");
            string assemblyPath = Path.Combine(folder, "Test assembly.SLDASM");
            string drawingPath = Path.Combine(folder, "Test drawing.SLDDRW");

            Refused("Nothing open is explained", "Open a part", delegate { actions.Do("check-out", null); });
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Refused("An unsaved file is explained", "Save the file", delegate { actions.Do("check-in", null); });
            Block(part);
            CadFile file = new CadFile(_sw, part);
            file.WriteProperty("Description", "Bracket Ø10");
            SaveAs(part, partPath);
            Refused("A file outside the vault can't be checked out", "not in the vault", delegate { actions.Do("check-out", null); });

            user.Told.Clear();
            actions.Do("check-in", null);
            Answer status = helper.Run("status", partPath);
            Equal("The part is added, and stored again with its number", Numbered, status.Part("file").Number("latest_version"));
            Equal("The part number is in the file from the start", "P-00001", Property(part, "Part Number"));
            List<Answer> versions = helper.Run("details", "Test part.SLDPRT").List("versions");
            if (Old) Equal("Version 2 says why it is there", "Part number added", versions[0].Text("comment"));
            Equal("Version 1 keeps the comment", "From the test: Ø10 ±0.05", versions[versions.Count - 1].Text("comment"));
            // The block has no material, so the one thing to say is that it has no weight.
            if (Old) Check("Adding needs no note", user.Told.Count == 0, string.Join("; ", user.Told));
            else Check("No material, no weight, and it says why", user.Told.Count == 1 && user.Told[0].Contains("no material"), string.Join("; ", user.Told));
            Equal("No weight on the card", "", status.Part("card").Part("fields").Text("Weight"));
            if (!Old)
            {
                Equal("The number is in PartNo too", "P-00001", Property(part, "PartNo"));
                Check("Who drew it and when are filled in", Property(part, "DrawnBy") != "" && Property(part, "DateOfDrawing") != "", "");
            }
            Equal("The card is read from the part", "Bracket Ø10", status.Part("card").Part("fields").Text("Description"));
            Equal("The local copy matches", Numbered, status.Number("local_version"));
            Check("SOLIDWORKS now has it read-only", part.IsOpenedReadOnly(), "");
            Check("So has Windows", new FileInfo(partPath).IsReadOnly, "");
            Refused("Check-in needs a check-out", "not checked out", delegate { actions.Do("check-in", null); });

            actions.Do("check-out", null);
            Check("Checked out, SOLIDWORKS has it editable", !part.IsOpenedReadOnly(), "");
            file.WriteProperty("Description", "Changed");
            file.WriteProperty("Material", "S355");
            actions.Do("check-in", null);
            status = helper.Run("status", partPath);
            Equal("Checking in makes the next version", Numbered + 1, status.Part("file").Number("latest_version"));
            Equal("The card follows the part", "Changed", status.Part("card").Part("fields").Text("Description"));
            Equal("The material is on the card", "S355", status.Part("card").Part("fields").Text("Material"));
            Equal("The part keeps its number", "P-00001", Property(part, "Part Number"));
            Equal("So is the revision", "0", Property(part, "Revision"));
            if (!Old)
            {
                actions.Do("check-out", null);
                file.WriteProperty("Description", "Replaced");
                user.Replace = true;
                actions.Do("check-in", null);
                user.Replace = false;
                status = helper.Run("status", partPath);
                Equal("Replacing adds no version", 2, status.Part("file").Number("latest_version"));
                Equal("And the card follows", "Replaced", status.Part("card").Part("fields").Text("Description"));
                Check("And SOLIDWORKS has it read-only", part.IsOpenedReadOnly() && status.Number("local_version") == 2, "");
            }

            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)assembly).AddComponent5(partPath, 0, "", false, "", 0, 0, 0);
            ((IAssemblyDoc)assembly).AddComponent5(partPath, 0, "", false, "", 0.1, 0, 0);
            SaveAs(assembly, assemblyPath);
            Dictionary<string, int> used = new CadFile(_sw, assembly).ReadReferences();
            Check("The assembly uses the part twice", used.Count == 1 && used.ContainsKey(partPath) && used[partPath] == 2,
                string.Join(", ", used));
            actions.Do("check-in", null);
            Equal("The assembly has its number too", "P-00002", Property(assembly, "Part Number"));
            Equal("And as many versions", Numbered, helper.Run("status", assemblyPath).Part("file").Number("latest_version"));
            if (!Old)
            {
                Answer bound = helper.About(new[] { partPath }, "overwritable")[0];
                Check("The part it uses can't be replaced any more", bound.Text("reason").Contains("Test assembly.SLDASM"), bound.Text("reason"));
            }
            if (!Old) Refused("Nothing is released before it is checked and approved", "In Work", delegate { actions.Do("step:Release", null); });
            user.Cancel = true;
            actions.Do(Old ? "release" : "step:Check", null);
            user.Cancel = false;
            Equal("But its parts are offered with it", "+Test assembly.SLDASM, +Test part.SLDPRT", user.Offered);
            Several(helper, user, actions, folder);

            IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            // The view name is translated in some languages, so fall back to the current view.
            Check("The drawing has a view of the part",
                ((IDrawingDoc)drawing).CreateDrawViewFromModelView3(partPath, "*Front", 0.15, 0.15, 0) != null ||
                ((IDrawingDoc)drawing).CreateDrawViewFromModelView3(partPath, "*Current", 0.15, 0.15, 0) != null, "");
            SaveAs(drawing, drawingPath);
            used = new CadFile(_sw, drawing).ReadReferences();
            Check("The drawing uses the part", used.Count == 1 && used.ContainsKey(partPath), string.Join(", ", used));
            actions.Do("check-in", null);
            Equal("The drawing shows the part's number", "P-00001", helper.Run("status", drawingPath).Part("card").Text("part_number"));
            if (!Old)
            {
                Equal("The drawing took PartNo from the part", "P-00001", Property(drawing, "PartNo"));
                Equal("The drawing is marked", "NOT RELEASED", Property(drawing, "Watermark"));
            }

            foreach (string path in new[] { partPath, assemblyPath, drawingPath })
            {
                Activate(path);
                Release(actions, null);
                Equal("Released: " + Path.GetFileName(path), "released", helper.Run("status", path).Part("file").Text("state"));
                if (Old) continue;
                // Releasing closes the file and opens what the vault now holds.
                IModelDoc2 written = (IModelDoc2)_sw.GetOpenDocumentByName(path);
                Check("Released: open again, read-only", written != null && written.IsOpenedReadOnly(), "");
                foreach (string property in new[] { "CheckedBy", "ApprovedBy" })
                    Equal("Released: " + property + " is in " + Path.GetFileName(path), "TT", Property(written, property));
                Check("Released: and the dates", Property(written, "CheckedDate") != "" && Property(written, "ApprovedDate") != "", "");
                Equal("Released: the revision is in it", "0", Property(written, "Revision"));
                if (path == drawingPath) Equal("Released: the drawing's mark is gone", "", Property(written, "Watermark"));
                else if (path == partPath) { part = written; file = new CadFile(_sw, part); }
            }
            Refused("A released file can't be checked out", "Released", delegate { actions.Do("check-out", null); });

            Activate(partPath);
            actions.Do(NewRevision, null);
            actions.Do("check-out", null);
            if (!Old)
            {
                actions.Do("check-in", null);
                foreach (string property in new[] { "CheckedBy", "CheckedDate", "ApprovedBy", "ApprovedDate" })
                    Equal("New revision: " + property + " is no longer in the file", "", Property(part, property));
                Equal("New revision: it shows the next one", "1", Property(part, "Revision"));
                actions.Do("check-out", null);
            }
            file.WriteProperty("Description", "Never checked in");
            file.Save();
            user.Told.Clear();
            actions.Do("undo-check-out", null);
            Check("Changes left behind are explained", user.Told.Count == 1 && user.Told[0].Contains("changed copy"), string.Join("; ", user.Told));

            FromExplorer(helper, folder, partPath);
            if (!Old)
            {
                WeightsAreLeft(helper, folder);
                ReleaseFails(helper, folder);
            }

            // Everything is lost locally, and comes back from the vault.
            _sw.CloseAllDocuments(true);
            part = null; assembly = null; drawing = null; file = null;
            foreach (string path in new[] { partPath, assemblyPath, drawingPath })
            {
                File.SetAttributes(path, FileAttributes.Normal);
                File.Delete(path);
            }
            user.Pick = "Test assembly.SLDASM";
            actions.OpenFromVault();
            Equal("The assembly opens from the vault", assemblyPath, actions.ActivePath());
            IModelDoc2 opened = (IModelDoc2)_sw.ActiveDoc;
            Check("Read-only", opened.IsOpenedReadOnly(), "");
            used = new CadFile(_sw, opened).ReadReferences();
            Check("With its part, twice", File.Exists(partPath) && used.ContainsKey(partPath) && used[partPath] == 2, string.Join(", ", used));
            FileStatus shown = helper.Overview(new[] { assemblyPath })[0];
            Equal("The panel's texts", "2/2 Released 0 P-00002 released", string.Join(" ", shown.Version, shown.State, shown.Revision, shown.PartNumber, shown.Badge));
            FileNode tree = actions.ActiveTree();
            Check("The panel's tree", tree.Children.Count == 1 && tree.Children[0].Path == partPath, "");
            WhileOpen(helper, partPath);
            Renamed(helper, folder);
        }

        /// <summary>Every kind of action, on sheet metal, a drawing, other parts and an assembly. Needs no server.</summary>
        static void Exports(string folder)
        {
            _sw.CloseAllDocuments(true);
            string root = Path.Combine(folder, "Exports test");
            Directory.CreateDirectory(root);
            string sheet = Path.Combine(root, "Bracket sheet.SLDPRT"), drawing = Path.Combine(root, "Bracket sheet.SLDDRW");
            string solid = Path.Combine(root, "Solid.SLDPRT"), two = Path.Combine(root, "Two bodies.SLDPRT"), both = Path.Combine(root, "Both.SLDASM");

            IModelDoc2 doc = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Sketch(doc);
            // An open L, so that the flange has a bend.
            doc.SketchManager.CreateLine(0, 0.03, 0, 0, 0, 0);
            doc.SketchManager.CreateLine(0, 0, 0, 0.05, 0, 0);
            Check("Made sheet metal", doc.FeatureManager.InsertSheetMetalBaseFlange2(0.001, false, 0.001, 0.04, 0.01, false, 0, 0, 1, null,
                false, 0, 0.0001, 0.0001, 0.5, true, false, true, true) != null, "");
            SaveAs(doc, sheet);
            IModelDoc2 page = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            if (((IDrawingDoc)page).CreateDrawViewFromModelView3(sheet, "*Front", 0.15, 0.15, 0) == null)
                ((IDrawingDoc)page).CreateDrawViewFromModelView3(sheet, "*Current", 0.15, 0.15, 0);
            SaveAs(page, drawing);
            doc = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(doc);
            SaveAs(doc, solid);
            doc = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Sketch(doc);
            doc.SketchManager.CreateCornerRectangle(0, 0, 0, 0.02, 0.02, 0);
            doc.SketchManager.CreateCornerRectangle(0.04, 0, 0, 0.06, 0.02, 0);
            int blind = (int)swEndConditions_e.swEndCondBlind;
            Check("Made two bodies", doc.FeatureManager.FeatureExtrusion3(true, false, false, blind, blind, 0.01, 0, false, false, false, false, 0, 0,
                false, false, false, false, true, true, true, (int)swStartConditions_e.swStartSketchPlane, 0, false) != null, "");
            SaveAs(doc, two);
            doc = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)doc).AddComponent5(solid, 0, "", false, "", 0, 0, 0);
            ((IAssemblyDoc)doc).AddComponent5(two, 0, "", false, "", 0.1, 0, 0);
            SaveAs(doc, both);
            _sw.CloseAllDocuments(true);

            swUserPreferenceToggle_e binary = swUserPreferenceToggle_e.swSTLBinaryFormat;
            bool before = _sw.GetUserPreferenceToggle((int)binary);
            _sw.SetUserPreferenceToggle((int)binary, false);
            int step = _sw.GetUserPreferenceIntegerValue((int)swUserPreferenceIntegerValue_e.swStepAP);
            int units = _sw.GetUserPreferenceIntegerValue((int)swUserPreferenceIntegerValue_e.swExportStlUnits);
            try
            {
                Made(drawing, "pdf");
                foreach (string model in new[] { sheet, solid, two, both })
                {
                    Made(model, "step");
                    Made(model, "stl");
                }
                string flat = Made(sheet, "dxf_flat"), bend = Made(sheet, "dxf_bend");
                Check("Export: bend lines add to the flat pattern", flat != null && bend != null && new FileInfo(bend).Length > new FileInfo(flat).Length, "");
                foreach (string model in new[] { solid, two })
                {
                    try { Made(model, "dxf_flat"); Check("Export: no flat pattern of " + Path.GetFileName(model), false, "it made one"); }
                    catch (SkippedException ex) { Equal("Export: skipped, " + Path.GetFileName(model), "Not sheet metal.", ex.Message); }
                }
                Check("Export: STL settings are put back", !_sw.GetUserPreferenceToggle((int)binary) &&
                    units == _sw.GetUserPreferenceIntegerValue((int)swUserPreferenceIntegerValue_e.swExportStlUnits), "");
                Equal("Export: the STEP setting too", step, _sw.GetUserPreferenceIntegerValue((int)swUserPreferenceIntegerValue_e.swStepAP));
                Check("Export: nothing is left open", _sw.GetDocumentCount() == 0, _sw.GetDocumentCount().ToString());
            }
            finally { _sw.SetUserPreferenceToggle((int)binary, before); }
        }

        static void Sketch(IModelDoc2 doc)
        {
            IFeature plane = doc.FirstFeature() as IFeature;
            while (plane != null && plane.GetTypeName2() != "RefPlane") plane = plane.GetNextFeature() as IFeature;
            plane.Select2(false, 0);
            doc.SketchManager.InsertSketch(true);
        }

        /// <summary>Does the action as a job would, and returns what it made.</summary>
        static string Made(string file, string kind)
        {
            Dictionary<string, object> action = new Dictionary<string, object> { { "kind", kind }, { "name_pattern", "{name}_R{revision}_" + kind }, { "options", new Dictionary<string, object>() } };
            Dictionary<string, object> job = new Dictionary<string, object> { { "action", action }, { "revision", 0 }, { "version", 1 } };
            string made = new Exporter(_sw).Make(new Answer(new Dictionary<string, object>
                { { "job", job }, { "file", file }, { "folder", Path.GetDirectoryName(file) }, { "part_number", "P-1" } }));
            Check("Export: " + kind + " of " + Path.GetFileName(file), File.Exists(made) && new FileInfo(made).Length > 0, made);
            string onDisk = Path.GetFileName(Directory.GetFiles(Path.GetDirectoryName(made), Path.GetFileName(made))[0]);
            Equal("Export: named as the pattern says", Path.GetFileNameWithoutExtension(file) + "_R0_" + kind + "." + (kind.StartsWith("dxf") ? "dxf" : kind), onDisk);
            return made;
        }

        /// <summary>A weight typed into a part without a material, and one linked to the mass, are not replaced.</summary>
        static void WeightsAreLeft(Helper helper, string folder)
        {
            _sw.CloseAllDocuments(true);
            Robot user = new Robot();
            VaultActions actions = new VaultActions(_sw, helper, user);
            foreach (string name in new[] { "Typed weight", "Linked weight", "Linked weight, steel" })
            {
                string path = Path.Combine(folder, name + ".SLDPRT");
                IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
                Block(part);
                bool steel = name.EndsWith("steel"), typed = name.StartsWith("Typed");
                if (steel) ((IPartDoc)part).SetMaterialPropertyName2("", "SOLIDWORKS Materials", "Plain Carbon Steel");
                SaveAs(part, path);
                string written = typed ? "12.5" : "\"SW-Mass@" + Path.GetFileName(path) + "\"";
                new CadFile(_sw, part).WriteProperty("Weight", written);
                user.Told.Clear();
                actions.Do("check-in", new[] { path });
                string value, resolved, told = string.Join("; ", user.Told);
                bool wasResolved, linked;
                part.Extension.get_CustomPropertyManager("").Get6("Weight", false, out value, out resolved, out wasResolved, out linked);
                Equal(name + ": the property is as it was", written, value);
                string card = helper.Run("status", path).Part("card").Part("fields").Text("Weight");
                Check(name + ": the card goes by the mass", steel ? card.Length > 0 && card != "0.000" : card == "", card);
                Check(name + ": and it says so where it should", steel ? !told.Contains("eight") : told.Contains(typed ? "was left" : "made-up"), told);
            }
        }

        /// <summary>A release that can't write into one of its files releases nothing, unless the user says to go without.</summary>
        static void ReleaseFails(Helper helper, string folder)
        {
            _sw.CloseAllDocuments(true);
            Robot user = new Robot();
            VaultActions actions = new VaultActions(_sw, helper, user);
            string part = Path.Combine(folder, "Halfway part.SLDPRT"), assembly = Path.Combine(folder, "Halfway assembly.SLDASM");
            IModelDoc2 block = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(block);
            SaveAs(block, part);
            IModelDoc2 made = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)made).AddComponent5(part, 0, "", false, "", 0, 0, 0);
            SaveAs(made, assembly);
            actions.Do("check-in", new[] { assembly });
            actions.Do("step:Check", new[] { assembly });
            actions.Do("step:Approve", new[] { assembly });
            string[] paths = { part, assembly };
            string before = string.Join(" ", helper.Overview(paths).ConvertAll(s => s.State + " " + s.Version));

            // The part is written first. Then the assembly can't be, because the part is not where it says.
            _sw.CloseAllDocuments(true);
            string aside = part + ".aside";
            File.Move(part, aside);
            user.Yes = false;
            try { Refused("Halfway: nothing is released", "Nothing was released", delegate { actions.Do("step:Release", new[] { assembly }); }); }
            finally { File.Move(aside, part); }
            Check("Halfway: it was asked", user.Confirmed.Contains("aren't on this computer"), user.Confirmed);
            Equal("Halfway: and the vault is as it was", before, string.Join(" ", helper.Overview(paths).ConvertAll(s => s.State + " " + s.Version)));

            user.Yes = true;
            user.Confirmed = "";
            actions.Do("step:Release", new[] { assembly });
            Check("Halfway: tried again, both are released", helper.Overview(paths).TrueForAll(s => s.State == "Released") && user.Confirmed == "", user.Confirmed);
        }

        /// <summary>The versions of other files that use the latest version of one, as "name version".</summary>
        static string UsedBy(Helper helper, string name)
        {
            List<string> users = helper.Run("details", name).List("where_used").ConvertAll(u => u.Text("name") + " " + u.Text("version"));
            users.Sort(StringComparer.Ordinal);
            return string.Join(", ", users);
        }

        /// <summary>The second check-in of a new part fails. The first is stored, and the user is told how things stand.</summary>
        static void NumberNotAdded(Helper helper, string program, string folder)
        {
            _sw.CloseAllDocuments(true);
            Robot user = new Robot();
            string path = Path.Combine(folder, "Unnumbered.SLDPRT");
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            SaveAs(part, path);
            Environment.SetEnvironmentVariable(RealHelper, program);
            try
            {
                VaultActions failing = new VaultActions(_sw, new Helper(Process.GetCurrentProcess().MainModule.FileName), user);
                failing.Do("check-in", null);
            }
            finally { Environment.SetEnvironmentVariable(RealHelper, null); }
            string told = string.Join("; ", user.Told);
            Check("No number: a note, not an error", user.Told.Count == 1 && told.Contains("Unnumbered.SLDPRT is stored") && told.Contains("made to fail"), told);
            Check("No number: and it says the file is checked out", told.Contains("left checked out"), told);
            FileStatus status = helper.Overview(new[] { path })[0];
            Check("No number: version 1 is stored and checked out", status.HeldHere && status.Latest == 1, status.Version);
            Check("No number: and editable", !part.IsOpenedReadOnly(), "");
            new VaultActions(_sw, helper, user).Do("check-in", null);
            status = helper.Overview(new[] { path })[0];
            Equal("No number: checking in again stores it", "2/2 " + status.PartNumber, status.Version + " " + Property(part, "Part Number"));
        }

        /// <summary>Unsaved changes in files that aren't checked out, and other files with the same name.</summary>
        static void NothingIsLost(Helper helper, string folder)
        {
            _sw.CloseAllDocuments(true);
            Robot user = new Robot();
            VaultActions actions = new VaultActions(_sw, helper, user);
            string part = Path.Combine(folder, "Kept.SLDPRT"), assembly = Path.Combine(folder, "Kept assembly.SLDASM");
            string aside = Path.Combine(Path.GetTempPath(), "pdmlite-kept-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(aside);
            IModelDoc2 doc = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(doc);
            SaveAs(doc, part);
            IModelDoc2 made = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)made).AddComponent5(part, 0, "", false, "", 0, 0, 0);
            SaveAs(made, assembly);
            actions.Do("check-in", new[] { part });
            actions.Do("check-in", new[] { assembly });

            // An old copy of the part, and a newer version in the vault.
            _sw.CloseAllDocuments(true);
            string old = Path.Combine(aside, "old.SLDPRT");
            File.Copy(part, old);
            actions.Do("check-out", new[] { part });
            actions.Open(part);
            new CadFile(_sw, (IModelDoc2)_sw.ActiveDoc).WriteProperty("Description", "Newer");
            actions.Do("check-in", new[] { part });
            Action putOldBack = delegate
            {
                _sw.CloseAllDocuments(true);
                File.SetAttributes(part, FileAttributes.Normal);
                File.Copy(old, part, true);
                File.SetAttributes(part, FileAttributes.ReadOnly);
            };
            Func<IModelDoc2> loaded = delegate { return (IModelDoc2)_sw.GetOpenDocumentByName(part); };
            Action change = delegate
            {
                new CadFile(_sw, loaded()).WriteProperty("Description", "Only in memory");
                loaded().SetSaveFlag();
            };

            putOldBack();
            actions.Open(part);
            change();
            string before = helper.Overview(new[] { part })[0].Version;
            user.Yes = false;
            foreach (string action in new[] { "check-out", "get-latest" })
            {
                user.Confirmed = "";
                actions.Do(action, new[] { part });
                Check("Unsaved, " + action + ": asked first, by name", user.Confirmed.Contains("Kept.SLDPRT"), user.Confirmed);
                Equal("Unsaved, " + action + ": no keeps the change", "Only in memory", Property(loaded(), "Description"));
                FileStatus status = helper.Overview(new[] { part })[0];
                Check("Unsaved, " + action + ": and nothing else happens", !status.HeldHere && status.Version == before, status.Version);
            }

            putOldBack();
            actions.Open(assembly);
            change();
            user.Confirmed = "";
            actions.Do("get-latest", new[] { assembly });
            Check("Unsaved in a component: asked", user.Confirmed.Contains("Kept.SLDPRT"), user.Confirmed);
            Equal("Unsaved in a component: kept", "Only in memory", Property(loaded(), "Description"));

            user.Yes = true;
            actions.Do("get-latest", new[] { assembly });
            Equal("Unsaved: yes gets the vault's version", "Newer", Property(loaded(), "Description"));

            // Nothing newer in the vault, so checking out has nothing to reload.
            _sw.CloseAllDocuments(true);
            actions.Open(part);
            change();
            user.Confirmed = "";
            actions.Do("check-out", new[] { part });
            Equal("Unsaved, current: check-out asks nothing", "", user.Confirmed);
            Equal("Unsaved, current: and keeps the change", "Only in memory", Property(loaded(), "Description"));

            // Another file with the same name, somewhere else.
            string other = Path.Combine(aside, "Kept.SLDPRT");
            File.Copy(old, other);
            before = helper.Overview(new[] { part })[0].Version;
            foreach (string action in new[] { "check-in", "undo-check-out" })
                Refused("Another copy: " + action + " is refused", "not the vault's copy", delegate { actions.Do(action, new[] { other }); });
            FileStatus kept = helper.Overview(new[] { part })[0];
            Check("Another copy: the check-out stays", kept.HeldHere && kept.Version == before, kept.Version);
            actions.Do("undo-check-out", new[] { part });

            // A new file from outside the vault folder is still stored twice, with its number.
            _sw.CloseAllDocuments(true);
            string outside = Path.Combine(aside, "From outside.SLDPRT");
            IModelDoc2 fresh = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(fresh);
            SaveAs(fresh, outside);
            user.Told.Clear();
            actions.Do("check-in", new[] { outside });
            Equal("Added from outside: stored with its number", Numbered, helper.Run("status", outside).Part("file").Number("latest_version"));
            Check("Added from outside: nothing to complain about but weights", user.Told.TrueForAll(t => t.Contains("no material")), string.Join("; ", user.Told));
            _sw.CloseAllDocuments(true);
        }

        /// <summary>A part with a drawing, in an assembly inside another assembly, gets a new name and folder.</summary>
        static void Renamed(Helper helper, string folder)
        {
            _sw.CloseAllDocuments(true);
            Robot user = new Robot();
            VaultActions actions = new VaultActions(_sw, helper, user);
            Func<string, string> at = delegate(string name) { return Path.Combine(folder, name); };
            string part = at("Arm.SLDPRT"), other = at("Pin.SLDPRT"), sub = at("Lever.SLDASM"), top = at("Pedal.SLDASM"), drawing = at("Arm.SLDDRW");
            foreach (string path in new[] { part, other })
            {
                IModelDoc2 block = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
                Block(block);
                SaveAs(block, path);
            }
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            IComponent2 first = ((IAssemblyDoc)assembly).AddComponent5(part, 0, "", false, "", 0, 0, 0);
            IComponent2 second = ((IAssemblyDoc)assembly).AddComponent5(other, 0, "", false, "", 0.2, 0, 0);
            ((IAssemblyDoc)assembly).AddComponent5(part, 0, "", false, "", 0.4, 0, 0);
            Mate(assembly, first, second);
            SaveAs(assembly, sub);
            Equal("Rename: the assembly has a mate", 1, Mates(assembly));
            IModelDoc2 outer = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)outer).AddComponent5(sub, 0, "", false, "", 0, 0, 0);
            SaveAs(outer, top);
            IModelDoc2 sheet = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            if (((IDrawingDoc)sheet).CreateDrawViewFromModelView3(part, "*Front", 0.15, 0.15, 0) == null)
                ((IDrawingDoc)sheet).CreateDrawViewFromModelView3(part, "*Current", 0.15, 0.15, 0);
            SaveAs(sheet, drawing);
            Activate(top);
            actions.Do("check-in", null);
            Release(actions, null);
            Activate(drawing);
            actions.Do("check-in", null);
            Activate(top);

            // Everything is open, as it would be at work.
            user.NewName = "Ærm 2.SLDPRT";
            user.NewFolder = @"Projects\Pedal box";
            string newFolder = Path.Combine(folder, "Projects", "Pedal box");
            string newPart = Path.Combine(newFolder, "Ærm 2.SLDPRT"), newDrawing = Path.Combine(newFolder, "Ærm 2.SLDDRW");
            user.Told.Clear();
            actions.Do("rename", new[] { part });
            Equal("Rename: the files that use it are listed", "Arm.SLDDRW, Lever.SLDASM", user.Updated);
            Check("Rename: nothing to complain about", user.Told.Count == 0, string.Join("; ", user.Told));
            Check("Rename: the part and drawing have moved", File.Exists(newPart) && File.Exists(newDrawing) && !File.Exists(part) && !File.Exists(drawing), "");
            Equal("Rename: the assembly in front is in front again", top, actions.ActivePath());
            Check("Rename: the old name is gone from SOLIDWORKS", _sw.GetOpenDocumentByName(part) == null && _sw.GetOpenDocumentByName(newPart) != null, "");
            foreach (FileStatus status in helper.Overview(new[] { newPart, newDrawing, sub, top }))
                Equal("Rename: " + status.Name, // Releasing made one more version of each, to write the approval into.
                    (status.Name == "Lever.SLDASM" ? "3/3 " : "2/2 "), status.Version + " " + status.Warning);
            Equal("Rename: the assembly is still released", "Released 0", helper.Overview(new[] { sub })[0].State + " " + helper.Overview(new[] { sub })[0].Revision);

            // Fresh copies from the vault, with nothing left in memory.
            _sw.CloseAllDocuments(true);
            foreach (string path in new[] { newPart, newDrawing, sub, top, other })
            {
                File.SetAttributes(path, FileAttributes.Normal);
                File.Delete(path);
            }
            user.Pick = "Pedal.SLDASM";
            actions.OpenFromVault();
            Check("Rename: it opens from the vault with the new part", File.Exists(newPart) && _sw.GetOpenDocumentByName(newPart) != null, "");
            user.Pick = "Lever.SLDASM";
            actions.OpenFromVault();
            IModelDoc2 opened = (IModelDoc2)_sw.ActiveDoc;
            Dictionary<string, int> used = new CadFile(_sw, opened).ReadReferences();
            Check("Rename: the part is still there twice", used.Count == 2 && used.ContainsKey(newPart) && used[newPart] == 2, string.Join(", ", used));
            Equal("Rename: so is the mate", 1, Mates(opened));
            Check("Rename: which has no error", MateErrors(opened) == 0, MateErrors(opened).ToString());
            user.Pick = "Ærm 2.SLDDRW";
            actions.OpenFromVault();
            IView view = (IView)((IView)((IDrawingDoc)_sw.ActiveDoc).GetFirstView()).GetNextView();
            Equal("Rename: the drawing shows the new part", newPart, view.GetReferencedModelName());

            // An assembly that isn't in the vault yet, but is open, and one with unsaved changes.
            actions.Do(NewRevision, new[] { sub });
            actions.Do("check-out", new[] { sub });
            user.NewName = "Not used.SLDPRT";
            Refused("Rename: refused while an assembly is checked out", "Lever.SLDASM is checked out", delegate { actions.Do("rename", new[] { newPart }); });
            actions.Do("undo-check-out", new[] { sub });
            user.NewName = null;
            user.NewFolder = "";
            _sw.CloseAllDocuments(true);
            new MenuActions(helper, user, _sw, null).Run("rename", newPart);
            Equal("Rename: moving from Explorer updates the assembly too", at("Ærm 2.SLDPRT"),
                CadFile.StoredPaths(_sw, sub).Find(path => Path.GetFileName(path) == "Ærm 2.SLDPRT"));

            // A checked-out assembly that started to use the part since its last check-in.
            string fresh = at("Fresh.SLDASM");
            actions.Open(sub); // SOLIDWORKS only adds components that are open.
            assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            Check("Rename: added an assembly", ((IAssemblyDoc)assembly).AddComponent5(sub, 0, "", false, "", 0, 0, 0) != null, "");
            SaveAs(assembly, fresh);
            user.Keep = true;
            actions.Do("check-in", new[] { fresh });
            user.Keep = false;
            Check("Rename: added a part", ((IAssemblyDoc)assembly).AddComponent5(at("Ærm 2.SLDPRT"), 0, "", false, "", 0.5, 0, 0) != null, "");
            user.NewName = "Arm 3.SLDPRT";
            assembly.SetSaveFlag();
            Refused("Rename: refused while there is unsaved work", "Save or close these first: Fresh.SLDASM", delegate { actions.Do("rename", new[] { at("Ærm 2.SLDPRT") }); });
            new CadFile(_sw, assembly).Save();
            actions.Do("rename", new[] { at("Ærm 2.SLDPRT") });
            Check("Rename: work in progress follows", CadFile.StoredPaths(_sw, fresh).Contains(at("Arm 3.SLDPRT")), string.Join(", ", CadFile.StoredPaths(_sw, fresh)));
            Equal("Rename: and is still open and editable", fresh, actions.ActivePath());
            Check("Rename: with nothing lost", !((IModelDoc2)_sw.ActiveDoc).IsOpenedReadOnly() && new CadFile(_sw, (IModelDoc2)_sw.ActiveDoc).ReadReferences().Count == 2, "");
        }

        /// <summary>Makes a face of each block parallel.</summary>
        static void Mate(IModelDoc2 assembly, IComponent2 first, IComponent2 second)
        {
            assembly.ClearSelection2(true);
            foreach (IComponent2 component in new[] { first, second })
            {
                object bodies;
                IBody2 body = (IBody2)((object[])component.GetBodies3((int)swBodyType_e.swSolidBody, out bodies))[0];
                ((IEntity)((object[])body.GetFaces())[0]).Select4(true, null);
            }
            int error;
            ((IAssemblyDoc)assembly).AddMate5((int)swMateType_e.swMatePARALLEL, (int)swMateAlign_e.swMateAlignCLOSEST, false,
                0, 0, 0, 0, 0, 0, 0, 0, false, false, 0, out error);
            assembly.ClearSelection2(true);
        }

        static List<IFeature> MateFeatures(IModelDoc2 assembly)
        {
            List<IFeature> mates = new List<IFeature>();
            for (IFeature group = assembly.FirstFeature() as IFeature; group != null; group = group.GetNextFeature() as IFeature)
                if (group.GetTypeName2() == "MateGroup")
                    for (IFeature mate = group.GetFirstSubFeature() as IFeature; mate != null; mate = mate.GetNextSubFeature() as IFeature) mates.Add(mate);
            return mates;
        }

        static int Mates(IModelDoc2 assembly) { return MateFeatures(assembly).Count; }

        static int MateErrors(IModelDoc2 assembly)
        {
            bool warning;
            return MateFeatures(assembly).FindAll(mate => mate.GetErrorCode2(out warning) != 0).Count;
        }

        /// <summary>A new assembly with a new part, handled together.</summary>
        static void Several(Helper helper, Robot user, VaultActions actions, string folder)
        {
            string before = actions.ActivePath();
            string partPath = Path.Combine(folder, "Several part.SLDPRT"), assemblyPath = Path.Combine(folder, "Several assembly.SLDASM");
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            SaveAs(part, partPath);
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            ((IAssemblyDoc)assembly).AddComponent5(partPath, 0, "", false, "", 0, 0, 0);
            SaveAs(assembly, assemblyPath);

            user.Keep = true;
            actions.Do("check-in", null);
            user.Keep = false;
            Equal("Several: new parts are offered with the assembly", "+Several assembly.SLDASM, +Several part.SLDPRT", user.Offered);
            List<FileStatus> both = helper.Overview(new[] { partPath, assemblyPath });
            Check("Several: both are stored and kept checked out", both.TrueForAll(f => f.HeldHere && f.Latest == Numbered), "");
            // Parts go first, so even the assembly's first version records the part with its number.
            Equal("Several: the assembly records the numbered part", Old ? "Several assembly.SLDASM 1, Several assembly.SLDASM 2" : "Several assembly.SLDASM 1", UsedBy(helper, "Several part.SLDPRT"));
            Check("Several: and stay editable", !part.IsOpenedReadOnly() && !assembly.IsOpenedReadOnly(), "");
            Equal("Several: the assembly stays in front", assemblyPath, actions.ActivePath());

            // Changed in SOLIDWORKS only, and not saved.
            new CadFile(_sw, part).WriteProperty("Description", "Not saved yet");
            part.SetSaveFlag();
            actions.Do("check-in", null);
            both = helper.Overview(new[] { partPath, assemblyPath });
            Equal("Several: unsaved changes in a part are noticed", Old ? "3/3" : "2/2", both[0].Version);
            Release(actions, null);
            both = helper.Overview(new[] { partPath, assemblyPath });
            Check("Several: released together", both.TrueForAll(f => f.State == "Released"), both[0].State + ", " + both[1].State);
            actions.Do(NewRevision, null);
            Check("Several: a new revision is only for the chosen file", helper.Overview(new[] { partPath })[0].State == "Released", user.Offered);
            Activate(before);
        }

        /// <summary>The same actions from the menu in File Explorer, on files that are open and files that aren't.</summary>
        static void FromExplorer(Helper helper, string folder, string openPart)
        {
            Robot user = new Robot();
            MenuActions menu = new MenuActions(helper, user, _sw, null);
            string path = Path.Combine(folder, "Test explorer.SLDPRT");
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            new CadFile(_sw, part).WriteProperty("Description", "From Explorer");
            SaveAs(part, path);
            _sw.CloseDoc(part.GetTitle());
            Activate(openPart);

            menu.Run("check-in", path);
            Answer status = helper.Run("status", path);
            Equal("Explorer: a closed part is added with its card", "From Explorer", status.Part("card").Part("fields").Text("Description"));
            Check("Explorer: it is closed again", _sw.GetOpenDocumentByName(path) == null, "");
            Equal("Explorer: the file in use stays in front", openPart, new VaultActions(_sw, helper, user).ActivePath());
            Refused("Explorer: check-in needs a check-out", "not checked out", delegate { menu.Run("check-in", path); });
            menu.Run("check-out", path);
            Check("Explorer: checked out", helper.Run("status", path).Is("held_here") && !new FileInfo(path).IsReadOnly, "");
            menu.Run("undo-check-out", path);
            user.Told.Clear();
            if (Old) menu.Run("release", path);
            else
                foreach (string step in new[] { "Check", "Approve", "Release" })
                {
                    user.Step = step;
                    menu.Run("change-state", path);
                }
            menu.Run("status", path);
            Check("Explorer: released", user.Told.Count == 1 && user.Told[0].Contains("Released, revision 0"), string.Join("; ", user.Told));

            string note = Path.Combine(folder, "Note.txt");
            File.WriteAllText(note, "one");
            menu.Run("check-in", note);
            menu.Run("check-out", note);
            File.WriteAllText(note, "two");
            menu.Run("check-in", note);
            Equal("Explorer: other files need no SOLIDWORKS", 2, helper.Run("status", note).Part("file").Number("latest_version"));
        }

        /// <summary>The Explorer menu on a file that SOLIDWORKS has open.</summary>
        static void WhileOpen(Helper helper, string path)
        {
            Robot user = new Robot();
            MenuActions menu = new MenuActions(helper, user, _sw, null);
            _sw.CloseAllDocuments(true);
            File.SetAttributes(path, FileAttributes.Normal);
            File.Delete(path);
            menu.Run("get-latest", path);
            Check("Explorer: get latest brings a file back", File.Exists(path), "");
            new VaultActions(_sw, helper, user).Open(path);
            // Another computer makes a new version while the file is open here.
            Action<string> getOld = delegate(string newer)
            {
                string other = Path.Combine(Path.GetTempPath(), "pdmlite-old-" + Guid.NewGuid().ToString("N"));
                File.Copy(path, other);
                int old = helper.Overview(new[] { path })[0].Latest;
                menu.Run("check-out", path);
                new CadFile(_sw, (IModelDoc2)_sw.ActiveDoc).WriteProperty("Description", newer);
                menu.Run("check-in", path);
                _sw.CloseAllDocuments(true);
                File.SetAttributes(path, FileAttributes.Normal);
                File.Copy(other, path, true);
                File.SetAttributes(path, FileAttributes.ReadOnly);
                File.SetAttributes(other, FileAttributes.Normal);
                File.Delete(other);
                new VaultActions(_sw, helper, user).Open(path);
                Equal("Reload: an old copy is noticed", old + "/" + (old + 1), helper.Overview(new[] { path })[0].Version);
            };
            Action<string, string> isNew = delegate(string how, string newer)
            {
                int latest = helper.Overview(new[] { path })[0].Latest;
                Equal("Reload: " + how + " replaces a file that is open", latest + "/" + latest, helper.Overview(new[] { path })[0].Version);
                Equal("Reload: and SOLIDWORKS shows it", newer, Property((IModelDoc2)_sw.GetOpenDocumentByName(path), "Description"));
            };
            getOld("Newer");
            menu.Run("get-latest", path);
            isNew("get latest", "Newer");
            getOld("Newest");
            user.Pick = Path.GetFileName(path);
            new VaultActions(_sw, helper, user).OpenFromVault();
            isNew("open from vault", "Newest");
            Check("Reload: nothing to complain about but weights", user.Told.TrueForAll(t => t.Contains("no material")), string.Join("; ", user.Told));
            menu.Run("check-out", path);
            Check("Explorer: SOLIDWORKS follows a check-out", !((IModelDoc2)_sw.ActiveDoc).IsOpenedReadOnly(), "");
            menu.Run("undo-check-out", path);
            Check("Explorer: and undoing it", ((IModelDoc2)_sw.ActiveDoc).IsOpenedReadOnly(), "");
        }

        static IModelDoc2 New(swUserPreferenceStringValue_e template, int paper)
        {
            string path = _sw.GetUserPreferenceStringValue((int)template);
            // The settings can name a template that is gone, such as one of an earlier SOLIDWORKS. Then the standard one is used.
            if (!File.Exists(path))
                path = Path.Combine(System.Environment.GetFolderPath(System.Environment.SpecialFolder.CommonApplicationData), @"SOLIDWORKS\SOLIDWORKS 2026\templates",
                    template == swUserPreferenceStringValue_e.swDefaultTemplatePart ? "Part.prtdot"
                    : template == swUserPreferenceStringValue_e.swDefaultTemplateAssembly ? "Assembly.asmdot" : "Drawing.drwdot");
            IModelDoc2 doc = _sw.NewDocument(path, paper, 0, 0) as IModelDoc2;
            if (doc == null) throw new InvalidOperationException("No new file from the template " + path);
            return doc;
        }

        static void SaveAs(IModelDoc2 doc, string path)
        {
            int errors = 0, warnings = 0;
            Check("Saved " + Path.GetFileName(path), doc.Extension.SaveAs(path, (int)swSaveAsVersion_e.swSaveAsCurrentVersion,
                (int)swSaveAsOptions_e.swSaveAsOptions_Silent, null, ref errors, ref warnings), "error " + errors);
        }

        static void Activate(string path)
        {
            int errors = 0;
            IModelDoc2 doc = (IModelDoc2)_sw.GetOpenDocumentByName(path);
            _sw.ActivateDoc3(doc.GetTitle(), false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
        }

        static string Property(IModelDoc2 doc, string name)
        {
            string value, resolved;
            bool wasResolved, linked;
            doc.Extension.get_CustomPropertyManager("").Get6(name, false, out value, out resolved, out wasResolved, out linked);
            return resolved;
        }

        /// <summary>Models a 60 x 40 x 10 mm block.</summary>
        static void Block(IModelDoc2 doc)
        {
            IFeature plane = doc.FirstFeature() as IFeature;
            while (plane != null && plane.GetTypeName2() != "RefPlane") plane = plane.GetNextFeature() as IFeature;
            plane.Select2(false, 0);
            doc.SketchManager.InsertSketch(true);
            doc.SketchManager.CreateCornerRectangle(0, 0, 0, 0.06, 0.04, 0);
            int blind = (int)swEndConditions_e.swEndCondBlind;
            IFeature block = doc.FeatureManager.FeatureExtrusion3(true, false, false, blind, blind, 0.01, 0,
                false, false, false, false, 0, 0, false, false, false, false, true, true, true,
                (int)swStartConditions_e.swStartSketchPlane, 0, false);
            Check("Modelled a block", block != null, "");
        }
    }
}
