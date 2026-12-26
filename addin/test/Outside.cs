// Parts from outside the vault folder: a stand-in for the Toolbox, and any other folder. Whatever happens, they stay as they
// were, and the vault folder gets a copy. Same rules as Edges.cs. Nothing here opens or changes the installed Toolbox.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Threading;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Test
{
    static partial class Driver
    {
        static Dictionary<string, Action> OutsideCases()
        {
            return new Dictionary<string, Action>
            {
                { "outside toolbox part", ToolboxPart }, { "outside toolbox folders", ToolboxFolders }, { "outside another part", Outside },
                { "outside same name", SameNameOutside }, { "outside library grows", LibraryGrows }, { "outside closed levels", ClosedLevels },
                { "outside in a pattern", OutsidePattern }, { "outside not checked out", UserNotCheckedOut }, { "outside in a drawing", OutsideDrawing },
                { "outside a subassembly", OutsideSubassembly }, { "outside in a virtual assembly", OutsideInVirtual },
                { "outside bought with a virtual one", BoughtWithVirtual },
                { "outside cancelled or failed", OutsideFails }, { "outside not saved", OutsideUnsaved }, { "outside without a window", OutsideQuiet },
                { "outside on another computer", OutsideElsewhere },
                { "outside alone", LibraryAlone }, { "outside edited in the vault", EditedInVault }, { "outside beside unsaved work", BesideUnsaved },
                { "outside not put back", NotPutBack }, { "outside copy not removed", NotRemoved }, { "outside put back", PutBack }, { "outside leaves no folders", NoFoldersLeft },
            };
        }

        /// <summary>A place outside the vault folder, made if needed.</summary>
        static string Beyond(string name)
        {
            string path = Path.Combine(Path.GetDirectoryName(_root), "beyond the vault", name);
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            return path;
        }

        static string Shelf(string category, string name) { return Beyond("browser\\ISO\\" + category + "\\" + name); }

        static IModelDoc2 PartBeyond(string path)
        {
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            SaveAs(part, path);
            return part;
        }

        /// <summary>A part marked the way Toolbox marks its own, with its sizes as configurations. It is left closed.</summary>
        static string Standard(string category, string name, params string[] sizes)
        {
            string path = Shelf(category, name);
            IModelDoc2 part = PartBeyond(path);
            foreach (string size in sizes) Say("a size, " + size, part.AddConfiguration3(size, "", "", 0) != null, "");
            part.ShowConfiguration2("Default");
            part.Extension.ToolboxPartType = (int)swToolBoxPartType_e.swToolboxStandardPart;
            new CadFile(_sw, part).Save();
            _sw.CloseDoc(part.GetTitle());
            return path;
        }

        static void Grow(string path, string size)
        {
            IModelDoc2 part = Open(path);
            Say("the library gets a size, " + size, part.AddConfiguration3(size, "", "", 0) != null, "");
            new CadFile(_sw, part).Save();
            _sw.CloseDoc(part.GetTitle());
        }

        /// <summary>Puts parts in by "path|configuration", and saves.</summary>
        static IModelDoc2 AssemblyOf(string name, params string[] parts)
        {
            foreach (string path in parts.Select(p => p.Split('|')[0]).Distinct()) if (Doc(path) == null) Open(path);
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            double x = 0;
            foreach (string part in parts)
            {
                string[] which = part.Split('|');
                IComponent2 one = ((IAssemblyDoc)assembly).AddComponent5(which[0], 0, "", which.Length > 1, which.Length > 1 ? which[1] : "", x, 0, 0);
                Say("a component went in", one != null, part);
                if (which.Length > 1) one.ReferencedConfiguration = which[1];
                x += 0.1;
            }
            SaveAs(assembly, At(name));
            return assembly;
        }

        /// <summary>Everything that must not change of a file: what is in it, when it was written, and whether it is read-only.</summary>
        static string Print(string path)
        {
            using (SHA256 sum = SHA256.Create())
            using (FileStream file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                return BitConverter.ToString(sum.ComputeHash(file)) + " " + File.GetLastWriteTimeUtc(path).Ticks + " " + File.GetAttributes(path);
        }

        static string Hardware(string rest) { return Path.Combine(_root, "Hardware", rest); }

        /// <summary>The components at every level: path and configuration, sorted.</summary>
        static string Parts(IModelDoc2 assembly)
        {
            return string.Join(", ", Components(assembly, false).Select(c => c.GetPathName().Replace(_root + "\\", "") + (c.ReferencedConfiguration == "Default" ? "" : "|" + c.ReferencedConfiguration))
                .OrderBy(p => p, StringComparer.Ordinal));
        }

        /// <summary>Every component by its name in the tree, with its size and whether it is suppressed.</summary>
        static string Sizes(IModelDoc2 assembly)
        {
            return string.Join(", ", Components(assembly, false).Select(c => c.Name2 + " " + c.ReferencedConfiguration + (c.IsSuppressed() ? " suppressed" : "")).OrderBy(c => c, StringComparer.Ordinal));
        }

        static void AllInside(string what, IModelDoc2 assembly)
        {
            List<string> outside = Components(assembly, false).Select(c => c.GetPathName()).Where(p => !p.StartsWith(_root + "\\", StringComparison.OrdinalIgnoreCase)).ToList();
            Say(what + ": nothing outside the vault folder is used", outside.Count == 0, string.Join(", ", outside));
        }

        static void ToolboxPart()
        {
            string library = Standard("bolts and screws", "TB M8.SLDPRT", "M8 x 30", "M8 x 40"), before = Print(library);
            IModelDoc2 assembly = AssemblyOf("TB top.SLDASM", library + "|M8 x 30", library + "|M8 x 30", library + "|M8 x 40");
            Mate(assembly, Components(assembly, true).First(), Components(assembly, true).Last());
            Same("mated", 1, Mates(assembly));
            new CadFile(_sw, assembly).Save();
            string components = Sizes(assembly);
            Person user = new Person();
            Actions(user).Do("check-in", null);
            string own = Hardware(@"Bolts & Screws\TB M8.SLDPRT");
            Same("the library's file is as it was", before, Print(library));
            Say("the window says where it goes", user.Notes.Contains(@"TB M8.SLDPRT: Will be copied to Hardware\Bolts & Screws and added to the vault"), user.Notes);
            Say("nothing to complain about but weights", OnlyWeights(user), string.Join("; ", user.Told));
            Sound("the copy", own, Now(At("TB top.SLDASM")).State, false);
            Sound("the assembly", At("TB top.SLDASM"), Now(At("TB top.SLDASM")).State, false);
            Same("the vault has it in the folder of its kind", "Hardware/Bolts & Screws", _helper.Run("status", own).Part("file").Text("folder"));
            Same("recorded by size", "TB M8.SLDPRT 1 x1 M8 x 40, TB M8.SLDPRT 1 x2 M8 x 30", Uses("TB top.SLDASM"));
            assembly = Doc(At("TB top.SLDASM"));
            Same("it is open again, in front", At("TB top.SLDASM"), Actions(user).ActivePath());
            Same("the sizes stayed", @"Hardware\Bolts & Screws\TB M8.SLDPRT|M8 x 30, Hardware\Bolts & Screws\TB M8.SLDPRT|M8 x 30, Hardware\Bolts & Screws\TB M8.SLDPRT|M8 x 40", Parts(assembly));
            Same("each at its own component", components, Sizes(assembly));
            Same("and the mate", "1 0", Mates(assembly) + " " + MateErrors(assembly));
            Same("the copy is no Toolbox part any more", 0, Doc(own).Extension.ToolboxPartType);
            Same("and has a number", Now(own).PartNumber, Property(Doc(own), "PartNo"));
            Same("the drawing has all sizes to choose from", "Default, M8 x 30, M8 x 40", string.Join(", ", new CadFile(_sw, Doc(own)).Configurations));
            Steps(user, "TB top.SLDASM", "Check", "Approve", "Release");
            Same("released together", "Released Released", Now(At("TB top.SLDASM")).State + " " + Now(own).State);

            // The library's file isn't needed any more.
            _sw.CloseAllDocuments(true);
            Same("and still nothing happened to it", before, Print(library));
            File.Move(library, library + ".gone");
            assembly = Open(At("TB top.SLDASM"));
            Same("without it nothing is missing", 0, Components(assembly, true).Count(c => c.GetModelDoc2() == null));
            _sw.CloseAllDocuments(true);
            File.Move(library + ".gone", library);

            // Once more, in another assembly.
            AssemblyOf("TB next.SLDASM", library + "|M8 x 40");
            Actions(user).Do("check-in", null);
            Say("the window says that the vault has it", user.Notes.Contains(@"TB M8.SLDPRT: The vault has it in Hardware\Bolts & Screws, and that one will be used"), user.Notes);
            Same("nothing is added", "2/2 Released", Now(own).Version + " " + Now(own).State);
            Same("the vault's one is used", @"Hardware\Bolts & Screws\TB M8.SLDPRT|M8 x 40", Parts(Doc(At("TB next.SLDASM"))));
            Same("the library is as it was", before, Print(library));
        }

        static void ToolboxFolders()
        {
            Dictionary<string, string> places = new Dictionary<string, string>
            {
                { @"nuts\hex nuts\FO nut.SLDPRT", "Nuts & Washers" }, { @"washers and rings\rings\FO ring.SLDPRT", "Misc Hardware" }, { @"pins\clevis\FO pin.SLDPRT", "Misc Hardware" },
                { @"power transmission\gears\FO gear.SLDPRT", "Gears" }, { @"power transmission\chain wheels\FO sprocket.SLDPRT", "Misc Hardware" },
                { @"Bearings\FO bearing.SLDPRT", "Bearings" }, { @"structural members\steel\FO beam.SLDPRT", "Weldments" }, { @"bolts and studs\studs\FO stud.SLDPRT", "Bolts & Screws" },
            };
            List<string> files = places.Keys.Select(p => Standard(Path.GetDirectoryName(p), Path.GetFileName(p))).ToList(), before = files.ConvertAll(Print);
            AssemblyOf("FO.SLDASM", files.ToArray());
            Person user = new Person();
            Actions(user).Do("check-in", null);
            foreach (KeyValuePair<string, string> place in places)
                Sound(place.Key, Hardware(place.Value + "\\" + Path.GetFileName(place.Key)), Now(At("FO.SLDASM")).State, false);
            AllInside("eight kinds", Doc(At("FO.SLDASM")));
            Same("the library is as it was", string.Join(" ", before), string.Join(" ", files.Select(Print)));
        }

        static void Outside()
        {
            string far = Beyond("nuts\\Far.SLDPRT");
            PartBeyond(far);
            File.SetAttributes(far, FileAttributes.ReadOnly);
            string before = Print(far);
            AssemblyOf("Reaches out.SLDASM", far, far);
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("the file outside is as it was", before, Print(far));
            Sound("the assembly", At("Reaches out.SLDASM"), Now(At("Reaches out.SLDASM")).State, false);
            Sound("a part that isn't Toolbox's goes beside it", At("Far.SLDPRT"), Now(At("Far.SLDPRT")).State, false);
            Same("records the part", "Far.SLDPRT 1 x2", Uses("Reaches out.SLDASM"));
            AllInside("another part", Doc(At("Reaches out.SLDASM")));
            // It is a part like any other now.
            Actions(user).Do("check-out", new[] { At("Far.SLDPRT") });
            new CadFile(_sw, Doc(At("Far.SLDPRT"))).WriteProperty("Description", "Changed in the vault");
            Actions(user).Do("check-in", new[] { At("Far.SLDPRT") });
            Same("the assembly shows its next version", "Changed in the vault", Property(Component(Doc(At("Reaches out.SLDASM")), "Far.SLDPRT").GetModelDoc2() as IModelDoc2, "Description"));
            _sw.CloseAllDocuments(true);
            // The very file it was copied from is still known.
            AssemblyOf("Reaches out again.SLDASM", far);
            Actions(user).Do("check-in", null);
            Same("the same file again adds nothing", "2/2", Now(At("Far.SLDPRT")).Version);
            AllInside("again", Doc(At("Reaches out again.SLDASM")));
            Same("and stays as it was", before, Print(far));
            // Changed out there since: which of the two is meant is for a person to say.
            _sw.CloseAllDocuments(true);
            File.SetAttributes(far, FileAttributes.Normal);
            new CadFile(_sw, Open(far)).WriteProperty("Description", "Changed outside");
            new CadFile(_sw, Doc(far)).Save();
            AssemblyOf("Reaches out third.SLDASM", far);
            string refused = Try(user, "check-in", "Reaches out third.SLDASM");
            Say("changed since, it is refused", refused.Contains(far) && refused.Contains(At("Far.SLDPRT")), refused);
            Say("and the assembly isn't stored", !Now(At("Reaches out third.SLDASM")).InVault && Doc(At("Reaches out third.SLDASM")) != null, "");
        }

        static void SameNameOutside()
        {
            Part("Twin.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            string other = Beyond("Twin.SLDPRT"), standard = Standard("nuts", "Twin nut.SLDPRT", "M8");
            new CadFile(_sw, PartBeyond(other)).WriteProperty("Description", "Another part");
            new CadFile(_sw, Doc(other)).Save();
            IModelDoc2 assembly = AssemblyOf("Mistaken.SLDASM", other);
            string mine = Print(At("Mistaken.SLDASM")), theirs = Print(other);
            Person user = new Person();
            string refused = Try(user, "check-in", "Mistaken.SLDASM");
            Say("refused", refused != "" && !Now(At("Mistaken.SLDASM")).InVault, refused);
            Say("and it says which file is meant, and where the vault's is", refused.Contains(other) && refused.Contains(At("Twin.SLDPRT")), refused);
            Same("the other one is as it was", theirs, Print(other));
            Same("and so is the assembly", mine, Print(At("Mistaken.SLDASM")));
            Say("which is still open", Doc(At("Mistaken.SLDASM")) == assembly || Doc(At("Mistaken.SLDASM")) != null, "");
            Say("before any question", user.Opened.TrueForAll(t => !t.Contains("Check in")), string.Join(", ", user.Opened));

            // Also a Toolbox part, when the vault's one is something else.
            _sw.CloseAllDocuments(true);
            Part("Twin nut.SLDPRT");
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            AssemblyOf("Mistaken nut.SLDASM", standard);
            refused = Try(user, "check-in", "Mistaken nut.SLDASM");
            Say("a Toolbox part too", refused.Contains(standard) && !Now(At("Mistaken nut.SLDASM")).InVault, refused);

            // A file in the place where the copy would go, and nobody knows what it is.
            _sw.CloseAllDocuments(true);
            string sitting = Standard("nuts", "Sitting.SLDPRT");
            Directory.CreateDirectory(Hardware("Nuts & Washers"));
            File.WriteAllText(Hardware(@"Nuts & Washers\Sitting.SLDPRT"), "work");
            AssemblyOf("Sits.SLDASM", sitting);
            refused = Try(user, "check-in", "Sits.SLDASM");
            Say("one that isn't in the vault is not replaced", refused.Contains(Hardware(@"Nuts & Washers\Sitting.SLDPRT")) && File.ReadAllText(Hardware(@"Nuts & Washers\Sitting.SLDPRT")) == "work", refused);
            File.Delete(Hardware(@"Nuts & Washers\Sitting.SLDPRT"));
        }

        static void LibraryGrows()
        {
            string library = Standard("washers", "GR 10.SLDPRT", "M10"), own = Hardware(@"Nuts & Washers\GR 10.SLDPRT");
            AssemblyOf("GR one.SLDASM", library + "|M10");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            string number = Now(own).PartNumber;

            Grow(library, "M12");
            string before = Print(library);
            AssemblyOf("GR two.SLDASM", library + "|M10");
            Actions(user).Do("check-in", null);
            Same("a size that isn't used here changes nothing", "1/1", Now(own).Version);
            AllInside("the old size", Doc(At("GR two.SLDASM")));
            _sw.CloseAllDocuments(true);

            AssemblyOf("GR three.SLDASM", library + "|M12", library + "|M10");
            Actions(user).Do("check-in", null);
            Say("the window says that the vault's gets the size", user.Notes.Contains("gets M12 from the library, as a new version"), user.Notes);
            Sound("the vault's one", own, Now(own).State, false);
            Same("has a new version, with its number", "2/2 " + number, Now(own).Version + " " + Property(Doc(own), "PartNo"));
            Same("and all sizes", "Default, M10, M12", string.Join(", ", new CadFile(_sw, Doc(own)).Configurations));
            Same("which are used", @"Hardware\Nuts & Washers\GR 10.SLDPRT|M10, Hardware\Nuts & Washers\GR 10.SLDPRT|M12", Parts(Doc(At("GR three.SLDASM"))));
            Same("the library is as it was", before, Print(library));
            _sw.CloseAllDocuments(true);
            Same("an earlier assembly is fine", @"Hardware\Nuts & Washers\GR 10.SLDPRT|M10", Parts(Open(At("GR one.SLDASM"))));

            // Used in another configuration of the assembly than the one shown, and the vault's one is released.
            foreach (string step in new[] { "Check", "Approve", "Release" }) Actions(user).Do("step:" + step, new[] { own });
            _sw.CloseAllDocuments(true);
            Grow(library, "M16");
            IModelDoc2 assembly = AssemblyOf("GR four.SLDASM", library + "|M10");
            assembly.AddConfiguration3("Heavy", "", "", 0);
            IComponent2 one = Components(assembly, true).First();
            one.ReferencedConfiguration = "M16";
            assembly.ShowConfiguration2("Default");
            Components(assembly, true).First().ReferencedConfiguration = "M10";
            assembly.ForceRebuild3(false);
            new CadFile(_sw, assembly).Save();
            string mine = Print(At("GR four.SLDASM"));
            string version = Now(own).Version, refused = Try(user, "check-in", "GR four.SLDASM");
            Say("a released one isn't changed, and the size is named", refused.Contains("M16") && refused.Contains("Released"), refused);
            Same("nothing happened", version + " " + mine, Now(own).Version + " " + Print(At("GR four.SLDASM")));
            Actions(user).Do("step:New Revision", new[] { own });
            Actions(user).Do("check-in", new[] { At("GR four.SLDASM") });
            assembly = Doc(At("GR four.SLDASM"));
            AllInside("after a new revision", assembly);
            Same("shown", "M10", Components(assembly, true).First().ReferencedConfiguration);
            assembly.ShowConfiguration2("Heavy");
            Same("in the other configuration", "M16", Components(assembly, true).First().ReferencedConfiguration);
            _sw.CloseAllDocuments(true);

            // Another file with that name and mark, made separately.
            File.Delete(library);
            Thread.Sleep(1100);
            Standard("washers", "GR 10.SLDPRT", "M10", "M12", "M16", "M20");
            AssemblyOf("GR five.SLDASM", library + "|M20");
            refused = Try(user, "check-in", "GR five.SLDASM");
            Say("one that only looks like it is another part", refused.Contains("another part") && !Now(At("GR five.SLDASM")).InVault, refused);
        }

        /// <summary>Three levels, everything closed, and the library's part at two of them, also suppressed.</summary>
        static void ClosedLevels()
        {
            string library = Standard("nuts", "CL M6.SLDPRT", "M6", "M6 thin"), before = Print(library), own = Hardware(@"Nuts & Washers\CL M6.SLDPRT");
            Part("CL plate.SLDPRT");
            AssemblyOf("CL sub.SLDASM", At("CL plate.SLDPRT"), library + "|M6", library + "|M6 thin");
            AssemblyOf("CL mid.SLDASM", At("CL sub.SLDASM"), At("CL sub.SLDASM"));
            IModelDoc2 top = AssemblyOf("CL top.SLDASM", At("CL mid.SLDASM"), library + "|M6 thin", library + "|M6");
            Components(top, true).First(c => c.GetPathName() == library).SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            new CadFile(_sw, top).Save();
            string components = Sizes(top);
            Say("one is suppressed, " + string.Join(" and ", Components(top, true).Where(c => c.IsSuppressed()).Select(c => c.ReferencedConfiguration)), Components(top, true).Count(c => c.IsSuppressed()) == 1, "");
            _sw.CloseAllDocuments(true);
            Person user = new Person();
            Actions(user).Do("check-in", new[] { At("CL top.SLDASM") });
            Same("SOLIDWORKS has nothing open that it hadn't", 0, _sw.GetDocumentCount());
            foreach (string name in new[] { "CL plate.SLDPRT", "CL sub.SLDASM", "CL mid.SLDASM", "CL top.SLDASM" }) Sound("closed, " + name, At(name), Now(At(name)).State, false);
            Sound("the copy", own, Now(own).State, false);
            Same("the bottom", "CL M6.SLDPRT 1 x1 M6, CL M6.SLDPRT 1 x1 M6 thin, CL plate.SLDPRT 1 x1", Uses("CL sub.SLDASM"));
            top = Open(At("CL top.SLDASM"));
            AllInside("three levels", top);
            Same("every component has its size, and the same one is suppressed", components, Sizes(top));
            foreach (string name in new[] { "CL sub.SLDASM", "CL top.SLDASM" })
                Say("no path outside is left in " + name, CadFile.StoredPaths(_sw, At(name)).TrueForAll(p => p.StartsWith(_root)), string.Join(", ", CadFile.StoredPaths(_sw, At(name))));
            Same("the library is as it was", before, Print(library));
        }

        static void OutsidePattern()
        {
            string library = Standard("bolts and screws", "PA M5.SLDPRT", "M5 x 10"), before = Print(library);
            IModelDoc2 assembly = AssemblyOf("PA.SLDASM", library + "|M5 x 10");
            SelectData how = (SelectData)((ISelectionMgr)assembly.SelectionManager).CreateSelectData();
            object about;
            IComponent2 first = Components(assembly, true).First();
            IBody2 body = (IBody2)((object[])first.GetBodies3((int)swBodyType_e.swSolidBody, out about))[0];
            how.Mark = 2;
            ((IEntity)((object[])body.GetEdges())[0]).Select4(false, how);
            how.Mark = 1;
            first.Select4(true, how, false);
            Say("a pattern", assembly.FeatureManager.FeatureLinearPattern5(4, 0.1, 1, 0, false, false, "", "", false, false, false, false, false, false,
                true, true, false, false, 0, 0, false, false) != null, "");
            foreach (IComponent2 one in Components(assembly, true).Skip(1).Take(1).ToList()) one.SetSuppression2((int)swComponentSuppressionState_e.swComponentLightweight);
            Person user = new Person { Keep = true };
            Actions(user).Do("check-in", null);
            assembly = Doc(At("PA.SLDASM"));
            AllInside("a pattern", assembly);
            Same("all four, by size", "PA M5.SLDPRT 1 x4 M5 x 10", Uses("PA.SLDASM"));
            Sound("the assembly stays checked out", At("PA.SLDASM"), Now(At("PA.SLDASM")).State, true);
            Sound("a library part doesn't", Hardware(@"Bolts & Screws\PA M5.SLDPRT"), Now(At("PA.SLDASM")).State, false);
            Same("the library is as it was", before, Print(library));
        }

        /// <summary>Stores a file as it is, the way check-ins did before parts were taken in.</summary>
        static void StoreAsItIs(string path, params string[] uses)
        {
            _helper.Send(new { file = path, comment = "", card = new Dictionary<string, string>(), references = uses.Select(u => new { file = u, quantity = 1 }).ToArray() }, "check-in");
        }

        static void UserNotCheckedOut()
        {
            string library = Standard("nuts", "NC M4.SLDPRT", "M4");
            AssemblyOf("NC sub.SLDASM", library + "|M4");
            _sw.CloseAllDocuments(true);
            StoreAsItIs(library);
            StoreAsItIs(At("NC sub.SLDASM"), library);
            // Read-only and with the vault's content, as such parts were left.
            string before = Print(library), sub = Print(At("NC sub.SLDASM")), own = Path.Combine(_root, "NC M4.SLDPRT");
            AssemblyOf("NC plain.SLDASM", At("NC sub.SLDASM"));
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Sound("what only a stored file uses is no hindrance", At("NC plain.SLDASM"), Now(At("NC plain.SLDASM")).State, false);
            Say("and the window says that it stays", user.Hint.Contains("NC M4.SLDPRT (used by NC sub.SLDASM)"), user.Hint);
            _sw.CloseAllDocuments(true);

            AssemblyOf("NC both.SLDASM", At("NC sub.SLDASM"), library + "|M4");
            string both = Print(At("NC both.SLDASM")), refused = Try(user, "check-in", "NC both.SLDASM");
            Say("used by a stored file too, it is refused by name", refused.Contains("NC sub.SLDASM") && refused.Contains("Check out"), refused);
            Same("nothing has changed", before + sub + both, Print(library) + Print(At("NC sub.SLDASM")) + Print(At("NC both.SLDASM")));
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-out", new[] { At("NC sub.SLDASM") });
            Open(At("NC both.SLDASM"));
            user.LeaveOut = "NC sub.SLDASM";
            refused = Try(user, "check-in", "NC both.SLDASM");
            Say("left out in the window it is refused as well", refused.Contains("NC sub.SLDASM"), refused);
            user.LeaveOut = "";
            foreach (FileInfo one in new[] { new FileInfo(library) }) Say("the library is still as it was", Print(one.FullName) == before, "");
            Actions(new Everything()).Do("check-in", new[] { At("NC both.SLDASM") });
            Sound("together", At("NC both.SLDASM"), Now(At("NC both.SLDASM")).State, false);
            Sound("the subassembly with it", At("NC sub.SLDASM"), Now(At("NC sub.SLDASM")).State, false);
            AllInside("together", Doc(At("NC both.SLDASM")));
            Say("where the vault had it", Parts(Doc(At("NC both.SLDASM"))).Contains("NC M4.SLDPRT|M4") && File.Exists(own) && !File.Exists(Hardware(@"Nuts & Washers\NC M4.SLDPRT")), Parts(Doc(At("NC both.SLDASM"))));
            Same("the library is as it was", before, Print(library));
        }

        /// <summary>Someone who ticks everything there is.</summary>
        class Everything : Robot, IUser
        {
            bool IUser.Ask(FileQuestion question)
            {
                foreach (FileChoice file in question.Files) file.Ticked = true;
                return base.Ask(question);
            }
        }

        static void OutsideDrawing()
        {
            string library = Standard("pins", "DR pin.SLDPRT", "6 x 20"), before = Print(library), own = Hardware(@"Misc Hardware\DR pin.SLDPRT");
            Open(library);
            IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            IView view = View(drawing, library, 0.1);
            view.ReferencedConfiguration = "6 x 20";
            SaveAs(drawing, At("DR pin.SLDDRW"));
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Sound("a drawing of it", At("DR pin.SLDDRW"), Now(At("DR pin.SLDDRW")).State, false);
            Same("which uses the vault's copy", "DR pin.SLDPRT 1 x1", Uses("DR pin.SLDDRW"));
            view = (IView)((IView)((IDrawingDoc)Doc(At("DR pin.SLDDRW"))).GetFirstView()).GetNextView();
            Same("and shows it, in its size", own + " 6 x 20", view.GetReferencedModelName() + " " + view.ReferencedConfiguration);
            Same("with its number", Now(own).PartNumber, Property(Doc(At("DR pin.SLDDRW")), "PartNo"));
            _sw.CloseAllDocuments(true);

            // The drawing of an assembly that uses a library part, checked in from the drawing.
            string nut = Standard("nuts", "DR nut.SLDPRT", "M3");
            string nutBefore = Print(nut);
            AssemblyOf("DR top.SLDASM", nut + "|M3");
            Drawing("DR top.SLDDRW", "DR top.SLDASM");
            Actions(user).Do("check-in", null);
            foreach (string name in new[] { "DR top.SLDASM", "DR top.SLDDRW" }) Sound(name, At(name), Now(At(name)).State, false);
            Same("the drawing is in front again", At("DR top.SLDDRW"), Actions(user).ActivePath());
            view = (IView)((IView)((IDrawingDoc)Doc(At("DR top.SLDDRW"))).GetFirstView()).GetNextView();
            Same("and shows the assembly", At("DR top.SLDASM"), view.GetReferencedModelName());
            AllInside("the assembly in it", Doc(At("DR top.SLDASM")));
            Same("the library is as it was", before + nutBefore, Print(library) + Print(nut));
        }

        static void OutsideSubassembly()
        {
            string bolt = Standard("bolts and screws", "SU M3.SLDPRT", "M3 x 8"), piece = Beyond("bought\\SU piece.SLDPRT"), unit = Beyond("bought\\SU unit.SLDASM");
            PartBeyond(piece);
            IModelDoc2 bought = AssemblyOf("SU made here.SLDASM", piece, bolt + "|M3 x 8");
            SaveAs(bought, unit);
            _sw.CloseAllDocuments(true);
            string before = Print(bolt) + Print(piece) + Print(unit);
            AssemblyOf("SU top.SLDASM", unit, bolt + "|M3 x 8");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("nothing outside has changed", before, Print(bolt) + Print(piece) + Print(unit));
            foreach (string path in new[] { At("SU unit.SLDASM"), At("SU piece.SLDPRT"), At("SU top.SLDASM"), Hardware(@"Bolts & Screws\SU M3.SLDPRT") })
                Sound(Path.GetFileName(path), path, Now(At("SU top.SLDASM")).State, false);
            Same("the bought unit's own parts", "SU M3.SLDPRT 1 x1 M3 x 8, SU piece.SLDPRT 1 x1", Uses("SU unit.SLDASM"));
            AllInside("a bought unit", Doc(At("SU top.SLDASM")));
            _sw.CloseAllDocuments(true);
            AssemblyOf("SU next.SLDASM", unit);
            Actions(user).Do("check-in", null);
            Same("used again, nothing is added", "1/1 1/1", Now(At("SU unit.SLDASM")).Version + " " + Now(At("SU piece.SLDPRT")).Version);
            AllInside("used again", Doc(At("SU next.SLDASM")));
        }

        static void OutsideInVirtual()
        {
            string library = Standard("nuts", "VI M2.SLDPRT", "M2"), before = Print(library);
            AssemblyOf("VI inner.SLDASM", library + "|M2");
            IModelDoc2 top = AssemblyOf("VI top.SLDASM", At("VI inner.SLDASM"));
            Say("taken inside", Component(top, "VI inner.SLDASM").MakeVirtual2(false), "");
            new CadFile(_sw, top).Save();
            Activate(At("VI top.SLDASM"));
            string mine = Print(At("VI top.SLDASM"));
            foreach (string how in new[] { "open", "closed" })
            {
                if (how == "closed") _sw.CloseAllDocuments(true);
                string refused = Try(new Person(), "check-in", "VI top.SLDASM");
                Say(how + ", refused with the reason", refused.Contains("VI M2.SLDPRT") && refused.Contains("virtual"), refused);
                Same(how + ", nothing has changed", before + mine, Print(library) + Print(At("VI top.SLDASM")));
            }
            Say("nor is anything in the vault", !Now(At("VI top.SLDASM")).InVault && !Now(library).InVault, "");
        }

        /// <summary>An assembly from outside that has a virtual one in it, with a size of the library that the vault's copy lacks.</summary>
        static void BoughtWithVirtual()
        {
            string library = Standard("nuts", "BV M2.SLDPRT", "M2"), unit = Beyond("bought\\BV unit.SLDASM");
            Person user = new Person();
            AssemblyOf("BV first.SLDASM", library + "|M2");
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            Grow(library, "M3");
            SaveAs(AssemblyOf("BV made here.SLDASM", library + "|M3"), Beyond("bought\\BV inner.SLDASM"));
            IModelDoc2 bought = AssemblyOf("BV also made here.SLDASM", Beyond("bought\\BV inner.SLDASM"));
            Say("taken inside", Component(bought, "BV inner.SLDASM").MakeVirtual2(false), "");
            SaveAs(bought, unit);
            _sw.CloseAllDocuments(true);
            string before = Print(library) + Print(unit), version = Now(Hardware(@"Nuts & Washers\BV M2.SLDPRT")).Version;
            foreach (string how in new[] { "closed", "open" })
            {
                if (how == "open") Open(unit);
                string top = "BV top " + how + ".SLDASM";
                AssemblyOf(top, unit);
                string mine = Print(At(top));
                string refused = Try(user, "check-in", top);
                Say(how + ", refused with the reason", refused.Contains("BV M2.SLDPRT") && refused.Contains("virtual"), refused);
                Same(how + ", nothing has changed", before + mine, Print(library) + Print(unit) + Print(At(top)));
                Same(how + ", nor in the vault", version + " False", Now(Hardware(@"Nuts & Washers\BV M2.SLDPRT")).Version + " " + Now(At(top)).InVault);
                _sw.CloseAllDocuments(true);
            }
        }

        /// <summary>A vault that refuses one command, or a check-in of one file.</summary>
        static VaultActions Failing(IUser user, string what, Action<VaultActions> work)
        {
            Environment.SetEnvironmentVariable(RealHelper, _program);
            Environment.SetEnvironmentVariable(FailsOn, what);
            VaultActions actions = new VaultActions(_sw, new Helper(Process.GetCurrentProcess().MainModule.FileName), user);
            try { work(actions); }
            finally
            {
                Environment.SetEnvironmentVariable(RealHelper, null);
                Environment.SetEnvironmentVariable(FailsOn, null);
            }
            return actions;
        }

        static void OutsideFails()
        {
            string nut = Standard("nuts", "FA nut.SLDPRT", "M8"), washer = Standard("washers", "FA washer.SLDPRT", "M8"), before = Print(nut) + Print(washer);
            string ownNut = Hardware(@"Nuts & Washers\FA nut.SLDPRT"), ownWasher = Hardware(@"Nuts & Washers\FA washer.SLDPRT");
            AssemblyOf("FA sub.SLDASM", nut + "|M8");
            AssemblyOf("FA top.SLDASM", At("FA sub.SLDASM"), nut + "|M8", washer + "|M8");
            string mine = Print(At("FA sub.SLDASM")) + Print(At("FA top.SLDASM"));
            Func<string> all = delegate { return Print(nut) + Print(washer) + Print(At("FA sub.SLDASM")) + Print(At("FA top.SLDASM")); };
            Func<string> content = delegate { return string.Join(" ", new[] { nut, washer, At("FA sub.SLDASM"), At("FA top.SLDASM") }.Select(p => Print(p).Split(' ')[0])); };
            string was = content();

            Person user = new Person { Cancel = true };
            Actions(user).Do("check-in", null);
            Same("cancelled, nothing has changed", before + mine, all());
            Say("and nothing was copied", !File.Exists(ownNut) && !File.Exists(ownWasher) && !Now(nut).InVault, "");
            user.Cancel = false;
            user.LeaveOut = "FA washer.SLDPRT";
            string refused = Try(user, "check-in", "FA top.SLDASM");
            Say("a library part can't be left out", refused.Contains("FA washer.SLDPRT"), refused);
            Same("and nothing has changed", before + mine, all());
            user.LeaveOut = "";

            // The first copy isn't stored, then the second.
            foreach (string part in new[] { "FA nut.SLDPRT", "FA washer.SLDPRT" })
            {
                Failing(user, "check-in:" + part, delegate(VaultActions actions)
                {
                    try { actions.Do("check-in", new[] { At("FA top.SLDASM") }); Say("it failed", false, ""); }
                    catch (VaultException ex) { Say(part + " fails: it says how things stand", ex.Message.Contains("made to fail") && ex.Message.Contains("as before"), ex.Message); }
                });
                Same(part + " fails: nothing has changed", before + mine, all());
                Say(part + " fails: no copy is left that the vault doesn't have", !File.Exists(part == "FA nut.SLDPRT" ? ownNut : ownWasher) || Now(part == "FA nut.SLDPRT" ? ownNut : ownWasher).InVault, "");
                Say(part + " fails: the assembly is open as before", Components(Doc(At("FA top.SLDASM")), false).All(c => c.GetModelDoc2() != null), Parts(Doc(At("FA top.SLDASM"))));
                Same(part + " fails: in front", At("FA top.SLDASM"), Actions(user).ActivePath());
            }
            // The copies are stored, and the first assembly isn't.
            Failing(user, "check-in:FA sub.SLDASM", delegate(VaultActions actions)
            {
                try { actions.Do("check-in", new[] { At("FA top.SLDASM") }); Say("it failed", false, ""); }
                catch (VaultException ex) { Say("the subassembly fails: it says so", ex.Message.Contains("as before") && ex.Message.Contains("In the vault by now"), ex.Message); }
            });
            Same("the subassembly fails: everything holds what it did", was, content());
            Say("the subassembly fails: it isn't in the vault, and can be worked on", !Now(At("FA sub.SLDASM")).InVault && !Doc(At("FA top.SLDASM")).IsOpenedReadOnly(), "");
            // The subassembly is stored, and the top isn't. It has to go on with the vault's copies then.
            Failing(user, "check-in:FA top.SLDASM", delegate(VaultActions actions)
            {
                try { actions.Do("check-in", new[] { At("FA top.SLDASM") }); Say("it failed", false, ""); }
                catch (VaultException ex) { Say("the top fails: it says what is used now", ex.Message.Contains("use the vault's copies now"), ex.Message); }
            });
            AllInside("the top fails", Doc(At("FA top.SLDASM")));
            Say("the top fails: it isn't in the vault", !Now(At("FA top.SLDASM")).InVault && Now(At("FA sub.SLDASM")).InVault, "");
            Actions(user).Do("check-in", new[] { At("FA top.SLDASM") });
            Sound("and then it goes well", At("FA top.SLDASM"), Now(At("FA top.SLDASM")).State, false);
            Same("each part once", "1/1 1/1", Now(ownNut).Version + " " + Now(ownWasher).Version);
            Same("the library is as it was", before, Print(nut) + Print(washer));

            // A new version of the vault's copy fails.
            _sw.CloseAllDocuments(true);
            Grow(nut, "M10");
            AssemblyOf("FA more.SLDASM", nut + "|M10");
            string more = Print(At("FA more.SLDASM")), copy = Print(ownNut).Split(' ')[0];
            Failing(user, "check-in:FA nut.SLDPRT", delegate(VaultActions actions)
            {
                try { actions.Do("check-in", new[] { At("FA more.SLDASM") }); Say("it failed", false, ""); }
                catch (VaultException ex) { Say("a new size fails: it says so", ex.Message.Contains("as before"), ex.Message); }
            });
            Same("a new size fails: the assembly is as it was", more, Print(At("FA more.SLDASM")));
            Same("a new size fails: so is the vault's copy", copy, Print(ownNut).Split(' ')[0]);
            Sound("a new size fails: which isn't checked out", ownNut, Now(ownNut).State, false);
        }

        /// <summary>A size that Toolbox just made is in SOLIDWORKS, and not in the library's file.</summary>
        static void OutsideUnsaved()
        {
            string library = Standard("bolts and screws", "UN M8.SLDPRT", "M8 x 20"), before = Print(library), own = Hardware(@"Bolts & Screws\UN M8.SLDPRT");
            IModelDoc2 bolt = Open(library);
            Say("a size that isn't saved", bolt.AddConfiguration3("M8 x 25", "", "", 0) != null && bolt.GetSaveFlag(), "");
            AssemblyOf("UN one.SLDASM", library + "|M8 x 25");
            Same("saving the assembly doesn't save it", before, Print(library));
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("the library is as it was", before, Print(library));
            Say("the window says so", user.Notes.Contains("go into the copy only"), user.Notes);
            Same("the size is used", @"Hardware\Bolts & Screws\UN M8.SLDPRT|M8 x 25", Parts(Doc(At("UN one.SLDASM"))));
            Same("and in the vault's copy", "Default, M8 x 20, M8 x 25", string.Join(", ", new CadFile(_sw, Doc(own)).Configurations));
            Same("which is an ordinary part", 0, Doc(own).Extension.ToolboxPartType);
            _sw.CloseAllDocuments(true);
            // And once more with the next size, which the vault's doesn't have. The file has no M8 x 25, so neither has all.
            bolt = Open(library);
            bolt.AddConfiguration3("M8 x 35", "", "", 0);
            AssemblyOf("UN two.SLDASM", library + "|M8 x 35");
            string refused = Try(user, "check-in", "UN two.SLDASM");
            Say("a size that would be lost is not lost silently", refused.Contains("M8 x 25") && refused.Contains("M8 x 35"), refused);
            // With both it can.
            bolt = Doc(library);
            bolt.AddConfiguration3("M8 x 25", "", "", 0);
            Actions(user).Do("check-in", new[] { At("UN two.SLDASM") });
            Same("with both, the vault's gets the new one", "2/2 Default, M8 x 20, M8 x 25, M8 x 35", Now(own).Version + " " +
                string.Join(", ", new CadFile(_sw, Doc(own)).Configurations.OrderBy(c => c, StringComparer.Ordinal)));
            Same("the library is still as it was", before, Print(library));
        }

        static void OutsideQuiet()
        {
            string library = Standard("bearings", "QU 608.SLDPRT", "608"), before = Print(library);
            AssemblyOf("QU top.SLDASM", library + "|608");
            object answer = Quiet.CheckIn(_helper, _sw, At("QU top.SLDASM"), "From a program", false);
            Sound("the assembly", At("QU top.SLDASM"), Now(At("QU top.SLDASM")).State, false);
            Sound("the bearing", Hardware(@"Bearings\QU 608.SLDPRT"), Now(At("QU top.SLDASM")).State, false);
            AllInside("without a window", Doc(At("QU top.SLDASM")));
            string notes = string.Join("; ", (List<string>)answer.GetType().GetProperty("notes").GetValue(answer, null));
            Say("it answers with what was copied", notes.Contains(@"QU 608.SLDPRT: Will be copied to Hardware\Bearings"), notes);
            Same("and the number", Now(At("QU top.SLDASM")).PartNumber, answer.GetType().GetProperty("part_number").GetValue(answer, null));
            Same("the library is as it was", before, Print(library));
        }

        static void OutsideElsewhere()
        {
            string library = Standard("nuts", "EL M5.SLDPRT", "M5", "M5 thin"), before = Print(library);
            AssemblyOf("EL top.SLDASM", library + "|M5", library + "|M5 thin");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            // The other computer has a vault folder of its own, no library, and not this one's vault folder either.
            string own = Hardware(@"Nuts & Washers\EL M5.SLDPRT"), there = null;
            File.Move(library, library + ".gone");
            File.Move(own, own + ".gone");
            try
            {
                Elsewhere(delegate
                {
                    there = _helper.Run("open", "EL top.SLDASM").Text("path");
                    IModelDoc2 top = Open(there);
                    Same("it finds its own copy, by size", there.Substring(0, there.IndexOf("\\Edge ")) + @"\Hardware\Nuts & Washers\EL M5.SLDPRT M5, M5 thin",
                        string.Join(" ", Components(top, true).Select(c => c.GetPathName()).Distinct()) + " " + string.Join(", ", Components(top, true).Select(c => c.ReferencedConfiguration).OrderBy(c => c)));
                    Same("and nothing is missing", 0, Components(top, true).Count(c => c.GetModelDoc2() == null));
                    _sw.CloseAllDocuments(true);
                });
            }
            finally
            {
                File.Move(own + ".gone", own);
                File.Move(library + ".gone", library);
            }
            Same("the library is as it was", before, Print(library));
        }

        /// <summary>Check in on the library's part itself, chosen in the panel or in front, would write into the library.</summary>
        static void LibraryAlone()
        {
            string library = Standard("nuts", "AL nut.SLDPRT", "M8"), before = Print(library);
            AssemblyOf("AL top.SLDASM", library + "|M8");
            Person user = new Person();
            foreach (string how in new[] { "open", "closed" })
            {
                if (how == "closed") _sw.CloseAllDocuments(true);
                string refused = "";
                try { Actions(user).Do("check-in", new[] { library }); }
                catch (VaultException ex) { refused = ex.Message; }
                Say(how + ", refused, with what to do", refused.Contains(library) && refused.Contains("Check in the assembly"), refused);
                Same(how + ", the library is as it was", before, Print(library));
                Say(how + ", and the vault doesn't have it", !Now(library).InVault, "");
            }
            Actions(user).Do("check-in", new[] { At("AL top.SLDASM") });
            Sound("with the assembly it goes", Hardware(@"Nuts & Washers\AL nut.SLDPRT"), Now(At("AL top.SLDASM")).State, false);
            Same("and the library is still as it was", before, Print(library));
        }

        /// <summary>The library's file as the next version would throw away what was changed in the vault's copy.</summary>
        static void EditedInVault()
        {
            string library = Standard("washers", "ED 10.SLDPRT", "M10"), own = Hardware(@"Nuts & Washers\ED 10.SLDPRT");
            AssemblyOf("ED one.SLDASM", library + "|M10");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-out", new[] { own });
            new CadFile(_sw, Open(own)).WriteProperty("Description", "Typed in the vault");
            Actions(user).Do("check-in", new[] { own });
            _sw.CloseAllDocuments(true);
            Grow(library, "M12");
            AssemblyOf("ED two.SLDASM", library + "|M12");
            string mine = Print(At("ED two.SLDASM")), refused = Try(user, "check-in", "ED two.SLDASM");
            Say("refused, with the size and what to do", refused.Contains("M12") && refused.Contains("changed") && refused.Contains("Check out " + own), refused);
            Same("nothing has changed", "2/2 Typed in the vault " + mine, Now(own).Version + " " + Card(own).Text("Description") + " " + Print(At("ED two.SLDASM")));
            _sw.CloseAllDocuments(true);

            // What the message says to do.
            Actions(user).Do("check-out", new[] { own });
            Open(own).AddConfiguration3("M12", "", "", 0);
            Actions(user).Do("check-in", new[] { own });
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-in", new[] { At("ED two.SLDASM") });
            Sound("with the size added by hand it goes", At("ED two.SLDASM"), Now(At("ED two.SLDASM")).State, false);
            Same("and what was typed is still there", "Typed in the vault", Card(own).Text("Description"));
            _sw.CloseAllDocuments(true);

            // A copy from before PDMLite noted whether it was changed: nobody can tell.
            library = Standard("washers", "ED old.SLDPRT", "M10");
            own = Hardware(@"Nuts & Washers\ED old.SLDPRT");
            AssemblyOf("ED three.SLDASM", library + "|M10");
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-out", new[] { own });
            CadFile old = new CadFile(_sw, Open(own));
            old.WriteProperty("PDMLiteLibrary", string.Join("|", Property(Doc(own), "PDMLiteLibrary").Split('|').Take(2)));
            old.Save();
            _sw.CloseAllDocuments(true);
            StoreAsItIs(own);
            Grow(library, "M12");
            AssemblyOf("ED four.SLDASM", library + "|M12");
            refused = Try(user, "check-in", "ED four.SLDASM");
            Say("one without the note is refused too", refused.Contains("M12") && refused.Contains("Check out " + own), refused);
        }

        /// <summary>Taking a part in closes the assembly, and with it every part that is only open in it.</summary>
        static void BesideUnsaved()
        {
            string library = Standard("nuts", "BE nut.SLDPRT", "M8"), plate = At("BE plate.SLDPRT");
            Part("BE plate.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            AssemblyOf("BE top.SLDASM", plate, library + "|M8");
            _sw.CloseAllDocuments(true);
            string mine = Print(At("BE top.SLDASM"));
            Open(At("BE top.SLDASM"));
            ChangeInside(plate);
            Person user = new Person { Yes = false };
            string refused = Try(user, "check-in", "BE top.SLDASM");
            Say("a part that isn't checked out is asked about", user.Asked.Exists(a => a.Contains("BE plate.SLDPRT")), string.Join("; ", user.Asked));
            Say("no leaves everything", refused != "" && !Now(At("BE top.SLDASM")).InVault && Print(At("BE top.SLDASM")) == mine, refused);
            Same("and the change", "Only in memory", Property(Doc(plate), "Description"));
            Actions(user).Do("check-out", new[] { plate });
            user.LeaveOut = "BE plate.SLDPRT";
            refused = Try(user, "check-in", "BE top.SLDASM");
            Say("one that can be saved is refused", refused.Contains("Save or close these first") && refused.Contains("BE plate.SLDPRT"), refused);
            Same("and still has the change", "Only in memory", Property(Doc(plate), "Description"));
            user.LeaveOut = "";
            Actions(user).Do("check-in", new[] { At("BE top.SLDASM") });
            Same("checked in together, the change is in the vault", "Only in memory", Card(plate).Text("Description"));
            AllInside("together", Doc(At("BE top.SLDASM")));
        }

        /// <summary>The check-in fails, and just then another program holds the assembly, so that it can't be put back.</summary>
        static void NotPutBack()
        {
            string library = Standard("nuts", "NP nut.SLDPRT", "M8"), top = At("NP top.SLDASM"), said = "";
            AssemblyOf("NP top.SLDASM", library + "|M8");
            string was = Print(top).Split(' ')[0];
            bool stop = false;
            Thread holder = new Thread(delegate()
            {
                FileStream held = null;
                while (!stop && held == null)
                {
                    try { if (Print(top).Split(' ')[0] != was) held = new FileStream(top, FileMode.Open, FileAccess.Read, FileShare.Read); }
                    catch (IOException) { }
                    Thread.Sleep(5);
                }
                while (!stop) Thread.Sleep(20);
                if (held != null) held.Dispose();
            });
            holder.Start();
            try
            {
                Failing(new Person(), "check-in:NP top.SLDASM", delegate(VaultActions actions)
                {
                    try { actions.Do("check-in", new[] { top }); }
                    catch (VaultException ex) { said = ex.Message; }
                });
            }
            finally { stop = true; holder.Join(); }
            Say("the test held it", Print(top).Split(' ')[0] != was, "");
            Say("it still says what failed", said.Contains("made to fail") || said.Contains("could not save"), said);
            Say("it doesn't say that it is as before", said.Contains("could not be put back") && !said.Contains("NP top.SLDASM is as before"), said);
            string kept = Directory.GetDirectories(Path.GetTempPath(), "pdmlite-library-*").FirstOrDefault(said.Contains);
            Say("and names a folder that is there", kept != null, said);
            if (kept == null) return;
            Say("with the assembly from before in it", Directory.GetFiles(kept, "NP top.SLDASM", SearchOption.AllDirectories).Any(f => Print(f).Split(' ')[0] == was), "");
            _sw.CloseAllDocuments(true);
            Directory.Delete(kept, true);
        }

        /// <summary>The check-in of the new copy fails, and another program holds it, so that it can't be taken away again.</summary>
        static void NotRemoved()
        {
            string library = Standard("nuts", "NR nut.SLDPRT", "M8"), top = At("NR top.SLDASM"), there = Hardware(@"Nuts & Washers\NR nut.SLDPRT"), said = "";
            AssemblyOf("NR top.SLDASM", library + "|M8");
            bool stop = false;
            FileStream held = null;
            Thread holder = new Thread(delegate()
            {
                while (!stop && held == null)
                {
                    try { if (File.Exists(there)) held = new FileStream(there, FileMode.Open, FileAccess.Read, FileShare.Read); }
                    catch (IOException) { }
                    Thread.Sleep(2);
                }
            });
            holder.Start();
            try
            {
                try { Actions(new Person()).Do("check-in", new[] { top }); }
                catch (VaultException ex) { said = ex.Message; }
                catch (IOException ex) { said = "IOException: " + ex.Message; }
            }
            finally { stop = true; holder.Join(); if (held != null) held.Dispose(); }
            Say("the test held it", File.Exists(there) && !Now(there).InVault, "");
            Say("it says what failed, and names the copy that is left", said.Contains("could not be removed") && said.Contains(there) && !said.StartsWith("IOException"), said);
            if (File.Exists(there)) { File.SetAttributes(there, FileAttributes.Normal); File.Delete(there); }
        }

        static void PutBack()
        {
            // In the vault with a path outside, checked out, and not changed since.
            string library = Standard("nuts", "PB nut.SLDPRT", "M8"), top = At("PB top.SLDASM"), said = "";
            AssemblyOf("PB top.SLDASM", library + "|M8");
            _sw.CloseAllDocuments(true);
            StoreAsItIs(library);
            File.SetAttributes(library, FileAttributes.Normal);
            StoreAsItIs(top, library);
            Actions(new Person()).Do("check-out", new[] { top });
            string was = Print(top).Split(' ')[0];
            Failing(new Person(), "check-in:PB top.SLDASM", delegate(VaultActions actions)
            {
                try { actions.Do("check-in", new[] { top }); }
                catch (VaultException ex) { said = ex.Message; }
            });
            Same("put back", was, Print(top).Split(' ')[0]);
            Say("and it says so", said.Contains("PB top.SLDASM is as before"), said);

            // The very same file lies where the copy goes, and isn't in the vault. This check-in didn't put it there.
            string twin = Standard("nuts", "PB twin.SLDPRT", "M8"), there = Hardware(@"Nuts & Washers\PB twin.SLDPRT");
            Directory.CreateDirectory(Path.GetDirectoryName(there));
            File.Copy(twin, there);
            was = Print(there).Split(' ')[0];
            AssemblyOf("PB second.SLDASM", twin + "|M8");
            Failing(new Person(), "check-in:PB twin.SLDPRT", delegate(VaultActions actions)
            {
                try { actions.Do("check-in", new[] { At("PB second.SLDASM") }); Say("it failed", false, ""); }
                catch (VaultException) { }
            });
            Same("a file that was there before stays as it was", was, File.Exists(there) ? Print(there).Split(' ')[0] : "(gone)");
        }

        /// <summary>
        /// SOLIDWORKS holds on to the folders it opened something from, so one for looks stays, and one for each release. Nothing is
        /// in them, and they go when they are old.
        /// </summary>
        static void NoFoldersLeft()
        {
            Func<HashSet<string>> folders = delegate { return new HashSet<string>(Directory.GetDirectories(Path.GetTempPath(), "pdmlite-*").Where(f => !f.Contains("-kept-"))); };
            HashSet<string> before = folders();
            string library = Standard("nuts", "NF nut.SLDPRT", "M8");
            AssemblyOf("NF one.SLDASM", library + "|M8");
            _sw.CloseAllDocuments(true);
            Person user = new Person();
            Actions(user).Do("check-in", new[] { At("NF one.SLDASM") });
            AssemblyOf("NF two.SLDASM", library + "|M8");
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-in", new[] { At("NF two.SLDASM") });
            // The one that an earlier case made is used again.
            List<string> left = folders().Except(before).ToList();
            Say("after check-ins, at most the one for looks", left.Count == 0 || left.Count == 1 && left[0].Contains("pdmlite-look-"), string.Join(", ", left));
            user.NewName = "NF renamed.SLDPRT";
            Actions(user).Do("rename", new[] { Hardware(@"Nuts & Washers\NF nut.SLDPRT") });
            foreach (string step in new[] { "Check", "Approve", "Release" }) Actions(user).Do("step:" + step, new[] { At("NF one.SLDASM") });
            left = folders().Except(before).ToList();
            Say("after a rename and a release, two at most", left.Count <= 2, string.Join(", ", left));
            Same("and no copy is left in them", "", string.Join(", ", left.SelectMany(f => Directory.GetFiles(f, "*", SearchOption.AllDirectories))));

            string place = Beyond("sweep"), old = "pdmlite-look-0123abcd", kept = "pdmlite-library-0123abcd", fresh = "pdmlite-look-4567abcd", other = "pdmlite-look-mine", held = "pdmlite-release-abc123";
            foreach (string name in new[] { old, kept, fresh, other, held, "pdmlite-release-abc124" })
            {
                Directory.CreateDirectory(Path.Combine(place, name));
                if (name == held) File.WriteAllText(Path.Combine(place, name, "held.txt"), "");
                if (name != fresh) Directory.SetLastWriteTimeUtc(Path.Combine(place, name), DateTime.UtcNow.AddDays(-8));
            }
            Library.Sweep(place);
            Same("only old ones of ours are swept", string.Join(", ", new[] { kept, fresh, other, held }.OrderBy(n => n, StringComparer.Ordinal)),
                string.Join(", ", Directory.GetDirectories(place).Select(f => Path.GetFileName(f)).OrderBy(n => n, StringComparer.Ordinal)));
        }
    }
}
