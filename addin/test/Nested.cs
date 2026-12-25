// Assemblies in assemblies, and the kinds of component that aren't a plain file in the vault folder: inside the assembly
// itself, mirrored, made in place, missing, outside the folder, or from a Toolbox. Same rules as Edges.cs.
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using System.Web.Script.Serialization;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Test
{
    static partial class Driver
    {
        static Dictionary<string, Action> NestedCases()
        {
            return new Dictionary<string, Action>
            {
                { "nested three levels", ThreeLevels }, { "nested only the bottom changes", OnlyTheBottom }, { "nested all out", AllOut },
                { "nested shared part in configurations", SharedPart }, { "nested suppressed and lightweight", SuppressedLevels },
                { "nested virtual part made a file", VirtualMadeFile }, { "nested files inside a virtual assembly", InsideVirtual },
                { "nested rename inside a virtual assembly", RenameInsideVirtual }, { "nested caret in a name", CaretInName },
                { "nested missing two levels down", MissingBelow }, { "nested outside the vault folder", Outside },
                { "nested same name outside", SameNameOutside }, { "nested toolbox part", ToolboxPart },
                { "nested rename two levels up", RenameTwoUp }, { "nested pattern and mirror", PatternAndMirror },
                { "nested made in context", MadeInContext }, { "nested subassembly in context", AssemblyInContext },
                { "nested assembly drawing", AssemblyDrawing }, { "nested drawing of a virtual part", DrawingOfVirtual },
                { "nested replaced component", ReplacedComponent },
            };
        }

        /// <summary>What the latest version of a file uses, as the vault has it: "name version xQuantity configuration".</summary>
        static string Uses(string name)
        {
            // The helper has no command for this, so the server is asked, with a key that can only read.
            string answer;
            using (WebClient web = new WebClient { Encoding = Encoding.UTF8 })
            {
                web.Headers["Authorization"] = "Bearer " + Environment.GetEnvironmentVariable("PDMLITE_TEST_KEY");
                answer = web.DownloadString(Environment.GetEnvironmentVariable("PDMLITE_TEST_SERVER") + "/api/v1/files/" + Uri.EscapeDataString(name) +
                    "/versions/" + Now(At(name)).Latest + "/references");
            }
            List<string> lines = ((IEnumerable)new JavaScriptSerializer().DeserializeObject(answer)).Cast<object>().Select(u => new Answer(u)).ToList().ConvertAll(u => u.Text("name") + " " + u.Text("version") + " x" + u.Text("quantity") +
                (u.Text("configuration") == "" || u.Text("configuration") == "Default" ? "" : " " + u.Text("configuration")));
            lines.Sort(StringComparer.Ordinal);
            return string.Join(", ", lines);
        }

        static IEnumerable<IComponent2> Components(IModelDoc2 assembly, bool topOnly)
        {
            Array all = ((IAssemblyDoc)assembly).GetComponents(topOnly) as Array;
            return all == null ? new IComponent2[0] : all.Cast<IComponent2>();
        }

        /// <summary>By file name, because SOLIDWORKS lists them in no order worth relying on.</summary>
        static IComponent2 Component(IModelDoc2 assembly, string file)
        {
            return Components(assembly, true).First(c => string.Equals(Path.GetFileName(c.GetPathName()), file, StringComparison.OrdinalIgnoreCase));
        }

        static void Put(IModelDoc2 assembly, string file, double x)
        {
            Say("a component went in", ((IAssemblyDoc)assembly).AddComponent5(At(file), 0, "", false, "", x, 0, 0) != null, file);
        }

        static void Wipe(string path)
        {
            File.SetAttributes(path, FileAttributes.Normal);
            File.Delete(path);
        }

        static string Try(Person user, string action, params string[] files)
        {
            try { Actions(user).Do(action, files.Select(At).ToArray()); return ""; }
            catch (VaultException ex) { return ex.Message; }
        }

        static void Steps(Person user, string file, params string[] steps)
        {
            foreach (string step in steps) Actions(user).Do("step:" + step, new[] { At(file) });
        }

        static string States(params string[] files) { return string.Join(", ", files.Select(f => Now(At(f)).State + " " + Now(At(f)).Version)); }

        static bool OnlyWeights(Person user) { return user.Told.TrueForAll(t => t.Contains("no material") || t.Contains("unit of mass")); }

        /// <summary>A bolt twice and a plate in a subassembly, that twice and a bolt in another, and that with a plate at the top.</summary>
        static string[] Levels(string mark)
        {
            string bolt = mark + " bolt.SLDPRT", plate = mark + " plate.SLDPRT", sub = mark + " sub.SLDASM", mid = mark + " mid.SLDASM", top = mark + " top.SLDASM";
            Part(bolt);
            Part(plate);
            Assembly(sub, bolt, bolt, plate);
            Assembly(mid, sub, sub, bolt);
            Assembly(top, mid, plate);
            return new[] { bolt, plate, sub, mid, top };
        }

        static void ThreeLevels()
        {
            string[] all = Levels("L");
            string bolt = all[0], plate = all[1], sub = all[2], mid = all[3], top = all[4];
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("all of it is offered, each once", string.Join(", ", all.OrderBy(n => n).Select(n => "+" + n)),
                string.Join(", ", user.Offered.Split(new[] { ", " }, StringSplitOptions.None).OrderBy(n => n)));
            foreach (string name in all) Sound("added, " + name, At(name), Now(At(name)).State, false);
            Same("the bottom", bolt + " 1 x2, " + plate + " 1 x1", Uses(sub));
            Same("the middle", bolt + " 1 x1, " + sub + " 1 x2", Uses(mid));
            Same("the top", mid + " 1 x1, " + plate + " 1 x1", Uses(top));
            Say("nothing to complain about but weights", OnlyWeights(user), string.Join("; ", user.Told));

            // From the bottom up, and nothing before what it uses.
            user.LeaveOut = string.Join(" ", bolt, plate, sub, mid);
            Steps(user, top, "Check", "Approve");
            Same("the top alone was moved", "Approved 1/1", States(top));
            user.Yes = false;
            user.LeaveOut = "";
            Say("the top is refused, by the names of what isn't released", Try(user, "step:Release", top).Length > 0 && States(top) == "Approved 1/1", States(top));
            Say("which are said", user.Asked.Concat(user.Told).Any(t => t.Contains(mid)) || Try(user, "step:Release", top).Contains(mid), Try(user, "step:Release", top));
            foreach (string name in new[] { bolt, plate, sub, mid })
            {
                user.LeaveOut = string.Join(" ", all.Where(other => other != name));
                Steps(user, name, "Check", "Approve");
                if (name == mid)
                {
                    user.LeaveOut = mid;
                    user.Asked.Clear();
                    Say("still refused with one left", (Try(user, "step:Release", top) + string.Join(" ", user.Asked)).Contains(mid) && States(top) == "Approved 1/1", States(top));
                    user.LeaveOut = top;
                }
                Steps(user, name, "Release");
                Sound("released, " + name, At(name), "Released", false);
            }
            user.LeaveOut = "";
            Steps(user, top, "Release");
            Sound("released, " + top, At(top), "Released", false);
            Say("and says so in the file", Property(Doc(At(top)), "ApprovedBy") == "TT", "");
            Say("nothing opened for the approval is left behind", _sw.GetDocuments() == null || ((Array)_sw.GetDocuments()).Cast<IModelDoc2>().All(d => d.GetPathName().StartsWith(_folder, StringComparison.OrdinalIgnoreCase)), "");

            // A small edit at the bottom leaves everything above as it was released.
            Steps(user, bolt, "Minor Edit");
            Actions(user).Do("check-out", new[] { At(bolt) });
            new CadFile(_sw, Doc(At(bolt))).WriteProperty("Description", "Typo");
            Actions(user).Do("check-in", new[] { At(bolt) });
            Steps(user, bolt, "Finish Minor Edit");
            foreach (string name in all) Say("after a small edit below: " + name, Now(At(name)).State == "Released" && !Now(At(name)).Changed, Now(At(name)).State + " " + Now(At(name)).Version);

            // Everything in one go, a revision later.
            foreach (string name in new[] { top, mid }) Steps(user, name, "New Revision");
            foreach (string name in new[] { mid, top })
            {
                Actions(user).Do("check-out", new[] { At(name) });
                user.LeaveOut = string.Join(" ", all.Where(other => other != name));
                Actions(user).Do("check-in", new[] { At(name) });
                user.LeaveOut = "";
            }
            Steps(user, top, "Check", "Approve", "Release");
            Same("two levels released together", "1 1 0", Now(At(top)).Revision + " " + Now(At(mid)).Revision + " " + Now(At(sub)).Revision);
            Say("with everything open and in front", Actions(user).ActivePath() == At(top), Actions(user).ActivePath());

            // As a computer that has nothing yet gets it.
            _sw.CloseAllDocuments(true);
            foreach (string name in all) Wipe(At(name));
            Actions(user).Do("get-latest", new[] { At(top) });
            Say("one name brings all of it", all.All(name => File.Exists(At(name))), "");
            foreach (string name in all) Sound("fresh, " + name, At(name), "Released", false);
            IModelDoc2 opened = Open(At(top));
            Same("and it opens whole", 11, Components(opened, false).Count(c => c.GetModelDoc2() != null));
        }

        static void OnlyTheBottom()
        {
            string[] all = Levels("B");
            string bolt = all[0], sub = all[2], mid = all[3], top = all[4];
            Person user = new Person { Yes = false };
            Actions(user).Do("check-in", null);
            File.Copy(At(bolt), At("old.bin"));
            // The top stays open and in front.
            Actions(user).Do("check-out", new[] { At(bolt) });
            foreach (string name in all.Skip(1)) Sound("only the bolt is out, " + name, At(name), Now(At(name)).State, false);
            new CadFile(_sw, Doc(At(bolt))).WriteProperty("Description", "Newest");
            Actions(user).Do("check-in", new[] { At(bolt) });
            Same("only the bolt has a new version", "2/2 1/1 1/1 1/1 1/1", string.Join(" ", all.Select(n => Now(At(n)).Version)));
            Same("the top is still in front", At(top), Actions(user).ActivePath());
            Same("the subassembly still records the bolt it was built with", bolt + " 1 x2, " + all[1] + " 1 x1", Uses(sub));

            // An old bolt on disk, and Get latest from each level. Then nothing old is left open.
            foreach (string name in new[] { sub, mid, top })
            {
                _sw.CloseAllDocuments(true);
                File.SetAttributes(At(bolt), FileAttributes.Normal);
                File.Copy(At("old.bin"), At(bolt), true);
                File.SetAttributes(At(bolt), FileAttributes.ReadOnly);
                Open(At(name));
                user.Told.Clear();
                user.Yes = true;
                Actions(user).Do("get-latest", null);
                Same(name + ": the bolt is the newest", "2/2 Newest", Now(At(bolt)).Version + " " + Property(Doc(At(bolt)), "Description"));
                Say(name + ": nothing to complain about", user.Told.Count == 0, string.Join("; ", user.Told));
                Same(name + ": still in front", At(name), Actions(user).ActivePath());
            }

            // The bolt was never released in the version that the subassembly was built with.
            user.Yes = false;
            Steps(user, top, "Check", "Approve");
            Say("all five went along", all.All(n => Now(At(n)).State == "Approved"), States(all));
            string refused = Try(user, "step:Release", top);
            string said = refused + string.Join(" ", user.Asked);
            Say("a subassembly built with an older bolt can't be released", said.Contains("uses version 1 of " + bolt), said);
            Say("and then none is", all.All(n => Now(At(n)).State == "Approved"), States(all));
            user.Comment = "Rebuild with the new bolt";
            Steps(user, top, "Send back");
            foreach (string name in all.Where(n => Now(At(n)).State == "Approved").ToList()) Steps(user, name, "Send back");
            foreach (string name in new[] { sub, mid, top })
            {
                Actions(user).Do("check-out", new[] { At(name) });
                Actions(user).Do("check-in", new[] { At(name) });
            }
            Same("checked in again, it records the new one", bolt + " 2 x2, " + all[1] + " 1 x1", Uses(sub));
            Steps(user, top, "Check", "Approve", "Release");
            Say("and all of it is released from the top", all.All(n => Now(At(n)).State == "Released"), States(all));
        }

        /// <summary>Everything checked out, one part changed, and only the top one chosen for the check-in.</summary>
        static void AllOut()
        {
            string[] all = Levels("O");
            string bolt = all[0], sub = all[2], mid = all[3], top = all[4];
            Person user = new Person { Keep = true };
            Actions(user).Do("check-in", null);
            Same("all stay out", "True True True True True", string.Join(" ", all.Select(n => Now(At(n)).HeldHere.ToString())));
            new CadFile(_sw, Doc(At(bolt))).WriteProperty("Description", "Changed");
            Doc(At(bolt)).SetSaveFlag();
            user.Keep = false;
            Actions(user).Do("check-in", new[] { At(top) });
            Say("the changed bolt is ticked", user.Offered.Contains("+" + bolt), user.Offered);
            Same("the bolt is stored", "2/2 False", Now(At(bolt)).Version + " " + Now(At(bolt)).HeldHere);
            Say("the top is stored", Now(At(top)).Latest == 2 && !Now(At(top)).HeldHere, Now(At(top)).Version);
            // SOLIDWORKS marks what uses a changed part as changed too, so what was offered depends on that.
            Console.WriteLine("       offered: " + user.Offered + "; the top uses " + Uses(top) + "; the middle " + Uses(mid) + "; the bottom " + Uses(sub));
            foreach (string name in all.Where(n => Now(At(n)).HeldHere).ToList()) Actions(user).Do("check-in", new[] { At(name) });
            foreach (string name in all) Sound("in again, " + name, At(name), Now(At(name)).State, false);
        }

        static void SharedPart()
        {
            IModelDoc2 pin = Part("C pin.SLDPRT");
            foreach (string name in new[] { "Long", "Short & thick" }) Say("configuration " + name, pin.AddConfiguration3(name, "", "", 0) != null, "");
            pin.ShowConfiguration2("Default");
            new CadFile(_sw, pin).Save();
            IModelDoc2 left = Assembly("C left.SLDASM", "C pin.SLDPRT", "C pin.SLDPRT", "C pin.SLDPRT");
            List<IComponent2> pins = Components(left, true).ToList();
            pins[0].ReferencedConfiguration = "Long";
            pins[1].ReferencedConfiguration = "Short & thick";
            left.ForceRebuild3(false);
            new CadFile(_sw, left).Save();
            IModelDoc2 right = Assembly("C right.SLDASM", "C pin.SLDPRT", "C pin.SLDPRT");
            foreach (IComponent2 one in Components(right, true).ToList()) one.ReferencedConfiguration = "Long";
            Say("a configuration of an assembly", right.AddConfiguration3("Fewer", "", "", 0) != null, "");
            Components(right, true).First().SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            right.ShowConfiguration2("Default");
            right.ForceRebuild3(false);
            new CadFile(_sw, right).Save();
            IModelDoc2 top = Assembly("C top.SLDASM", "C left.SLDASM", "C right.SLDASM", "C right.SLDASM", "C pin.SLDPRT");
            Components(top, true).First(c => c.GetPathName().EndsWith("C right.SLDASM")).ReferencedConfiguration = "Fewer";
            top.ForceRebuild3(false);
            new CadFile(_sw, top).Save();
            Person user = new Person();
            Actions(user).Do("check-in", null);
            foreach (string name in new[] { "C pin.SLDPRT", "C left.SLDASM", "C right.SLDASM", "C top.SLDASM" }) Sound(name, At(name), Now(At(name)).State, false);
            Same("each configuration of one part", "C pin.SLDPRT 1 x1, C pin.SLDPRT 1 x1 Long, C pin.SLDPRT 1 x1 Short & thick", Uses("C left.SLDASM"));
            Same("the active configuration of an assembly counts", "C pin.SLDPRT 1 x2 Long", Uses("C right.SLDASM"));
            Same("two configurations of one assembly", "C left.SLDASM 1 x1, C pin.SLDPRT 1 x1, C right.SLDASM 1 x1, C right.SLDASM 1 x1 Fewer", Uses("C top.SLDASM"));
            Same("every user is known", "C left.SLDASM 1, C right.SLDASM 1, C top.SLDASM 1", UsedBy(_helper, "C pin.SLDPRT"));
            Steps(user, "C top.SLDASM", "Check", "Approve", "Release");
            Same("released together, the references go on", "C left.SLDASM 2 x1, C pin.SLDPRT 2 x1, C right.SLDASM 2 x1, C right.SLDASM 2 x1 Fewer", Uses("C top.SLDASM"));
            Say("and the configurations are as they were", Components(Doc(At("C top.SLDASM")), true).Count(c => c.ReferencedConfiguration == "Fewer") == 1, "");
        }

        static void SuppressedLevels()
        {
            string[] all = Levels("S");
            string bolt = all[0], sub = all[2], mid = all[3], top = all[4];
            IModelDoc2 middle = Doc(At(mid)), upper = Doc(At(top));
            Activate(At(mid));
            foreach (IComponent2 one in Components(middle, true).Where(c => c.GetPathName().EndsWith(sub)).ToList())
                one.SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            new CadFile(_sw, middle).Save();
            Activate(At(top));
            Component(upper, all[1]).SetSuppression2((int)swComponentSuppressionState_e.swComponentLightweight);
            new CadFile(_sw, upper).Save();
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Say("what is suppressed is offered with all below it", user.Offered.Contains("+" + sub) && user.Offered.Contains("+" + bolt), user.Offered);
            foreach (string name in all) Sound("suppressed below, " + name, At(name), Now(At(name)).State, false);
            Same("a suppressed subassembly is used", bolt + " 1 x1, " + sub + " 1 x1", Uses(mid));
            Same("so is a lightweight part", mid + " 1 x1, " + all[1] + " 1 x1", Uses(top));

            // Suppressed at one level and not at the other, and opened again from closed.
            _sw.CloseAllDocuments(true);
            Actions(user).Do("check-out", new[] { At(top) });
            Open(At(top));
            foreach (IComponent2 one in Components(Doc(At(top)), true).ToList()) one.SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            Actions(user).Do("check-in", null);
            Sound("everything in it suppressed", At(top), Now(At(top)).State, false);
            Same("all is still used", mid + " 1 x1, " + all[1] + " 1 x1", Uses(top));
            Steps(user, top, "Check", "Approve", "Release");
            Say("released with it", all.All(n => Now(At(n)).State == "Released"), States(all));
            Say("and still suppressed", Components(Doc(At(top)), true).All(c => c.IsSuppressed()), "");
        }

        static IComponent2 NewVirtual(IModelDoc2 assembly)
        {
            Component2 made;
            int code = ((IAssemblyDoc)assembly).InsertNewVirtualPart(null, out made);
            Say("a virtual part", made != null && made.IsVirtual, "code " + code);
            new CadFile(_sw, assembly).Save();
            // Taking a component inside can leave one of its parts in front.
            Activate(assembly.GetPathName());
            return made;
        }

        static void VirtualMadeFile()
        {
            Part("V plain.SLDPRT");
            IModelDoc2 assembly = Assembly("V holder.SLDASM", "V plain.SLDPRT");
            string inside = Path.GetFileName(NewVirtual(assembly).GetPathName());
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("only files are offered", "+V holder.SLDASM, +V plain.SLDPRT", user.Offered);
            Same("and recorded", "V plain.SLDPRT 1 x1", Uses("V holder.SLDASM"));
            Say("the vault has no file for what is inside", _helper.Search("^").Count == 0, inside);
            Say("and nobody is left thinking otherwise", OnlyWeights(user), string.Join("; ", user.Told));

            // Opened again, it is still in there.
            _sw.CloseAllDocuments(true);
            assembly = Open(At("V holder.SLDASM"));
            Same("still inside", 1, Components(assembly, true).Count(c => c.IsVirtual));

            // Saved as a file of its own.
            Actions(user).Do("check-out", null);
            IComponent2 one = Components(assembly, true).First(c => c.IsVirtual);
            one.Select4(false, null, false);
            Say("made a file", one.SaveVirtualComponent(At("V was inside.SLDPRT")) && File.Exists(At("V was inside.SLDPRT")), "");
            new CadFile(_sw, assembly).Save();
            Same("SOLIDWORKS uses the file", 0, Components(assembly, true).Count(c => c.IsVirtual));
            user.Told.Clear();
            Actions(user).Do("check-in", null);
            Say("now it is offered", user.Offered.Contains("+V was inside.SLDPRT"), user.Offered);
            foreach (string name in new[] { "V holder.SLDASM", "V was inside.SLDPRT" }) Sound("made a file, " + name, At(name), Now(At(name)).State, false);
            Same("and recorded with the other", "V plain.SLDPRT 1 x1, V was inside.SLDPRT 1 x1", Uses("V holder.SLDASM"));
            Same("with a number of its own", Now(At("V was inside.SLDPRT")).PartNumber, Property(Doc(At("V was inside.SLDPRT")), "PartNo"));
            Steps(user, "V holder.SLDASM", "Check", "Approve", "Release");
            Same("released together", "Released 2/2, Released 3/3", States("V was inside.SLDPRT", "V holder.SLDASM"));

            // And the other way: a file that is taken into the assembly.
            Steps(user, "V holder.SLDASM", "New Revision");
            Actions(user).Do("check-out", new[] { At("V holder.SLDASM") });
            Activate(At("V holder.SLDASM"));
            assembly = Doc(At("V holder.SLDASM"));
            Say("taken inside", Component(assembly, "V plain.SLDPRT").MakeVirtual2(false), "");
            Actions(user).Do("check-in", null);
            Same("no longer recorded", "V was inside.SLDPRT 2 x1", Uses("V holder.SLDASM"));
            Sound("the file itself stays as it was", At("V plain.SLDPRT"), "Released", false);
        }

        /// <summary>Two plates, one of them also beside it, in a subassembly that only exists inside the top one.</summary>
        static IModelDoc2 WithVirtualAssembly(string mark)
        {
            foreach (string part in new[] { " a.SLDPRT", " b.SLDPRT" }) Part(mark + part);
            Assembly(mark + " inner.SLDASM", mark + " a.SLDPRT", mark + " a.SLDPRT", mark + " b.SLDPRT");
            IModelDoc2 top = Assembly(mark + " top.SLDASM", mark + " a.SLDPRT", mark + " inner.SLDASM");
            Say("taken inside", Component(top, mark + " inner.SLDASM").MakeVirtual2(false), "");
            NewVirtual(top);
            return top;
        }

        static void InsideVirtual()
        {
            IModelDoc2 top = WithVirtualAssembly("I");
            string path = At("I top.SLDASM");
            Person user = new Person { LeaveOut = "I b.SLDPRT" };
            Denied("a part that is only used in there has to be in the vault too", "I b.SLDPRT is not in the vault", delegate { Actions(user).Do("check-in", null); });
            user.LeaveOut = "";
            Actions(user).Do("check-in", null);
            Say("it is offered", user.Offered.Contains("+I b.SLDPRT"), user.Offered);
            Same("everything it needs is recorded", "I a.SLDPRT 1 x3, I b.SLDPRT 1 x1", Uses("I top.SLDASM"));

            // Closed, so that SOLIDWORKS can't look inside, and then nothing but the top is asked for.
            _sw.CloseAllDocuments(true);
            foreach (string name in new[] { "I a.SLDPRT", "I b.SLDPRT", "I top.SLDASM" }) Wipe(At(name));
            Actions(user).Do("get-latest", new[] { path });
            Say("a fresh computer gets the parts in there", File.Exists(At("I b.SLDPRT")), "");
            if (!File.Exists(At("I b.SLDPRT"))) return;
            top = Open(path);
            Same("and nothing is missing", 0, Components(top, false).Count(c => c.IsSuppressed()));

            // Suppressed: SOLIDWORKS then doesn't load what is in there.
            Actions(user).Do("check-out", new[] { path });
            top = Doc(path);
            Components(top, true).First(c => c.IsVirtual && c.GetPathName().EndsWith("SLDASM", StringComparison.OrdinalIgnoreCase)).SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            Actions(user).Do("check-in", new[] { path });
            string unpacked = Components(top, true).First(c => c.IsVirtual && c.IsSuppressed()).GetPathName();
            Console.WriteLine("       suppressed: unpacked " + File.Exists(unpacked));
            Say("also while it is suppressed", Uses("I top.SLDASM").Contains("I b.SLDPRT 1"), Uses("I top.SLDASM"));

            user.Yes = false;
            user.LeaveOut = "I b.SLDPRT";
            Steps(user, "I top.SLDASM", "Check", "Approve");
            string refused = Try(user, "step:Release", "I top.SLDASM") + string.Join(" ", user.Asked);
            Say("no release while a part in there is not released", Now(path).State == "Approved" && refused.Contains("I b.SLDPRT"), States("I top.SLDASM", "I b.SLDPRT") + " " + refused);
        }

        static void RenameInsideVirtual()
        {
            WithVirtualAssembly("R");
            string path = At("R top.SLDASM");
            Person user = new Person { NewName = "R c.SLDPRT" };
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            string refused = Try(user, "rename", "R b.SLDPRT");
            IModelDoc2 top = Open(path);
            Same("the assembly is whole, whatever happened", 0, Components(top, false).Count(c => c.IsSuppressed()));
            Say("it was renamed, or refused with the reason", refused == "" || refused.Contains("R top.SLDASM") && refused.Contains("virtual"), refused);
            Same("and the vault and this computer agree", refused == "", File.Exists(At("R c.SLDPRT")));
            // What isn't in there can be renamed as ever.
            _sw.CloseAllDocuments(true);
            Part("R d.SLDPRT");
            Actions(user).Do("check-out", new[] { path });
            top = Open(path);
            Open(At("R d.SLDPRT"));
            Activate(path);
            Put(top, "R d.SLDPRT", 0.8);
            Actions(user).Do("check-in", new[] { path });
            user.NewName = "R e.SLDPRT";
            Same("a part beside it is renamed", "", Try(user, "rename", "R d.SLDPRT"));
            Sound("beside it", path, Now(path).State, false);
            Say("and used under its new name", Uses("R top.SLDASM").Contains("R e.SLDPRT"), Uses("R top.SLDASM"));
        }

        static void CaretInName()
        {
            Part("Shaft ^ 12.SLDPRT");
            Assembly("Caret.SLDASM", "Shaft ^ 12.SLDPRT");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("it is offered", "+Caret.SLDASM, +Shaft ^ 12.SLDPRT", user.Offered);
            Same("and recorded", "Shaft ^ 12.SLDPRT 1 x1", Uses("Caret.SLDASM"));
            if (Now(At("Shaft ^ 12.SLDPRT")).InVault) Sound("a caret", At("Shaft ^ 12.SLDPRT"), Now(At("Caret.SLDASM")).State, false);
        }

        static void MissingBelow()
        {
            string[] all = Levels("M");
            foreach (string name in all.Take(2)) SetSteel(name);
            string bolt = all[0], sub = all[2], mid = all[3], top = all[4];
            Person user = new Person();
            Actions(user).Do("check-in", new[] { At(top) });
            string weight = Card(At(top)).Text("Weight");
            _sw.CloseAllDocuments(true);
            Wipe(At(bolt));
            Open(At(top));
            Actions(user).Do("check-out", null);
            user.Told.Clear();
            string refused = Try(user, "check-in", top);
            string now = Card(At(top)).Text("Weight");
            Say("a bolt missing two levels down doesn't make the top lighter without a word", refused != "" ? refused.Contains(bolt) : now == weight || user.Told.Any(t => t.Contains(bolt)),
                weight + " became " + now + ", refused: " + refused + ", told: " + string.Join("; ", user.Told));
            Console.WriteLine("       weight " + weight + " and " + now + ", refused: " + refused.Replace("\n", " ") + ", told: " + string.Join("; ", user.Told).Replace("\n", " "));
            _sw.CloseAllDocuments(true);
            Actions(user).Do("get-latest", new[] { At(sub) });
            Say("get latest brings it back", File.Exists(At(bolt)), "");
            if (!Now(At(top)).HeldHere) Actions(user).Do("check-out", new[] { At(top) });
            Actions(user).Do("check-in", new[] { At(top) });
            Same("and the weight is right again", weight, Card(At(top)).Text("Weight"));
            Sound("with it back", At(top), Now(At(top)).State, false);
        }

        static void SetSteel(string part)
        {
            ((IPartDoc)Doc(At(part))).SetMaterialPropertyName2("", "SOLIDWORKS Materials", "Plain Carbon Steel");
            new CadFile(_sw, Doc(At(part))).Save();
        }

        static string Beyond(string name)
        {
            string folder = Path.Combine(Path.GetDirectoryName(_root), "beyond the vault");
            Directory.CreateDirectory(folder);
            return Path.Combine(folder, name);
        }

        static IModelDoc2 PartBeyond(string name)
        {
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            SaveAs(part, Beyond(name));
            return part;
        }

        static void Outside()
        {
            string far = Beyond("Far.SLDPRT");
            PartBeyond("Far.SLDPRT");
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            Say("a component from outside went in", ((IAssemblyDoc)assembly).AddComponent5(far, 0, "", false, "", 0, 0, 0) != null, "");
            SaveAs(assembly, At("Reaches out.SLDASM"));
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Sound("the assembly", At("Reaches out.SLDASM"), Now(At("Reaches out.SLDASM")).State, false);
            Same("records the part", "Far.SLDPRT 1 x1", Uses("Reaches out.SLDASM"));
            Same("which the vault puts at the top", "", _helper.Run("status", far).Part("file").Text("folder"));
            Say("the panel says that this copy isn't the vault's", Now(far).Warning.Contains("Not the vault's copy"), Now(far).Warning);
            Say("the assembly goes on using the one outside", CadFile.StoredPaths(_sw, At("Reaches out.SLDASM")).Contains(far), string.Join(", ", CadFile.StoredPaths(_sw, At("Reaches out.SLDASM"))));
            // Again, now that the vault has it.
            Actions(user).Do("check-out", null);
            Actions(user).Do("check-in", null);
            Sound("again", At("Reaches out.SLDASM"), Now(At("Reaches out.SLDASM")).State, false);
            Denied("the part is worked on in the vault folder", "not the vault's copy", delegate { Actions(user).Do("check-out", new[] { far }); });
            _sw.CloseAllDocuments(true);
            // Moving it is the way to make the assembly use the vault's copy.
            user.NewFolder = "Edge " + _case;
            string refused = "";
            Actions(user).Do("get-latest", new[] { Path.Combine(_root, "Far.SLDPRT") });
            try { Actions(user).Do("rename", new[] { Path.Combine(_root, "Far.SLDPRT") }); } catch (VaultException ex) { refused = ex.Message; }
            Same("moved in the vault", "", refused);
            Say("the assembly uses the vault's copy from then on", CadFile.StoredPaths(_sw, At("Reaches out.SLDASM")).Contains(At("Far.SLDPRT")), string.Join(", ", CadFile.StoredPaths(_sw, At("Reaches out.SLDASM"))));
            Sound("after the move", At("Reaches out.SLDASM"), Now(At("Reaches out.SLDASM")).State, false);
            Sound("and the part", At("Far.SLDPRT"), Now(At("Far.SLDPRT")).State, false);
        }

        static void SameNameOutside()
        {
            Part("Twin.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            string other = Beyond("Twin.SLDPRT");
            new CadFile(_sw, PartBeyond("Twin.SLDPRT")).WriteProperty("Description", "Another part");
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            Say("the other one went in", ((IAssemblyDoc)assembly).AddComponent5(other, 0, "", false, "", 0, 0, 0) != null, "");
            SaveAs(assembly, At("Mistaken.SLDASM"));
            Person user = new Person();
            string refused = Try(user, "check-in", "Mistaken.SLDASM");
            Say("refused", refused != "" && !Now(At("Mistaken.SLDASM")).InVault, refused);
            Say("and it says which file is meant, and where the vault's is", refused.Contains(other) && refused.Contains(At("Twin.SLDPRT")), refused);
            Say("the other one is left alone", !new FileInfo(other).IsReadOnly && Property(Doc(other), "Description") == "Another part" && Property(Doc(other), "PartNo") == "", "");
        }

        /// <summary>
        /// A part marked the way Toolbox marks its own. It is made here, because the Toolbox that is installed must not change.
        /// </summary>
        static void ToolboxPart()
        {
            IModelDoc2 copied = Part("TB copied M8.SLDPRT");
            copied.Extension.ToolboxPartType = (int)swToolBoxPartType_e.swToolboxCopiedPart;
            new CadFile(_sw, copied).Save();
            IModelDoc2 standard = PartBeyond("TB standard M8.SLDPRT");
            string library = Beyond("TB standard M8.SLDPRT");
            Say("sizes are configurations", standard.AddConfiguration3("M8 x 30", "", "", 0) != null && standard.AddConfiguration3("M8 x 40", "", "", 0) != null, "");
            standard.Extension.ToolboxPartType = (int)swToolBoxPartType_e.swToolboxStandardPart;
            new CadFile(_sw, standard).Save();
            IModelDoc2 assembly = Assembly("TB top.SLDASM", "TB copied M8.SLDPRT");
            for (int i = 1; i < 4; i++) Say("a size went in", ((IAssemblyDoc)assembly).AddComponent5(library, 0, "", true, i < 3 ? "M8 x 30" : "M8 x 40", 0.1 * i, 0, 0) != null, "");
            foreach (IComponent2 one in Components(assembly, true).Where(c => c.GetPathName() == library).Take(1).ToList()) one.ReferencedConfiguration = "M8 x 40";
            foreach (IComponent2 one in Components(assembly, true).Where(c => c.GetPathName() == library).Skip(1).ToList()) one.ReferencedConfiguration = "M8 x 30";
            new CadFile(_sw, assembly).Save();
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Say("both kinds are offered", user.Offered.Contains("+TB copied M8.SLDPRT") && user.Offered.Contains("+TB standard M8.SLDPRT"), user.Offered);
            Same("and recorded by size", "TB copied M8.SLDPRT 1 x1, TB standard M8.SLDPRT 1 x1 M8 x 40, TB standard M8.SLDPRT 1 x2 M8 x 30", Uses("TB top.SLDASM"));
            Same("they are still marked", "2 1", copied.Extension.ToolboxPartType + " " + standard.Extension.ToolboxPartType);
            // What happens to the library's own file. k hasn't said what should.
            Console.WriteLine("       the library's file is " + (new FileInfo(library).IsReadOnly ? "read-only" : "writable") + " and has PartNo \"" + Property(standard, "PartNo") + "\"");
            // The library's file is not the vault's copy, so the assembly can't take it along through the workflow.
            Steps(user, "TB top.SLDASM", "Check", "Approve");
            user.Yes = false;
            string refused = Try(user, "step:Release", "TB top.SLDASM") + string.Join(" ", user.Asked);
            Say("not released before the library's part", refused.Contains("TB standard M8.SLDPRT is In Work"), refused);
            user.Yes = true;
            _sw.CloseAllDocuments(true);
            string own = Path.Combine(_root, "TB standard M8.SLDPRT");
            Actions(user).Do("get-latest", new[] { own });
            foreach (string step in new[] { "Check", "Approve", "Release" }) Actions(user).Do("step:" + step, new[] { own });
            Steps(user, "TB top.SLDASM", "Release");
            Same("released after it", "Released Released", Now(At("TB top.SLDASM")).State + " " + Now(own).State);
            Say("and the library's file has nothing of the release in it", Property(Open(library), "ApprovedBy") == "", "");
        }

        static void RenameTwoUp()
        {
            string[] all = Levels("U");
            string bolt = all[0], sub = all[2], mid = all[3], top = all[4];
            Drawing("U top.SLDDRW", top);
            Person user = new Person { NewName = "U screw.SLDPRT", NewFolder = "Edge " + _case + "\\Fasteners" };
            Actions(user).Do("check-in", null);
            Activate(At(top));
            Actions(user).Do("rename", new[] { At(bolt) });
            string moved = At("Fasteners\\U screw.SLDPRT");
            Say("moved", File.Exists(moved) && !File.Exists(At(bolt)), "");
            Same("only those that use it directly get a new version", "2/2 2/2 1/1 1/1", string.Join(" ", new[] { sub, mid, top, "U top.SLDDRW" }.Select(n => Now(At(n)).Version)));
            Same("the bottom", "U plate.SLDPRT 1 x1, U screw.SLDPRT 1 x2", Uses(sub));
            Same("the middle goes on to the new bottom", "U screw.SLDPRT 1 x1, " + sub + " 2 x2", Uses(mid));
            Same("the top still records the middle it was built with", mid + " 1 x1, " + all[1] + " 1 x1", Uses(top));
            Same("in front", At(top), Actions(user).ActivePath());
            Same("nothing is missing at any level", 0, Components(Doc(At(top)), false).Count(c => c.IsSuppressed()));

            // A subassembly, with everything closed, and then everything from the vault again.
            _sw.CloseAllDocuments(true);
            user.NewName = "U group";
            user.NewFolder = null;
            Actions(user).Do("rename", new[] { At(sub) });
            Say("a subassembly too", File.Exists(At("U group.SLDASM")), "");
            foreach (string name in new[] { "U group.SLDASM", mid, top, "U top.SLDDRW", all[1] }) Wipe(At(name));
            Wipe(moved);
            Actions(user).Do("get-latest", new[] { At("U top.SLDDRW") });
            IModelDoc2 drawing = Open(At("U top.SLDDRW"));
            Say("a fresh copy of the drawing opens with all of it", Doc(At(top)) != null, "");
            IModelDoc2 opened = Open(At(top));
            Same("whole", 11, Components(opened, false).Count(c => c.GetModelDoc2() != null));
            Say("with the new names only", !Components(opened, false).Any(c => c.GetPathName().EndsWith(bolt) || c.GetPathName().EndsWith(sub)), "");
        }

        /// <summary>Four in a row from one, and a mirrored one: the same part again, or the opposite hand in a file of its own.</summary>
        static void PatternAndMirror()
        {
            Part("PM hand.SLDPRT");
            IModelDoc2 assembly = Assembly("PM.SLDASM", "PM hand.SLDPRT");
            IFeature plane = assembly.FirstFeature() as IFeature;
            while (plane != null && plane.GetTypeName2() != "RefPlane") plane = plane.GetNextFeature() as IFeature;
            Func<DispatchWrapper[]> seed = delegate { return new[] { new DispatchWrapper(Component(assembly, "PM hand.SLDPRT")) }; };
            ((IAssemblyDoc)assembly).MirrorComponents3(plane, seed(), new[] { 0 }, true, null, true, null, 1, "Same ", "", 1, false, false, false);
            Same("a mirrored one", 2, Components(assembly, true).Count());
            ((IAssemblyDoc)assembly).MirrorComponents3(plane, null, null, true, seed(), false, null, 1, "Left ", _folder, 0, false, false, false);
            Same("and an opposite hand", 3, Components(assembly, true).Count());
            assembly.ClearSelection2(true);
            SelectData how = (SelectData)((ISelectionMgr)assembly.SelectionManager).CreateSelectData();
            object about;
            IComponent2 first = Components(assembly, true).First(c => c.Name2 == "PM hand-1");
            IBody2 body = (IBody2)((object[])first.GetBodies3((int)swBodyType_e.swSolidBody, out about))[0];
            how.Mark = 2;
            ((IEntity)((object[])body.GetEdges())[0]).Select4(false, how);
            how.Mark = 1;
            first.Select4(true, how, false);
            Say("a pattern", assembly.FeatureManager.FeatureLinearPattern5(4, 0.1, 1, 0, false, false, "", "", false, false, false, false, false, false,
                true, true, false, false, 0, 0, false, false) != null, "");
            Same("of three more", 6, Components(assembly, true).Count());
            IComponent2 left = Components(assembly, true).First(c => !string.Equals(c.GetPathName(), At("PM hand.SLDPRT"), StringComparison.OrdinalIgnoreCase));
            string made = Path.GetFileName(left.GetPathName());
            // Not in the parts list, and not to be seen: used all the same.
            Components(assembly, true).First(c => c.GetPathName() == At("PM hand.SLDPRT") && c.Name2 != "PM hand-1").ExcludeFromBOM = true;
            left.Visible = (int)swComponentVisibilityState_e.swComponentHidden;
            foreach (string path in new[] { left.GetPathName(), At("PM.SLDASM") }) new CadFile(_sw, Doc(path)).Save();
            Person user = new Person();
            string refused = Try(user, "check-in", "PM.SLDASM");
            Same("they can be checked in", "", refused);
            if (refused != "") return;
            Say("all are counted", Uses("PM.SLDASM").Contains("PM hand.SLDPRT 1 x5") && Uses("PM.SLDASM").Contains(made + " 1 x1"), Uses("PM.SLDASM"));
            foreach (string name in new[] { "PM.SLDASM", "PM hand.SLDPRT", made }) Sound(name, At(name), Now(At(name)).State, false);
            Steps(user, "PM.SLDASM", "Check", "Approve", "Release");
            Same("and released", "Released Released Released", string.Join(" ", new[] { "PM.SLDASM", "PM hand.SLDPRT", made }.Select(n => Now(At(n)).State)));
            Same("with all of them in it", 6, Components(Doc(At("PM.SLDASM")), true).Count(c => c.GetModelDoc2() != null));
        }

        /// <summary>Gives one component a sketch that follows a face of another, as when a part is designed in its place.</summary>
        static void InContext(IModelDoc2 assembly, string edited, string shown)
        {
            int info = 0;
            Component(assembly, edited).Select4(false, null, false);
            if (edited.EndsWith("SLDPRT")) ((IAssemblyDoc)assembly).EditPart2(true, true, ref info); else ((IAssemblyDoc)assembly).EditAssembly();
            IComponent2 target = ((IAssemblyDoc)assembly).GetEditTargetComponent();
            Same("editing it in place", edited, target == null ? "" : Path.GetFileName(target.GetPathName()));
            object about;
            IBody2 body = (IBody2)((object[])Component(assembly, shown).GetBodies3((int)swBodyType_e.swSolidBody, out about))[0];
            IEntity face = (IEntity)((object[])body.GetFaces()).First(f => Math.Abs(((double[])((IFace2)f).Normal)[2]) > 0.9);
            face.Select4(false, null);
            assembly.SketchManager.InsertSketch(true);
            face.Select4(false, null);
            Say("a sketch that follows another component", assembly.SketchManager.SketchUseEdge3(false, false), "");
            assembly.SketchManager.InsertSketch(true);
            assembly.ClearSelection2(true);
            ((IAssemblyDoc)assembly).EditAssembly();
            assembly.ForceRebuild3(false);
            // SOLIDWORKS doesn't say so of a subassembly, although the sketch is in it.
            if (edited.EndsWith("SLDPRT")) Say("it points back at the assembly", Doc(At(edited)).Extension.ListExternalFileReferencesCount() > 0, "");
            else
            {
                IFeature sketch = Doc(At(edited)).FirstFeature() as IFeature;
                while (sketch != null && sketch.GetTypeName2() != "ProfileFeature") sketch = sketch.GetNextFeature() as IFeature;
                Say("the sketch is in it", sketch != null, "");
            }
            foreach (string name in new[] { edited, Path.GetFileName(assembly.GetPathName()) }) new CadFile(_sw, Doc(At(name))).Save();
        }

        static void MadeInContext()
        {
            Part("X base.SLDPRT");
            Part("X lid.SLDPRT");
            IModelDoc2 assembly = Assembly("X box.SLDASM", "X base.SLDPRT", "X lid.SLDPRT");
            InContext(assembly, "X lid.SLDPRT", "X base.SLDPRT");
            Person user = new Person();
            string refused = Try(user, "check-in", "X box.SLDASM");
            Same("a part made in its assembly can be checked in with it", "", refused);
            if (refused != "") return;
            foreach (string name in new[] { "X base.SLDPRT", "X lid.SLDPRT", "X box.SLDASM" }) Sound(name, At(name), Now(At(name)).State, false);
            Same("the assembly uses the parts", "X base.SLDPRT 1 x1, X lid.SLDPRT 1 x1", Uses("X box.SLDASM"));
            Same("and not the other way round", "", Uses("X lid.SLDPRT"));
            // By itself, open and closed.
            Actions(user).Do("check-out", new[] { At("X lid.SLDPRT") });
            Open(At("X lid.SLDPRT"));
            Actions(user).Do("check-in", null);
            Same("the part alone lists only itself", "+X lid.SLDPRT", user.Offered);
            _sw.CloseAllDocuments(true);
            Steps(user, "X lid.SLDPRT", "Check", "Approve", "Release");
            Sound("released before its assembly", At("X lid.SLDPRT"), "Released", false);
            // An export works on copies in a folder of its own, where the assembly isn't.
            _sw.CloseAllDocuments(true);
            Directory.CreateDirectory(At("job"));
            File.Copy(At("X lid.SLDPRT"), At("job\\X lid.SLDPRT"));
            try { Made(At("job\\X lid.SLDPRT"), "step"); }
            catch (Exception ex) { Say("it can be exported without its assembly", false, ex.Message); }
            Actions(user).Do("check-out", new[] { At("X box.SLDASM") });
            Open(At("X box.SLDASM"));
            Actions(user).Do("check-in", null);
            Steps(user, "X box.SLDASM", "Check", "Approve", "Release");
            Sound("and then the assembly", At("X box.SLDASM"), "Released", false);
            Say("which it still follows", Doc(At("X lid.SLDPRT")).Extension.ListExternalFileReferencesCount() > 0, "");
        }

        static void AssemblyInContext()
        {
            Part("Y one.SLDPRT");
            Part("Y two.SLDPRT");
            Assembly("Y sub.SLDASM", "Y one.SLDPRT");
            IModelDoc2 top = Assembly("Y top.SLDASM", "Y sub.SLDASM", "Y two.SLDPRT");
            InContext(top, "Y sub.SLDASM", "Y two.SLDPRT");
            Console.WriteLine("       SOLIDWORKS says the subassembly uses " + string.Join(", ", ToObjects(_sw.GetDocumentDependencies2(At("Y sub.SLDASM"), false, true, false)).Where((p, i) => i % 2 == 0)));
            Person user = new Person();
            string refused = Try(user, "check-in", "Y sub.SLDASM");
            Same("from the subassembly", "", refused);
            refused = Now(At("Y top.SLDASM")).InVault ? "" : Try(user, "check-in", "Y top.SLDASM");
            Same("from the top", "", refused);
            if (refused != "") return;
            foreach (string name in new[] { "Y one.SLDPRT", "Y two.SLDPRT", "Y sub.SLDASM", "Y top.SLDASM" }) Sound(name, At(name), Now(At(name)).State, false);
            Steps(user, "Y top.SLDASM", "Check", "Approve", "Release");
            Same("released together", "Released Released", Now(At("Y sub.SLDASM")).State + " " + Now(At("Y top.SLDASM")).State);
        }

        static void AssemblyDrawing()
        {
            string[] all = Levels("D");
            string sub = all[2], top = all[4];
            IModelDoc2 drawing = Drawing("D top.SLDDRW", top);
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("the drawing uses the top, and not what is in it", top + " 1 x1", Uses("D top.SLDDRW"));
            Same("it takes the assembly's number", Now(At(top)).PartNumber, Property(drawing, "PartNo"));
            foreach (string name in all.Concat(new[] { "D top.SLDDRW" })) Sound(name, At(name), Now(At(name)).State, false);
            user.Yes = false;
            user.LeaveOut = string.Join(" ", all);
            Steps(user, "D top.SLDDRW", "Check", "Approve");
            string refused = Try(user, "step:Release", "D top.SLDDRW") + string.Join(" ", user.Asked);
            Say("not released before its assembly", refused.Contains(top) && Now(At("D top.SLDDRW")).State == "Approved", refused);
            user.LeaveOut = "";
            user.Yes = true;
            Steps(user, top, "Check", "Approve", "Release");
            Steps(user, "D top.SLDDRW", "Release");
            Sound("released after it", At("D top.SLDDRW"), "Released", false);
            IModelDoc2 now = Doc(At("D top.SLDDRW")) ?? Open(At("D top.SLDDRW"));
            IView view = (IView)((IView)((IDrawingDoc)now).GetFirstView()).GetNextView();
            Say("the view still shows it", view != null && view.GetReferencedModelName() == At(top), "");
            // A second sheet with a level below: two models, so the title block takes neither.
            Steps(user, "D top.SLDDRW", "New Revision");
            Actions(user).Do("check-out", new[] { At("D top.SLDDRW") });
            now = Doc(At("D top.SLDDRW"));
            Activate(At("D top.SLDDRW"));
            Say("a view of the subassembly", View(now, At(sub), 0.3) != null, "");
            Actions(user).Do("check-in", null);
            Same("both are used", sub + " 2 x1, " + top + " 2 x1", Uses("D top.SLDDRW"));
        }

        /// <summary>A drawing of a part that has no file of its own. What it should record is k's to say; this is what it does.</summary>
        static void DrawingOfVirtual()
        {
            Part("DV plain.SLDPRT");
            IModelDoc2 assembly = Assembly("DV holder.SLDASM", "DV plain.SLDPRT");
            NewVirtual(assembly);
            string inside = Components(assembly, true).First(c => c.IsVirtual).GetPathName();
            Actions(new Person()).Do("check-in", null);
            IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            View(drawing, inside, 0.1);
            SaveAs(drawing, At("DV inside.SLDDRW"));
            Person user = new Person();
            string refused = Try(user, "check-in", "DV inside.SLDDRW");
            Same("it can be checked in", "", refused);
            Console.WriteLine("       the vault records that it uses: \"" + Uses("DV inside.SLDDRW") + "\", told: " + string.Join("; ", user.Told));
            Sound("the drawing", At("DV inside.SLDDRW"), Now(At("DV inside.SLDDRW")).State, false);
        }

        static void ReplacedComponent()
        {
            foreach (string name in new[] { "Q old.SLDPRT", "Q new.SLDPRT", "Q other.SLDPRT" }) Part(name);
            Assembly("Q sub.SLDASM", "Q old.SLDPRT", "Q other.SLDPRT");
            Assembly("Q flat.SLDASM", "Q old.SLDPRT");
            Assembly("Q top.SLDASM", "Q sub.SLDASM", "Q flat.SLDASM");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Actions(user).Do("check-out", new[] { At("Q sub.SLDASM") });
            Activate(At("Q sub.SLDASM"));
            IModelDoc2 sub = Doc(At("Q sub.SLDASM"));
            Component(sub, "Q old.SLDPRT").Select4(false, null, false);
            Say("replaced", ((IAssemblyDoc)sub).ReplaceComponents2(At("Q new.SLDPRT"), "", true, 0, true), "");
            Actions(user).Do("check-in", null);
            Say("the new one is offered, being new", user.Offered.Contains("+Q new.SLDPRT"), user.Offered);
            Same("the subassembly uses the new one", "Q new.SLDPRT 1 x1, Q other.SLDPRT 1 x1", Uses("Q sub.SLDASM"));
            Same("the old one is used elsewhere only, and by the version before", "Q flat.SLDASM 1, Q sub.SLDASM 1", UsedBy(_helper, "Q old.SLDPRT"));
            // A subassembly dissolved: its parts move up a level.
            Actions(user).Do("check-out", new[] { At("Q top.SLDASM") });
            Activate(At("Q top.SLDASM"));
            IModelDoc2 top = Doc(At("Q top.SLDASM"));
            Component(top, "Q flat.SLDASM").Select4(false, null, false);
            Say("dissolved", ((IAssemblyDoc)top).DissolveSubAssembly(), "");
            Actions(user).Do("check-in", new[] { At("Q top.SLDASM") });
            Same("the top uses the part itself", "Q old.SLDPRT 1 x1, Q sub.SLDASM 2 x1", Uses("Q top.SLDASM"));
        }
    }
}
