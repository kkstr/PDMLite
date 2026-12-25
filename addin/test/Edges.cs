// The unusual cases: what users do that the everyday round doesn't. Each case stands alone, with files of its own, so that
// one that fails says nothing about the others. The windows are the real ones, shown off the screen and answered by a program.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Test
{
    /// <summary>A user in front of the real windows. A stand-in that only gives answers would miss a window that can't open.</summary>
    class Person : IUser
    {
        readonly Dialogs _windows = new Dialogs(delegate { return Dark; }, delegate { return IntPtr.Zero; });
        public static bool Dark;
        public readonly List<string> Told = new List<string>(), Asked = new List<string>();
        public readonly List<string> Opened = new List<string>();
        public string Comment = "From a person", Step, NewName, NewFolder = null, LeaveOut = "", Pick;
        public bool Keep, Yes = true, Cancel, Replace;
        /// <summary>Whether the window offered to replace the latest version.</summary>
        public bool CanReplace;
        /// <summary>What was in the list of files, ticked or not.</summary>
        public string Offered = "";
        /// <summary>What the list said about each file, and what was above it.</summary>
        public string Notes = "", Hint = "";
        Action<PdmForm> _do;

        public Person()
        {
            _windows.ShowForm = delegate(PdmForm form)
            {
                Action<PdmForm> act = _do ?? delegate(PdmForm f) { Press(f.AcceptButton ?? f.CancelButton); };
                Opened.Add(form.Text);
                form.Shown += delegate { form.BeginInvoke((Action)delegate { Application.DoEvents(); act(form); }); };
                // Nobody is there to close it by hand.
                Later(form, 20000, delegate
                {
                    Driver.Report("the window closed: " + form.Text);
                    form.DialogResult = DialogResult.Cancel;
                });
                DialogResult result = form.ShowDialog();
                Application.DoEvents();
                return result;
            };
        }

        static void Press(IButtonControl button) { button.PerformClick(); }

        /// <summary>Does something if the window is still open by then.</summary>
        static void Later(Form form, int milliseconds, Action act)
        {
            System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer { Interval = milliseconds };
            timer.Tick += delegate { timer.Dispose(); if (!form.IsDisposed && form.Visible) act(); };
            form.FormClosed += delegate { timer.Dispose(); };
            timer.Start();
        }

        static IEnumerable<T> All<T>(Control within) where T : Control
        {
            foreach (Control child in within.Controls)
            {
                if (child is T) yield return (T)child;
                foreach (T deeper in All<T>(child)) yield return deeper;
            }
        }

        T With<T>(Action<PdmForm> act, Func<T> show)
        {
            Action<PdmForm> before = _do;
            _do = act;
            try { return show(); }
            finally { _do = before; }
        }

        public void Tell(string message) { Told.Add(message); With(null, delegate { _windows.Tell(message); return 0; }); }

        public bool Confirm(string question)
        {
            Asked.Add(question);
            return With(delegate(PdmForm f) { if (Yes) Press(All<ThemedButton>(f).First(b => b != f.CancelButton)); else Press(f.CancelButton); },
                delegate { return _windows.Confirm(question); });
        }

        public bool Discard(string question, string action)
        {
            Asked.Add(question);
            return With(delegate(PdmForm f) { if (Yes) Press(All<ThemedButton>(f).First(b => b != f.CancelButton)); else Press(f.CancelButton); },
                delegate { return _windows.Discard(question, action); });
        }

        public bool Ask(FileQuestion question)
        {
            Offered = string.Join(", ", question.Files.ConvertAll(f => (f.Ticked ? "+" : "-") + f.Status.Name));
            Hint = question.Hint;
            return With(delegate(PdmForm form)
            {
                Notes = string.Join("; ", All<ListView>(form).SelectMany(l => l.Items.Cast<ListViewItem>()).Select(i => i.Text + ": " + i.SubItems[3].Text));
                if (Cancel) { Press(form.CancelButton); return; }
                foreach (ListView list in All<ListView>(form))
                    foreach (ListViewItem item in list.Items) if (LeaveOut != "" && LeaveOut.Contains(item.Text)) item.Checked = false;
                foreach (TextBox box in All<TextBox>(form))
                    if (box.Multiline) box.Text = Comment;
                    else if (box.Text == "") box.Text = "tt";
                foreach (ThemedCheckBox box in All<ThemedCheckBox>(form)) if (box.Name != "replace") box.Checked = Keep; else { CanReplace = box.Enabled; if (box.Enabled) box.Checked = Replace; }
                Application.DoEvents();
                ThemedButton go = All<ThemedButton>(form).First(b => b.DialogResult == DialogResult.OK);
                Press(go);
                // Refused by the window itself, which then stays open. It only decides after this click is dealt with.
                Later(form, 200, delegate
                {
                    foreach (Label label in All<Label>(form)) if (label.ForeColor == form.Theme.Warning && label.Text != "") Told.Add(label.Text);
                    Press(form.CancelButton);
                });
            }, delegate { return _windows.Ask(question); });
        }

        public bool AskName(RelocationQuestion question)
        {
            return With(delegate(PdmForm form)
            {
                if (NewName != null) All<TextBox>(form).First().Text = NewName.EndsWith(".SLDPRT") ? NewName.Substring(0, NewName.Length - 7) : NewName;
                if (NewFolder != null) All<ComboBox>(form).First().Text = NewFolder;
                Application.DoEvents();
                if (((ThemedButton)form.AcceptButton).Enabled) Press(form.AcceptButton);
                else Press(form.CancelButton);
            }, delegate { return _windows.AskName(question); });
        }

        public string PickStep(string about, IList<string> names)
        {
            return With(delegate(PdmForm form) { Press(All<ThemedButton>(form).FirstOrDefault(b => b.Text == Step) ?? (IButtonControl)form.CancelButton); },
                delegate { return _windows.PickStep(about, names); });
        }

        public string PickFile(Helper helper)
        {
            return With(delegate(PdmForm form)
            {
                All<TextBox>(form).First().Text = Pick;
                Press(All<ThemedButton>(form).First(b => b.Text == "&Search all"));
                Application.DoEvents();
                ListView list = All<ListView>(form).First();
                foreach (ListViewItem item in list.Items) item.Selected = item.Text == Pick;
                if (list.SelectedItems.Count == 0) Press(form.CancelButton);
                else Press(All<ThemedButton>(form).First(b => b.Text == "Open"));
            }, delegate { return _windows.PickFile(helper); });
        }
    }

    static partial class Driver
    {
        delegate IntPtr Hook(int code, IntPtr w, IntPtr l);
        [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int kind, Hook hook, IntPtr module, int thread);
        [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr w, IntPtr l);
        [DllImport("kernel32.dll")] static extern int GetCurrentThreadId();

        delegate bool Each(IntPtr window, IntPtr l);
        [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr l);
        [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr l);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, System.Text.StringBuilder text, int length);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, System.Text.StringBuilder text, int length);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);

        public static void Report(string what) { Say(what, false, "it was still open after 20 seconds"); }

        /// <summary>
        /// Whatever SOLIDWORKS asks in a window of its own would wait for ever, because nobody is there. It is reported, with
        /// what it says, and closed.
        /// </summary>
        static void Watch(int process)
        {
            Dictionary<IntPtr, int> seen = new Dictionary<IntPtr, int>();
            while (true)
            {
                Thread.Sleep(1000);
                List<IntPtr> open = new List<IntPtr>();
                EnumWindows(delegate(IntPtr window, IntPtr l)
                {
                    int owner;
                    GetWindowThreadProcessId(window, out owner);
                    System.Text.StringBuilder kind = new System.Text.StringBuilder(100);
                    if (owner == process && IsWindowVisible(window) && GetClassName(window, kind, 100) > 0 && kind.ToString() == "#32770") open.Add(window);
                    return true;
                }, IntPtr.Zero);
                foreach (IntPtr gone in seen.Keys.Except(open).ToList()) seen.Remove(gone);
                foreach (IntPtr window in open)
                {
                    int times;
                    seen.TryGetValue(window, out times);
                    seen[window] = times + 1;
                    // Progress windows go by themselves.
                    if (times + 1 != 8 && times + 1 != 20) continue;
                    List<string> says = new List<string>();
                    Each read = delegate(IntPtr child, IntPtr l)
                    {
                        System.Text.StringBuilder text = new System.Text.StringBuilder(500);
                        if (GetWindowText(child, text, 500) > 0) says.Add(text.ToString());
                        return true;
                    };
                    read(window, IntPtr.Zero);
                    EnumChildWindows(window, read, IntPtr.Zero);
                    Say("SOLIDWORKS asked nothing", false, string.Join(" | ", says));
                    PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero);
                }
            }
        }

        static Helper _helper;
        static string _program, _root, _case, _folder;

        static void Edges(Helper helper, string program, string folder, string only)
        {
            _helper = helper;
            _program = program;
            _root = folder;
            Ui.Store = null;
            Ui.Area = new Rectangle(-30000, -30000, 1920, 1040);
            Ui.Failed = delegate(Exception e) { Check("A window did not fail", false, e.ToString()); };
            Hook never = delegate(int code, IntPtr w, IntPtr l) { return code == 5 ? (IntPtr)1 : CallNextHookEx(IntPtr.Zero, code, w, l); };
            SetWindowsHookEx(5, never, IntPtr.Zero, GetCurrentThreadId());

            int solidWorks = _sw.GetProcessID();
            new Thread(delegate() { Watch(solidWorks); }) { IsBackground = true }.Start();

            Dictionary<string, Action> cases = new Dictionary<string, Action>
            {
                { "drawing first", DrawingFirst }, { "drawing before its part", DrawingBeforePart }, { "drawing of two parts", DrawingOfTwo },
                { "drawing without views", DrawingWithoutViews }, { "drawing of a configuration", DrawingOfConfiguration },
                { "drawing with its part closed", DrawingAlone },
                { "title block as you work", TitleBlockAsYouWork }, { "title block of a locked drawing", TitleBlockLocked },
                { "title block of two models", TitleBlockOfTwo }, { "title block by itself", TitleBlockByItself },
                { "walk a part", delegate { Walk("part"); } }, { "walk an assembly", delegate { Walk("assembly"); } }, { "walk a drawing", delegate { Walk("drawing"); } },
                { "windows", Windows }, { "names", NamesOfFiles }, { "folders", Folders }, { "property types", PropertyTypes },
                { "property values", PropertyValues }, { "configurations", ManyConfigurations }, { "parts generator", FromGenerator },
                { "odd assemblies", OddAssemblies }, { "missing part", MissingPart }, { "two computers", TwoComputers },
                { "again and again", AgainAndAgain }, { "undo", Undo }, { "deleted copy", DeletedCopy }, { "nothing changed", NothingChanged },
                { "read-only by hand", ReadOnlyByHand }, { "several closed files", SeveralClosed }, { "server trouble", ServerTrouble },
                { "own variables", OwnVariables }, { "required variable", RequiredVariable }, { "rename for real", RenameForReal },
                { "saved as another", SavedAs }, { "rename beside unsaved work", RenameBesideUnsaved },
                { "get latest", GetLatest }, { "replace the latest", ReplaceLatest },
            };
            foreach (KeyValuePair<string, Action> one in NestedCases().Concat(OutsideCases())) cases.Add(one.Key, one.Value);
            // "outside 2/4" is the second quarter of the cases with outside parts, for a SOLIDWORKS of its own. The same for "nested".
            Match share = Regex.Match(only, @"^(nested|outside) (\d+)/(\d+)$");
            List<string> shared = cases.Keys.Where(name => share.Success && name.StartsWith(share.Groups[1].Value + " ")).ToList();
            foreach (KeyValuePair<string, Action> one in cases)
            {
                if (share.Success ? !shared.Contains(one.Key) || shared.IndexOf(one.Key) * int.Parse(share.Groups[3].Value) / shared.Count != int.Parse(share.Groups[2].Value) - 1
                    : only == "unusual" ? one.Key.StartsWith("nested ") || one.Key.StartsWith("outside ") : !only.Split(',').Any(one.Key.Contains)) continue;
                _case = one.Key;
                // Said first, so that what stops SOLIDWORKS is named.
                Console.WriteLine("== " + one.Key);
                _folder = Path.Combine(_root, "Edge " + one.Key);
                Directory.CreateDirectory(_folder);
                Stopwatch time = Stopwatch.StartNew();
                _sw.CloseAllDocuments(true);
                Person.Dark = !Person.Dark;
                try { one.Value(); }
                catch (Exception ex) { Say("finished", false, ex.ToString()); }
                Console.WriteLine("       " + one.Key + ", " + time.ElapsedMilliseconds / 1000 + " s");
                Console.Out.Flush();
            }
            _sw.CloseAllDocuments(true);
            GC.KeepAlive(never);
        }

        static void Say(string what, bool passed, string detail) { Check("[" + _case + "] " + what, passed, detail); }
        static void Same(string what, object expected, object actual) { Equal("[" + _case + "] " + what, expected, actual); }
        static void Denied(string what, string reason, Action action) { Refused("[" + _case + "] " + what, reason, action); }
        static string At(string name) { return Path.Combine(_folder, name); }
        static FileStatus Now(string path) { return _helper.Overview(new[] { path })[0]; }
        static Answer Card(string path) { return _helper.Run("status", path).Part("card").Part("fields"); }
        static VaultActions Actions(IUser user) { return new VaultActions(_sw, _helper, user); }
        static IModelDoc2 Open(string path) { Actions(new Robot()).Open(path); return Doc(path); }
        static IModelDoc2 Doc(string path) { return (IModelDoc2)_sw.GetOpenDocumentByName(path); }

        static IModelDoc2 Part(string name)
        {
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            SaveAs(part, At(name));
            return part;
        }

        static IModelDoc2 Assembly(string name, params string[] parts)
        {
            IModelDoc2 assembly = New(swUserPreferenceStringValue_e.swDefaultTemplateAssembly, 0);
            double x = 0;
            foreach (string part in parts)
            {
                Say("a component went in", ((IAssemblyDoc)assembly).AddComponent5(At(part), 0, "", false, "", x, 0, 0) != null, part);
                x += 0.1;
            }
            SaveAs(assembly, At(name));
            return assembly;
        }

        static IModelDoc2 Drawing(string name, params string[] models)
        {
            IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            double x = 0.1;
            foreach (string model in models)
            {
                Say("a view went in", View(drawing, At(model), x) != null, model);
                x += 0.1;
            }
            SaveAs(drawing, At(name));
            return drawing;
        }

        static IView View(IModelDoc2 drawing, string model, double x)
        {
            return ((IDrawingDoc)drawing).CreateDrawViewFromModelView3(model, "*Front", x, 0.15, 0) as IView ??
                ((IDrawingDoc)drawing).CreateDrawViewFromModelView3(model, "*Current", x, 0.15, 0) as IView;
        }

        static void Add(IModelDoc2 doc, string configuration, string name, swCustomInfoType_e type, string value)
        {
            int code = doc.Extension.get_CustomPropertyManager(configuration).Add3(name, (int)type, value, (int)swCustomPropertyAddOption_e.swCustomPropertyDeleteAndAdd);
            Say("made the property " + name, code == 0, "code " + code);
        }

        static string PropertyOf(IModelDoc2 doc, string configuration, string name)
        {
            string value, resolved;
            bool wasResolved, linked;
            doc.Extension.get_CustomPropertyManager(configuration).Get6(name, false, out value, out resolved, out wasResolved, out linked);
            return resolved;
        }

        /// <summary>What must hold after any action: nothing half done, and SOLIDWORKS, Windows and the vault agree.</summary>
        static void Sound(string when, string path, string state, bool held)
        {
            FileStatus now = Now(path);
            Same(when + ": state", state, now.State);
            Same(when + ": this copy is the latest", now.Latest + "/" + now.Latest, now.Version);
            Same(when + ": checked out", held, now.HeldHere);
            Same(when + ": read-only in Windows", !held, new FileInfo(path).IsReadOnly);
            IModelDoc2 doc = Doc(path);
            if (doc != null) Same(when + ": read-only in SOLIDWORKS", !held, doc.IsOpenedReadOnly());
            Same(when + ": nothing to warn of", "", now.Warning);
        }

        /// <summary>What k did: a part in the vault, its new drawing in front, and Check in pressed.</summary>
        static void DrawingFirst()
        {
            Part("Nut.SLDPRT");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            IModelDoc2 drawing = Drawing("Nut.SLDDRW", "Nut.SLDPRT");
            user.Told.Clear();
            Actions(user).Do("check-in", null);
            Sound("checked in", At("Nut.SLDDRW"), Now(At("Nut.SLDPRT")).State, false);
            Same("it shows the part's number", Now(At("Nut.SLDPRT")).PartNumber, Property(drawing, "PartNo"));
            Same("it uses the part", 1, _helper.Run("status", At("Nut.SLDDRW")).Part("file").Number("latest_version"));
            Same("a window opened for it", "Check in Nut.SLDDRW", user.Opened.FirstOrDefault(t => t.Contains("SLDDRW")));
            Say("nothing to complain about but units", user.Told.TrueForAll(t => t.Contains("another unit of mass")), string.Join("; ", user.Told));
        }

        static void DrawingBeforePart()
        {
            Part("Late.SLDPRT");
            IModelDoc2 drawing = Drawing("Late.SLDDRW", "Late.SLDPRT");
            Person user = new Person { LeaveOut = "Late.SLDPRT" };
            Denied("without its part it is refused", "Late.SLDPRT is not in the vault", delegate { Actions(user).Do("check-in", null); });
            Same("the part was offered", "+Late.SLDDRW, +Late.SLDPRT", user.Offered);
            Say("and nothing is stored", !Now(At("Late.SLDDRW")).InVault, "");
            Say("the drawing can still be worked on", !drawing.IsOpenedReadOnly() && !new FileInfo(At("Late.SLDDRW")).IsReadOnly, "");
            user.LeaveOut = "";
            Actions(user).Do("check-in", null);
            Sound("together, the drawing", At("Late.SLDDRW"), Now(At("Late.SLDPRT")).State, false);
            Sound("together, the part", At("Late.SLDPRT"), Now(At("Late.SLDPRT")).State, false);
            Same("the number got into the drawing in one go", Now(At("Late.SLDPRT")).PartNumber, Property(drawing, "PartNo"));
        }

        static void DrawingOfTwo()
        {
            Part("One.SLDPRT");
            Part("Two.SLDPRT");
            IModelDoc2 drawing = Drawing("Both.SLDDRW", "One.SLDPRT", "Two.SLDPRT");
            Say("a second sheet", ((IDrawingDoc)drawing).NewSheet3("Sheet two", (int)swDwgPaperSizes_e.swDwgPapersUserDefined, (int)swDwgTemplates_e.swDwgTemplateNone, 1, 1, false, "", 0.42, 0.297, ""), "");
            View(drawing, At("One.SLDPRT"), 0.1);
            Actions(new Person()).Do("check-in", null);
            Sound("two models", At("Both.SLDDRW"), Now(At("One.SLDPRT")).State, false);
            Same("they don't agree on a number, so it takes neither", "", Property(drawing, "PartNo"));
        }

        static void DrawingWithoutViews()
        {
            IModelDoc2 drawing = Drawing("Empty.SLDDRW");
            Actions(new Person()).Do("check-in", null);
            Sound("no views", At("Empty.SLDDRW"), Now(At("Empty.SLDDRW")).State, false);
            Same("marked", "NOT RELEASED", Property(drawing, "Watermark"));
        }

        static void DrawingOfConfiguration()
        {
            IModelDoc2 part = Part("Sized.SLDPRT");
            Say("a second configuration", part.AddConfiguration3("Long", "", "", 0) != null, "");
            string first = ((object[])ToObjects(part.GetConfigurationNames()))[0].ToString();
            Add(part, "Long", "PartName", swCustomInfoType_e.swCustomInfoText, "The long one");
            Add(part, first, "PartName", swCustomInfoType_e.swCustomInfoText, "The short one");
            part.ShowConfiguration2(first);
            new CadFile(_sw, part).Save();
            IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
            IView view = View(drawing, At("Sized.SLDPRT"), 0.1);
            view.ReferencedConfiguration = "Long";
            drawing.ForceRebuild3(false);
            SaveAs(drawing, At("Sized.SLDDRW"));
            Actions(new Person()).Do("check-in", null);
            Same("the name is that of the configuration shown", "The long one", Property(drawing, "PartName"));
            Same("the part stays in its own configuration", first, new CadFile(_sw, part).ActiveConfiguration);
        }

        static object[] ToObjects(object list) { return ((Array)list).Cast<object>().ToArray(); }

        /// <summary>Checked in from a drawing that was opened by itself, so SOLIDWORKS loads the part only for the view.</summary>
        static void DrawingAlone()
        {
            Part("Alone.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            Drawing("Alone.SLDDRW", "Alone.SLDPRT");
            _sw.CloseAllDocuments(true);
            Person user = new Person();
            Actions(user).Do("check-in", new[] { At("Alone.SLDDRW") });
            Sound("closed", At("Alone.SLDDRW"), Now(At("Alone.SLDPRT")).State, false);
            IModelDoc2 drawing = Open(At("Alone.SLDDRW"));
            Same("number", Now(At("Alone.SLDPRT")).PartNumber, Property(drawing, "PartNo"));
            Say("not changed by only opening it", !Actions(user).Unsaved(new[] { At("Alone.SLDDRW") }).Any(), "");
        }

        static void Fill(IModelDoc2 drawing) { new CadFile(_sw, drawing).FillTitleBlock(); }

        static void Write(IModelDoc2 doc, string name, string value) { new CadFile(_sw, doc).WriteProperty(name, value); }

        /// <summary>What the add-in does when a drawing is saved or comes to the front. The events themselves aren't run here.</summary>
        static void TitleBlockAsYouWork()
        {
            IModelDoc2 part = Part("Live.SLDPRT");
            Write(part, "PartName", "First title");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Actions(user).Do("check-out", new[] { At("Live.SLDPRT") });
            IModelDoc2 drawing = Drawing("Live.SLDDRW", "Live.SLDPRT");
            Fill(drawing);
            Same("a new drawing gets the number before check-in", Now(At("Live.SLDPRT")).PartNumber, Property(drawing, "PartNo"));
            Same("and the title", "First title", Property(drawing, "PartName"));
            new CadFile(_sw, drawing).Save();
            Same("saved", false, drawing.GetSaveFlag());
            Fill(drawing);
            Same("nothing is written when nothing changes", false, drawing.GetSaveFlag());
            Write(part, "PartName", "Second title");
            Fill(drawing);
            Same("it follows the model's title", "Second title", Property(drawing, "PartName"));
            Write(drawing, "PartName", "Typed title");
            Write(part, "PartName", "Third title");
            Fill(drawing);
            Same("a typed title stays", "Typed title", Property(drawing, "PartName"));
        }

        static void TitleBlockLocked()
        {
            IModelDoc2 part = Part("Held.SLDPRT");
            Write(part, "PartName", "Checked in");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            IModelDoc2 drawing = Drawing("Held.SLDDRW", "Held.SLDPRT");
            Actions(user).Do("check-in", null);
            Actions(user).Do("check-out", new[] { At("Held.SLDPRT") });
            Write(part, "PartName", "Changed since");
            Say("the drawing may not be written", !new CadFile(_sw, drawing).MayWrite, "");
            bool changed = drawing.GetSaveFlag();
            Fill(drawing);
            Same("a drawing that isn't checked out keeps its title", "Checked in", Property(drawing, "PartName"));
            Same("and isn't marked as changed by it", changed, drawing.GetSaveFlag());
            Actions(user).Do("check-out", new[] { At("Held.SLDDRW") });
            Fill(drawing);
            Same("checked out, it follows", "Changed since", Property(drawing, "PartName"));
        }

        static void TitleBlockOfTwo()
        {
            IModelDoc2 left = Part("Left.SLDPRT"), right = Part("Right.SLDPRT");
            Write(left, "PartName", "Left");
            Write(right, "PartName", "Right");
            Write(left, "CadNum", "C-1");
            Write(right, "CadNum", "C-1");
            IModelDoc2 drawing = Drawing("Pair.SLDDRW", "Left.SLDPRT", "Right.SLDPRT");
            Fill(drawing);
            Same("two models that disagree give no title", "", Property(drawing, "PartName"));
            Same("what they agree on is taken", "C-1", Property(drawing, "CadNum"));
        }

        static void Pump() { for (int i = 0; i < 20; i++) { Application.DoEvents(); System.Threading.Thread.Sleep(25); } }

        /// <summary>The same, by what SOLIDWORKS says happens, as the add-in hears it.</summary>
        static void TitleBlockByItself()
        {
            IModelDoc2 part = Part("Heard.SLDPRT");
            Write(part, "PartName", "First title");
            int errors = 0, warnings = 0;
            using (TitleBlocks blocks = new TitleBlocks((SldWorks)_sw) { AlsoHidden = true })
            {
                IModelDoc2 drawing = New(swUserPreferenceStringValue_e.swDefaultTemplateDrawing, 0);
                Pump();
                Say("a new drawing is listened to", blocks.Listening == 1, blocks.Listening + "");
                Say("a view went in", View(drawing, At("Heard.SLDPRT"), 0.1) != null, "");
                Pump();
                Same("its first view gives the title", "First title", Property(drawing, "PartName"));
                Write(part, "PartName", "Second title");
                SaveAs(drawing, At("Heard.SLDDRW"));
                Same("the first save takes a changed title", "Second title", Property(drawing, "PartName"));
                blocks.Busy = true;
                _sw.CloseDoc("Heard.SLDDRW");
                drawing = (IModelDoc2)_sw.OpenDoc6(At("Heard.SLDDRW"), (int)swDocumentTypes_e.swDocDRAWING, (int)swOpenDocOptions_e.swOpenDocOptions_Silent, "", ref errors, ref warnings);
                Same("in the saved file", "Second title", Property(drawing, "PartName"));
                blocks.Busy = false;
                _sw.ActivateDoc3("Heard.SLDDRW", false, 0, ref errors);
                Pump();
                Same("the opened one is listened to again", 1, blocks.Listening);
                part = Doc(At("Heard.SLDPRT")); // it was closed with its drawing
                Write(part, "PartName", "Third title");
                drawing.SetSaveFlag();
                Say("saved", drawing.Save3((int)swSaveAsOptions_e.swSaveAsOptions_Silent, ref errors, ref warnings), errors + "");
                Same("so does the next", "Third title", Property(drawing, "PartName"));
                Same("in the file too", false, drawing.GetSaveFlag());
                _sw.ActivateDoc3("Heard.SLDPRT", false, 0, ref errors);
                Pump();
                Write(part, "PartName", "Fourth title");
                _sw.ActivateDoc3("Heard.SLDDRW", false, 0, ref errors);
                Pump();
                Same("coming to the front does it", "Fourth title", Property(drawing, "PartName"));
                blocks.Busy = true;
                Write(part, "PartName", "Fifth title");
                drawing.Save3((int)swSaveAsOptions_e.swSaveAsOptions_Silent, ref errors, ref warnings);
                Same("not while a command is at work", "Fourth title", Property(drawing, "PartName"));
                blocks.Busy = false;
                _sw.CloseDoc("Heard.SLDDRW");
                Pump();
                Say("a closed one is let go", blocks.Listening == 0, blocks.Listening + "");
            }
        }

        /// <summary>Every change of state there is, with a check of everything after each.</summary>
        static void Walk(string kind)
        {
            // The vault holds each name once, so every walk has its own.
            string part = "Walker for " + kind + ".SLDPRT", path = At(part);
            Part(part);
            if (kind == "assembly") { path = At("Walker top.SLDASM"); Assembly("Walker top.SLDASM", part, part); }
            if (kind == "drawing") { path = At("Walker.SLDDRW"); Drawing("Walker.SLDDRW", part); }
            Person user = new Person();
            Actions(user).Do("check-in", null);
            string start = Now(path).State;
            Sound("added", path, start, false);
            Func<string, IModelDoc2> go = delegate(string step)
            {
                user.Step = step;
                user.Told.Clear();
                user.Opened.Clear();
                Actions(user).Do("change-state", new[] { path });
                Say(step + ": nothing to complain about", user.Told.Count == 0, string.Join("; ", user.Told));
                return Doc(path);
            };
            Action<string> edit = delegate(string text)
            {
                Actions(user).Do("check-out", new[] { path });
                Sound("out for " + text, path, Now(path).State, true);
                new CadFile(_sw, Doc(path)).WriteProperty("Description", text);
                Actions(user).Do("check-in", new[] { path });
                Same("the card has it", text, Card(path).Text("Description"));
            };

            if (start == "Reference File") go("Start Work");
            edit("Before");
            go("Check"); Sound("Check", path, "Checked", false);
            Denied("a checked file stays in", "Send it back", delegate { Actions(user).Do("check-out", new[] { path }); });
            user.Comment = "";
            go2(user, path, "Send back");
            Same("sent back needs a reason", "Checked", Now(path).State);
            user.Comment = "Wrong size\r\nTry Ø12 & \"new\"";
            go("Send back"); Sound("Send back", path, "In Work", false);
            Same("the check is off the card", "", Card(path).Text("Checked By"));
            go("Check"); go("Approve"); Sound("Approve", path, "Approved", false);
            go("Send back"); Sound("Send back from Approved", path, "In Work", false);
            edit("Better");
            go("Check"); go("Approve");
            IModelDoc2 doc = go("Release"); Sound("Release", path, "Released", false);
            Same("revision 0", "0", Now(path).Revision);
            Same("written in the file", "TT 0", Property(doc, "ApprovedBy") + " " + Property(doc, "Revision"));
            string approved = Property(doc, "ApprovedDate");
            Same("the date is today's", DateTime.Today.ToString("d"), approved);
            Denied("a released file stays in", "Released", delegate { Actions(user).Do("check-out", new[] { path }); });

            go("Minor Edit"); Sound("Minor Edit", path, "Minor Edit", false);
            edit("Typo");
            doc = Doc(path);
            Same("a minor edit keeps the revision and the approval, not the check", "0 TT ", Property(doc, "Revision") + " " + Property(doc, "ApprovedBy") + " " + Property(doc, "CheckedBy"));
            doc = go("Finish Minor Edit"); Sound("Finish Minor Edit", path, "Released", false);
            Same("the same revision, checked again", "0 0 TT TT", Now(path).Revision + " " + Property(doc, "Revision") + " " + Property(doc, "CheckedBy") + " " + Property(doc, "ApprovedBy"));

            go("New Revision"); Sound("New Revision", path, "In Work", false);
            edit("Second");
            go("Check"); go("Approve");
            doc = go("Release"); Sound("Release again", path, "Released", false);
            Same("revision 1", "1 1", Now(path).Revision + " " + Property(doc, "Revision"));
            if (kind == "drawing") Same("no mark on a released drawing", "", Property(doc, "Watermark"));
            go("Retire"); Sound("Retire", path, "Obsolete", false);
            Denied("an obsolete file stays in", "Obsolete", delegate { Actions(user).Do("check-out", new[] { path }); });
            go("Reinstate"); Sound("Reinstate", path, "Released", false);
            Same("reinstated at its revision", "1", Now(path).Revision);

            // As another computer would get it.
            _sw.CloseAllDocuments(true);
            File.SetAttributes(path, FileAttributes.Normal);
            File.Delete(path);
            user.Pick = Path.GetFileName(path);
            Actions(user).OpenFromVault();
            doc = Doc(path);
            Same("a fresh copy says the same", "Second 1 TT", Property(doc, "Description") + " " + Property(doc, "Revision") + " " + Property(doc, "ApprovedBy"));
        }

        /// <summary>A change of state whose window is expected to say no.</summary>
        static void go2(Person user, string path, string step)
        {
            user.Step = step;
            user.Told.Clear();
            Actions(user).Do("change-state", new[] { path });
            Say(step + " without a comment: the window says why not", user.Told.Any(t => t.Contains("comment")), string.Join("; ", user.Told));
        }

        /// <summary>Every window, opened the way a user opens it, with much and with little in it.</summary>
        static void Windows()
        {
            string[] parts = Enumerable.Range(1, 12).Select(i => "Window part " + i + ".SLDPRT").ToArray();
            Part(parts[0]);
            foreach (string other in parts.Skip(1)) File.Copy(At(parts[0]), At(other));
            foreach (string part in parts) Open(At(part));
            Assembly("Window top.SLDASM", parts);
            foreach (string comment in new[] { "", "Short", string.Join("\r\n", Enumerable.Repeat("A long comment that needs a scroll bar, line after line.", 30)) })
            {
                Person user = new Person { Comment = comment, Cancel = true };
                Actions(user).Do("check-in", null);
                Say("cancel stores nothing", !Now(At("Window top.SLDASM")).InVault, "");
                Same("all are offered", 13, user.Offered.Split(',').Length);
            }
            Person person = new Person { Comment = string.Join("\r\n", Enumerable.Repeat("Longer than the box", 40)), Keep = true };
            Actions(person).Do("check-in", null);
            FileStatus top = Now(At("Window top.SLDASM"));
            Say("checked in and kept out", top.HeldHere && top.Latest == 1, top.Version);
            person.Keep = false;
            person.Comment = "x";
            Actions(person).Do("undo-check-out", null);
            // Without a reason to ask, a single file is checked out at once, and an assembly's window lists its parts.
            Actions(person).Do("check-out", null);
            Say("the assembly alone is ticked", person.Offered.StartsWith("+Window top.SLDASM, -"), person.Offered);
            Actions(person).Do("undo-check-out", null);
            person.Cancel = true;
            person.Step = "Check";
            Actions(person).Do("change-state", new[] { At("Window top.SLDASM") });
            Say("cancelled, nothing moved", !Now(At("Window top.SLDASM")).State.Contains("Checked"), "");
            person.Step = "No such step";
            Actions(person).Do("change-state", new[] { At("Window top.SLDASM") });
            person.Pick = "Nothing by this name";
            Actions(person).OpenFromVault();
            person.Tell(string.Join("\n", Enumerable.Repeat("A message that is much longer than the window is high.", 80)));
        }

        static void NamesOfFiles()
        {
            string[] names = { "Ærø ßtraße 日本.SLDPRT", "R&D & 100% #1 {x}.SLDPRT", "O'Ring, 10x2; v1.0.SLDPRT", "-dash first.sldprt", "UPPER lower.SldPrt",
                new string('n', 110) + ".SLDPRT", "dots.in.the.name.SLDPRT", "[a] ~b $c =e +f.SLDPRT" };
            foreach (string name in names)
            {
                _sw.CloseAllDocuments(true);
                string path = At(name);
                IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
                Block(part);
                try { SaveAs(part, path); }
                catch (Exception ex) { Say("saved " + name, false, ex.Message); continue; }
                Person user = new Person();
                try
                {
                    Actions(user).Do("check-in", null);
                    Sound(name, path, Now(path).State, false);
                    Actions(user).Do("check-out", null);
                    Actions(user).Do("check-in", null);
                    Same(name + ": in and out again", 2, Now(path).Latest);
                }
                catch (VaultException ex) { Say(name, false, ex.Message); }
            }
        }

        static void Folders()
        {
            string deep = Path.Combine(_folder, "One & two", "Drei, vier", "fünf");
            Directory.CreateDirectory(deep);
            IModelDoc2 part = New(swUserPreferenceStringValue_e.swDefaultTemplatePart, 0);
            Block(part);
            string path = Path.Combine(deep, "Deep.SLDPRT");
            SaveAs(part, path);
            Actions(new Person()).Do("check-in", null);
            Sound("deep down", path, Now(path).State, false);
            Same("the vault has it there", "Edge folders/One & two/Drei, vier/fünf", _helper.Run("status", path).Part("file").Text("folder"));
            // The same name in another folder is another file to Windows, and taken in the vault.
            _sw.CloseAllDocuments(true);
            string twin = At("Deep.SLDPRT");
            File.Copy(path, twin);
            File.SetAttributes(twin, FileAttributes.Normal);
            Denied("a second file of that name", "not the vault's copy", delegate { Actions(new Person()).Do("check-in", new[] { twin }); });
            Say("and is left as it was", File.Exists(twin) && !new FileInfo(twin).IsReadOnly, "");
            _sw.CloseAllDocuments(true);
            // Changed only in capitals.
            Actions(new Person()).Do("check-out", new[] { path.ToUpperInvariant() });
            Say("capitals in the path make no difference", Now(path).HeldHere, "");
            Actions(new Person()).Do("undo-check-out", new[] { path.ToLowerInvariant() });
        }

        /// <summary>Templates give properties a type. What PDMLite writes must fit those too.</summary>
        static void PropertyTypes()
        {
            IModelDoc2 part = Part("Typed.SLDPRT");
            Add(part, "", "DateOfDrawing", swCustomInfoType_e.swCustomInfoDate, DateTime.Today.ToString("d"));
            Add(part, "", "Revision", swCustomInfoType_e.swCustomInfoNumber, "7");
            Add(part, "", "Part Number", swCustomInfoType_e.swCustomInfoNumber, "12");
            Add(part, "", "PartNo", swCustomInfoType_e.swCustomInfoYesOrNo, "Yes");
            Add(part, "", "CheckedDate", swCustomInfoType_e.swCustomInfoDate, DateTime.Today.ToString("d"));
            Add(part, "", "Weight", swCustomInfoType_e.swCustomInfoDouble, "1.5");
            ((IPartDoc)part).SetMaterialPropertyName2("", "SOLIDWORKS Materials", "Plain Carbon Steel");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            string path = At("Typed.SLDPRT");
            Sound("typed properties", path, Now(path).State, false);
            Same("the number fits", Now(path).PartNumber, Property(part, "PartNo"));
            Same("and the other", Now(path).PartNumber, Property(part, "Part Number"));
            Same("the revision", "0", Property(part, "Revision"));
            Same("the old approval is gone", "", Property(part, "CheckedDate"));
            Say("the weight", Property(part, "Weight").StartsWith("0.1"), Property(part, "Weight"));
        }

        static void PropertyValues()
        {
            IModelDoc2 part = Part("Values.SLDPRT");
            string path = At("Values.SLDPRT"), title = Path.GetFileName(path);
            Dictionary<string, string> given = new Dictionary<string, string>
            {
                { "Description", "Plate \"A\" 10 < 20 & 30\\40 = ½ ° µ 日本 {0} %s" },
                { "PartName", new string('x', 1000) },
                { "HeatTreatment", "Line one\nLine two" },
                { "SurfaceTreatment", "  spaces around  " },
            };
            foreach (KeyValuePair<string, string> one in given) Add(part, "", one.Key, swCustomInfoType_e.swCustomInfoText, one.Value);
            Add(part, "", "Material", swCustomInfoType_e.swCustomInfoText, "\"SW-Material@" + title + "\"");
            Add(part, "", "DateOfDrawing", swCustomInfoType_e.swCustomInfoText, "not a date");
            Add(part, "", "Not on any card", swCustomInfoType_e.swCustomInfoText, "kept in the file");
            ((IPartDoc)part).SetMaterialPropertyName2("", "SOLIDWORKS Materials", "Plain Carbon Steel");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Answer card = Card(path);
            Same("special characters", given["Description"], card.Text("Description"));
            Same("a long value", 1000, card.Text("Part Name").Length);
            Say("two lines", card.Text("Heat Treatment").Replace("\r", "") == given["HeatTreatment"], card.Text("Heat Treatment"));
            Same("spaces go", "spaces around", card.Text("Surface Treatment"));
            Same("a linked material", "Plain Carbon Steel", card.Text("Material"));
            Say("something that isn't a date is said", user.Told.Any(t => t.Contains("not a date")), string.Join("; ", user.Told));
            Same("other properties stay", "kept in the file", Property(part, "Not on any card"));
            // Emptied and removed again.
            Actions(user).Do("check-out", null);
            Add(part, "", "Description", swCustomInfoType_e.swCustomInfoText, "");
            part.Extension.get_CustomPropertyManager("").Delete2("PartName");
            Actions(user).Do("check-in", null);
            Same("what is emptied is empty on the card", " ", Card(path).Text("Description") + " " + Card(path).Text("Part Name"));
        }

        static void ManyConfigurations()
        {
            IModelDoc2 part = Part("Many.SLDPRT");
            string path = At("Many.SLDPRT"), first = new CadFile(_sw, part).ActiveConfiguration;
            string[] others = { "M10 x 25", "Größe & Co", "200%" };
            foreach (string name in others) Say("configuration " + name, part.AddConfiguration3(name, "", "", 0) != null, "");
            foreach (string name in others)
            {
                Add(part, name, "Description", swCustomInfoType_e.swCustomInfoText, "Of " + name);
                Add(part, name, "PartNo", swCustomInfoType_e.swCustomInfoText, "OLD-" + name);
                Add(part, name, "Revision", swCustomInfoType_e.swCustomInfoText, "Z");
            }
            Add(part, "", "Description", swCustomInfoType_e.swCustomInfoText, "Of the file");
            part.ShowConfiguration2("M10 x 25");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Same("the card is the active one's", "Of M10 x 25", Card(path).Text("Description"));
            Same("still active", "M10 x 25", new CadFile(_sw, part).ActiveConfiguration);
            // A drawing shows a configuration's own property first, so an old number there would be printed.
            foreach (string name in others)
            {
                Same("the number in " + name, Now(path).PartNumber, PropertyOf(part, name, "PartNo"));
                Same("the revision in " + name, "0", PropertyOf(part, name, "Revision"));
            }
            foreach (string step in new[] { "Start Work", "Check", "Approve", "Release" })
            {
                if (Now(path).Step("step:" + step) == null) continue;
                Actions(user).Do("step:" + step, new[] { path });
            }
            Sound("released", path, "Released", false);
            IModelDoc2 now = Doc(path);
            foreach (string name in new[] { first }.Concat(others))
            {
                string own = PropertyOf(now, name, "ApprovedBy");
                Say("the approval in " + name, own == "TT" || own == "", own);
                Same("configuration " + name + " is still there", true, new CadFile(_sw, now).Configurations.Contains(name));
            }
        }

        /// <summary>A standard part as FastLib writes it, with its own name for the number.</summary>
        static void FromGenerator()
        {
            IModelDoc2 part = Part("HB_M10x1.5x40_8.8.SLDPRT");
            string path = At("HB_M10x1.5x40_8.8.SLDPRT");
            foreach (string[] one in new[] { new[] { "Description", "HEX BOLT M10x1.5x40 8.8" }, new[] { "PartNo", "HB_M10x1.5x40_8.8" }, new[] { "Standard", "ISO 4014" },
                new[] { "Grade", "8.8" }, new[] { "Finish", "Zinc" } })
                Add(part, "", one[0], swCustomInfoType_e.swCustomInfoText, one[1]);
            ((IPartDoc)part).SetMaterialPropertyName2("", "SOLIDWORKS Materials", "Plain Carbon Steel");
            new CadFile(_sw, part).Save();
            object answer = Quiet.CheckIn(_helper, _sw, path, "FastLib", true);
            Sound("checked in without a window", path, Now(path).State, false);
            Say("it answers with the number", answer.ToString().Contains(Now(path).PartNumber), answer.ToString());
            Same("the vault's number wins", Now(path).PartNumber, Property(part, "PartNo"));
            Same("description", "HEX BOLT M10x1.5x40 8.8", Card(path).Text("Description"));
            Same("material", "Plain Carbon Steel", Card(path).Text("Material"));
            Say("weight", Card(path).Text("Weight").StartsWith("0.1"), Card(path).Text("Weight"));
            Same("what has no variable stays in the file", "ISO 4014", Property(part, "Standard"));
            Same("nobody drew it", "", Property(part, "DrawnBy"));
            Same("nor on the card", "", Card(path).Text("Drawn By"));
            Say("when is filled in", Property(part, "DateOfDrawing") != "", "");
            Denied("again, without a check-out", "not checked out", delegate { Quiet.CheckIn(_helper, _sw, path, "", true); });
        }

        static void OddAssemblies()
        {
            Assembly("Nothing in it.SLDASM");
            Actions(new Person()).Do("check-in", null);
            Sound("an empty assembly", At("Nothing in it.SLDASM"), Now(At("Nothing in it.SLDASM")).State, false);

            _sw.CloseAllDocuments(true);
            Part("Shown.SLDPRT");
            Part("Hidden.SLDPRT");
            IModelDoc2 assembly = Assembly("Odd.SLDASM", "Shown.SLDPRT", "Shown.SLDPRT", "Hidden.SLDPRT");
            Array components = (Array)((IAssemblyDoc)assembly).GetComponents(true);
            ((IComponent2)components.GetValue(2)).SetSuppression2((int)swComponentSuppressionState_e.swComponentSuppressed);
            ((IComponent2)components.GetValue(1)).SetSuppression2((int)swComponentSuppressionState_e.swComponentLightweight);
            // A part that lives inside the assembly only.
            Component2 made;
            int code = ((IAssemblyDoc)assembly).InsertNewVirtualPart(null, out made);
            Say("a virtual part", code == (int)swInsertNewPartErrorCode_e.swInsertNewPartError_NoError && made != null, "code " + code);
            new CadFile(_sw, assembly).Save();
            // SOLIDWORKS sometimes has the first part in front after that, and the one in front is checked in.
            Activate(At("Odd.SLDASM"));
            Person user = new Person();
            Actions(user).Do("check-in", null);
            string path = At("Odd.SLDASM");
            Say("nothing went wrong", user.Told.TrueForAll(t => t.Contains("no material")), user.Offered + " | " + string.Join("; ", user.Told));
            Sound("suppressed, lightweight and virtual", path, Now(path).State, false);
            Say("the virtual part is no file of its own", !user.Offered.Contains("^"), user.Offered);
            foreach (string part in new[] { "Shown.SLDPRT", "Hidden.SLDPRT" })
                Say(part + " is recorded as used", UsedBy(_helper, part).Contains("Odd.SLDASM"), UsedBy(_helper, part));

            // Opened again, everything lightweight, and changed.
            _sw.CloseAllDocuments(true);
            Open(path);
            Actions(user).Do("check-out", new[] { path });
            new CadFile(_sw, Doc(path)).WriteProperty("Description", "Again");
            Actions(user).Do("check-in", new[] { path });
            Sound("again", path, Now(path).State, false);
            Say("still used", UsedBy(_helper, "Hidden.SLDPRT").Contains("Odd.SLDASM " + Now(path).Latest), UsedBy(_helper, "Hidden.SLDPRT"));
        }

        static void MissingPart()
        {
            Part("Stays.SLDPRT");
            Part("Goes.SLDPRT");
            Assembly("Holes.SLDASM", "Stays.SLDPRT", "Goes.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            File.SetAttributes(At("Goes.SLDPRT"), FileAttributes.Normal);
            File.Delete(At("Goes.SLDPRT"));
            string path = At("Holes.SLDASM");
            Actions(new Person()).Do("check-out", new[] { path });
            Denied("a part that is missing is named", "Goes.SLDPRT", delegate { Actions(new Person()).Do("check-in", new[] { path }); });
            Say("the assembly is still checked out", Now(path).HeldHere, "");
            Actions(new Person()).Do("get-latest", new[] { At("Goes.SLDPRT") });
            _sw.CloseAllDocuments(true);
            Actions(new Person()).Do("check-in", new[] { path });
            Sound("with the part back", path, Now(path).State, false);
        }

        static void Elsewhere(Action action)
        {
            string here = Environment.GetEnvironmentVariable("PDM_HELPER_SETTINGS");
            Environment.SetEnvironmentVariable("PDM_HELPER_SETTINGS", Environment.GetEnvironmentVariable("PDMLITE_TEST_OTHER"));
            try { action(); }
            finally { Environment.SetEnvironmentVariable("PDM_HELPER_SETTINGS", here); }
        }

        static void TwoComputers()
        {
            Part("Shared.SLDPRT");
            string path = At("Shared.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            string there = null;
            Elsewhere(delegate
            {
                there = _helper.Run("open", "Shared.SLDPRT").Text("path");
                Actions(new Person()).Do("check-out", new[] { there });
            });
            foreach (string action in new[] { "check-out", "check-in", "undo-check-out", "change-state", "rename" })
                Denied(action + " while it is out elsewhere", action == "check-in" || action == "undo-check-out" ? "not checked out" : "OTHER-PC",
                    delegate { Actions(new Person()).Do(action, new[] { path }); });
            Elsewhere(delegate
            {
                IModelDoc2 doc = Open(there);
                new CadFile(_sw, doc).WriteProperty("Description", "From the other computer");
                Actions(new Person()).Do("check-in", new[] { there });
                _sw.CloseAllDocuments(true);
            });
            Say("a newer version is noticed", Now(path).Warning.Contains("newer version"), Now(path).Warning);
            Open(path);
            Actions(new Person()).Do("check-out", null);
            Sound("checking out gets the newer one first", path, Now(path).State, true);
            Same("and shows it", "From the other computer", Property(Doc(path), "Description"));
            Elsewhere(delegate { Denied("and now the other has to wait", "TEST-PC", delegate { Actions(new Person()).Do("check-out", new[] { there }); }); });
            Actions(new Person()).Do("undo-check-out", null);

            // An assembly that uses the old version of a part.
            _sw.CloseAllDocuments(true);
            Open(path);
            Assembly("Shared top.SLDASM", "Shared.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            Elsewhere(delegate
            {
                _helper.Run("open", "Shared.SLDPRT");
                Actions(new Person()).Do("check-out", new[] { there });
                new CadFile(_sw, Open(there)).WriteProperty("Description", "Newest");
                Actions(new Person()).Do("check-in", new[] { there });
                _sw.CloseAllDocuments(true);
            });
            Open(At("Shared top.SLDASM"));
            Actions(new Person()).Do("get-latest", null);
            Same("get latest brings the parts of an open assembly along", Now(path).Latest + "/" + Now(path).Latest, Now(path).Version);
            Same("and SOLIDWORKS shows it", "Newest", Property(Doc(path), "Description"));
        }

        /// <summary>
        /// An outdated file that is open, by itself or only because another uses it. SOLIDWORKS itself crashes if that is done wrong.
        /// </summary>
        static void GetLatest()
        {
            Part("Rel.SLDPRT");
            string path = At("Rel.SLDPRT"), old = At("old.bin"), sub = At("Rel sub.SLDASM");
            Actions(new Person()).Do("check-in", null);
            File.Copy(path, old);
            Assembly("Rel sub.SLDASM", "Rel.SLDPRT", "Rel.SLDPRT");
            Actions(new Person()).Do("check-in", new[] { sub });
            Assembly("Rel top.SLDASM", "Rel sub.SLDASM", "Rel.SLDPRT");
            Drawing("Rel.SLDDRW", "Rel.SLDPRT");
            foreach (string user in new[] { "Rel top.SLDASM", "Rel.SLDDRW" }) Actions(new Person()).Do("check-in", new[] { At(user) });
            _sw.CloseAllDocuments(true);
            Open(path);
            Actions(new Person()).Do("check-out", null);
            new CadFile(_sw, Doc(path)).WriteProperty("Description", "Newest");
            Actions(new Person()).Do("check-in", null);

            foreach (string name in new[] { "Rel.SLDPRT", "Rel sub.SLDASM", "Rel top.SLDASM", "Rel.SLDDRW" })
            {
                _sw.CloseAllDocuments(true);
                File.SetAttributes(path, FileAttributes.Normal);
                File.Copy(old, path, true);
                File.SetAttributes(path, FileAttributes.ReadOnly);
                Open(At(name));
                Same(name + ": open by itself or not", path == At(name), VaultActions.HasWindow(Doc(path)));
                Same(name + ": the old one is open", "", Property(Doc(path), "Description"));
                Person user = new Person();
                Actions(user).Do("get-latest", null);
                Same(name + ": the newer one is shown", "Newest", Property(Doc(path), "Description"));
                Say(name + ": nothing to complain about", user.Told.Count == 0, string.Join("; ", user.Told));
                Same(name + ": still in front", At(name), ((IModelDoc2)_sw.ActiveDoc).GetPathName());
                Same(name + ": no window is left behind", path == At(name), VaultActions.HasWindow(Doc(path)));
                Sound(name + ": the part", path, Now(path).State, false);
            }
        }

        /// <summary>A check-in in place of the latest version, over and over, and where it must not be possible.</summary>
        static void ReplaceLatest()
        {
            IModelDoc2 part = Part("Slim.SLDPRT");
            string path = At("Slim.SLDPRT");
            Person user = new Person { Replace = true };
            Actions(user).Do("check-in", null);
            Same("a new part has one version", "1/1", Now(path).Version);
            Same("with its number in it", Now(path).PartNumber, Property(part, "PartNo"));
            for (int i = 1; i <= 5; i++)
            {
                Actions(user).Do("check-out", null);
                new CadFile(_sw, part).WriteProperty("Description", "Take " + i);
                Actions(user).Do("check-in", null);
                Sound("take " + i, path, Now(path).State, false);
                Same("take " + i + ", still one version", "1/1 Take " + i, Now(path).Version + " " + Card(path).Text("Description"));
            }
            user.Replace = false;
            Actions(user).Do("check-out", null);
            Actions(user).Do("check-in", null);
            Same("not ticked adds one", "2/2", Now(path).Version);

            // A copy from before it was replaced is old, and is never taken for the latest.
            File.Copy(path, At("before.bin"));
            user.Replace = true;
            user.Keep = true;
            Actions(user).Do("check-out", null);
            new CadFile(_sw, part).WriteProperty("Description", "Kept out");
            Actions(user).Do("check-in", null);
            Same("replaced and kept checked out", "2/2 True", Now(path).Version + " " + Now(path).HeldHere);
            user.Keep = false;
            Actions(user).Do("undo-check-out", null);
            _sw.CloseAllDocuments(true);
            File.SetAttributes(path, FileAttributes.Normal);
            File.Copy(At("before.bin"), path, true);
            File.SetAttributes(path, FileAttributes.ReadOnly);
            Say("the replaced one is old", Now(path).Old && Now(path).Replaced && !Now(path).Changed, Now(path).Version + " " + Now(path).Warning);
            Open(path);
            Actions(user).Do("check-out", null);
            Same("checking out gets what replaced it", "Kept out", Property(Doc(path), "Description"));
            Actions(user).Do("check-in", null);

            // Used by an assembly, and then released: neither may change under those who rely on it.
            Assembly("Slim top.SLDASM", "Slim.SLDPRT");
            Actions(user).Do("check-in", new[] { At("Slim top.SLDASM") });
            int before = Now(path).Latest;
            Actions(user).Do("check-out", new[] { path });
            Actions(user).Do("check-in", new[] { path });
            Say("not while an assembly uses it", !user.CanReplace && Now(path).Latest == before + 1, Now(path).Version);
            foreach (string step in new[] { "Start Work", "Check", "Approve", "Release", "New Revision" })
                if (Now(path).Step("step:" + step) != null) Actions(user).Do("step:" + step, new[] { path });
            before = Now(path).Latest;
            Actions(user).Do("check-out", new[] { path });
            Actions(user).Do("check-in", new[] { path });
            Say("not what was released", !user.CanReplace && Now(path).Latest == before + 1, Now(path).Version);
        }

        static void AgainAndAgain()
        {
            IModelDoc2 part = Part("Often.SLDPRT");
            string path = At("Often.SLDPRT");
            Person user = new Person { Keep = true };
            Actions(user).Do("check-in", null);
            for (int i = 2; i <= 10; i++)
            {
                new CadFile(_sw, part).WriteProperty("Description", "Round " + i);
                Actions(user).Do("check-in", null);
                Same("round " + i, i + "/" + i + " True", Now(path).Version + " " + Now(path).HeldHere);
            }
            user.Keep = false;
            Actions(user).Do("check-in", null);
            Sound("let go", path, Now(path).State, false);
            // One set of actions for long, as the add-in has it.
            VaultActions kept = Actions(user);
            for (int i = 0; i < 5; i++)
            {
                kept.Do("check-out", null);
                kept.Do("undo-check-out", null);
            }
            Sound("in and out", path, Now(path).State, false);
        }

        static void Undo()
        {
            IModelDoc2 part = Part("Undone.SLDPRT");
            string path = At("Undone.SLDPRT");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Actions(user).Do("check-out", null);
            new CadFile(_sw, part).WriteProperty("Description", "Not wanted");
            part.SetSaveFlag();
            // Changed in SOLIDWORKS only. The file on disk is still the vault's.
            Actions(user).Do("undo-check-out", null);
            FileStatus now = Now(path);
            Say("it is let go", !now.HeldHere, "");
            Same("the copy on disk is the vault's", now.Latest + "/" + now.Latest, now.Version);
            Say("and what SOLIDWORKS shows isn't passed off as the vault's", user.Told.Count > 0 || Property(Doc(path), "Description") != "Not wanted", "nothing was said");
        }

        static void DeletedCopy()
        {
            Part("Wiped.SLDPRT");
            string path = At("Wiped.SLDPRT");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            _sw.CloseAllDocuments(true);
            File.SetAttributes(path, FileAttributes.Normal);
            File.Delete(path);
            Actions(user).Do("check-out", new[] { path });
            Say("checking out brings it back", File.Exists(path) && Now(path).HeldHere, "");
            File.Delete(path);
            Denied("checking in nothing is explained", "missing", delegate { Actions(user).Do("check-in", new[] { path }); });
            Actions(user).Do("undo-check-out", new[] { path });
            Actions(user).Do("get-latest", new[] { path });
            Sound("back again", path, Now(path).State, false);
            // The whole folder is gone.
            File.SetAttributes(path, FileAttributes.Normal);
            Directory.Delete(_folder, true);
            Actions(user).Do("get-latest", new[] { path });
            Say("with its folder too", File.Exists(path), "");
        }

        static void NothingChanged()
        {
            Part("Same.SLDPRT");
            string path = At("Same.SLDPRT");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            int before = Now(path).Latest;
            Actions(user).Do("check-out", null);
            Actions(user).Do("check-in", null);
            Sound("checked in unchanged", path, Now(path).State, false);
            Console.WriteLine("       unchanged check-in: version " + before + " became " + Now(path).Latest);
        }

        static void ReadOnlyByHand()
        {
            IModelDoc2 part = Part("Locked.SLDPRT");
            string path = At("Locked.SLDPRT");
            File.SetAttributes(path, FileAttributes.ReadOnly);
            Person user = new Person();
            try
            {
                Actions(user).Do("check-in", null);
                Sound("a new file that Windows has read-only", path, Now(path).State, false);
            }
            catch (VaultException ex)
            {
                Say("a new file that Windows has read-only is explained", ex.Message.Contains("read-only") || ex.Message.Contains("could not save"), ex.Message);
                Say("and nothing is stored", !Now(path).InVault, "");
            }
            // The attribute taken off by hand, and changed without a check-out.
            _sw.CloseAllDocuments(true);
            if (!Now(path).InVault) return;
            File.SetAttributes(path, FileAttributes.Normal);
            part = Open(path);
            new CadFile(_sw, part).WriteProperty("Description", "Behind its back");
            new CadFile(_sw, part).Save();
            Say("a change without a check-out is noticed", Now(path).Warning.Contains("without being checked out"), Now(path).Warning);
            Denied("and can't be checked in", "not checked out", delegate { Actions(user).Do("check-in", null); });
        }

        static void SeveralClosed()
        {
            string[] names = { "Loose 1.SLDPRT", "Loose 2.SLDPRT", "Loose 3.SLDPRT" };
            foreach (string name in names) Part(name);
            _sw.CloseAllDocuments(true);
            Person user = new Person();
            string[] paths = names.Select(At).ToArray();
            Actions(user).Do("check-in", paths);
            Say("three closed files at once", _helper.Overview(paths).TrueForAll(s => s.Version == "1/1"), "");
            Same("nothing is left open", 0, _sw.GetDocumentCount());
            Actions(user).Do("check-out", paths.Take(2).ToArray());
            Denied("some of them are out", "not checked out", delegate { Actions(user).Do("check-in", paths); });
            Say("then nothing at all is done", Now(paths[0]).HeldHere && Now(paths[1]).HeldHere, "");
            Actions(user).Do("undo-check-out", paths.Take(2).ToArray());
            if (Now(paths[0]).Step("step:Start Work") != null) Actions(user).Do("step:Start Work", paths);
            Actions(user).Do("step:Check", paths);
            Say("checked together", _helper.Overview(paths).TrueForAll(s => s.State == "Checked"), "");
            user.Comment = "One of them";
            Actions(user).Do("step:Send back", new[] { paths[0] });
            Denied("in different states", "", delegate { Actions(user).Do("step:Approve", paths); });
            Same("then none moves", "In Work Checked Checked", string.Join(" ", _helper.Overview(paths).ConvertAll(s => s.State)));
        }

        /// <summary>Each thing the server is asked for fails once. The file must stay whole, and the next try must work.</summary>
        static void ServerTrouble()
        {
            Part("Trouble.SLDPRT");
            string path = At("Trouble.SLDPRT");
            Helper failing = new Helper(Process.GetCurrentProcess().MainModule.FileName);
            Action<string, string, Person> fail = delegate(string command, string action, Person user)
            {
                Environment.SetEnvironmentVariable(RealHelper, _program);
                Environment.SetEnvironmentVariable(FailsOn, command);
                try
                {
                    new VaultActions(_sw, failing, user).Do(action, null);
                    Say(action + " when " + command + " fails: it is said", user.Told.Any(t => t.Contains("made to fail")), string.Join("; ", user.Told));
                }
                catch (VaultException ex) { Say(action + " when " + command + " fails: it is said", (ex.Message + string.Join("", user.Asked)).Contains("made to fail"), ex.Message); }
                catch (Exception ex) { Say(action + " when " + command + " fails", false, ex.ToString()); }
                finally
                {
                    Environment.SetEnvironmentVariable(RealHelper, null);
                    Environment.SetEnvironmentVariable(FailsOn, null);
                }
            };
            foreach (string command in new[] { "overview", "status", "api", "session", "check-in" })
            {
                fail(command, "check-in", new Person());
                Say(command + " failed: nothing is stored", !Now(path).InVault, "");
                Say(command + " failed: still open and editable", Doc(path) != null && !Doc(path).IsOpenedReadOnly(), "");
            }
            Actions(new Person()).Do("check-in", null);
            Sound("then it works", path, Now(path).State, false);
            fail("check-out", "check-out", new Person());
            Sound("a failed check-out changes nothing", path, Now(path).State, false);
            Actions(new Person()).Do("check-out", null);
            fail("check-in", "check-in", new Person());
            Say("a failed check-in stays checked out and editable", Now(path).HeldHere && !Doc(path).IsOpenedReadOnly(), "");
            Actions(new Person()).Do("check-in", null);
            foreach (string step in new[] { "Start Work", "Check", "Approve" })
                if (Now(path).Step("step:" + step) != null) Actions(new Person()).Do("step:" + step, null);
            foreach (string command in new[] { "prepare-release", "release-with-content" })
            {
                fail(command, "step:Release", new Person { Yes = false });
                Sound(command + " failed", path, "Approved", false);
            }
            Actions(new Person()).Do("step:Release", null);
            Sound("then it is released", path, "Released", false);
        }

        static Answer Server(string method, string path, object body)
        {
            return _helper.Send(new { method = method, path = path, body = body }, "api");
        }

        /// <summary>Variables that an administrator adds, of every type.</summary>
        static void OwnVariables()
        {
            Server("POST", "/admin/variables", new { name = "Edge Standard", type = "text", property = "Standard", applies_to = new[] { "part" } });
            Server("POST", "/admin/variables", new { name = "Edge Length", type = "number", unit = "mm", properties = new[] { "Length", "L" }, applies_to = new[] { "part", "assembly" } });
            Server("POST", "/admin/variables", new { name = "Edge Bought", type = "yes_no", property = "Bought", applies_to = new[] { "part" } });
            Server("POST", "/admin/variables", new { name = "Edge Finish", type = "list", values = new[] { "Zinc", "Black" }, property = "Finish", applies_to = new[] { "part" } });
            Server("POST", "/admin/variables", new { name = "Edge Due", type = "date", property = "Due", applies_to = new[] { "part" } });
            Server("POST", "/admin/variables", new { name = "Edge Sheet", type = "text", property = "SheetNote", applies_to = new[] { "drawing" } });
            IModelDoc2 part = Part("Own.SLDPRT");
            string path = At("Own.SLDPRT");
            Add(part, "", "Standard", swCustomInfoType_e.swCustomInfoText, "ISO 4762");
            Add(part, "", "L", swCustomInfoType_e.swCustomInfoNumber, "40");
            Add(part, "", "Bought", swCustomInfoType_e.swCustomInfoYesOrNo, "Yes");
            Add(part, "", "Finish", swCustomInfoType_e.swCustomInfoText, "Not in the list");
            Add(part, "", "Due", swCustomInfoType_e.swCustomInfoDate, new DateTime(2027, 2, 3).ToString("d"));
            Add(part, "", "SheetNote", swCustomInfoType_e.swCustomInfoText, "Not for a part");
            Person user = new Person();
            Actions(user).Do("check-in", null);
            Answer card = Card(path);
            Same("text", "ISO 4762", card.Text("Edge Standard"));
            Same("a number, from its second property", "40", card.Text("Edge Length"));
            Same("yes or no", "Yes", card.Text("Edge Bought"));
            Same("a value outside the list doesn't stop the check-in", "Not in the list", card.Text("Edge Finish"));
            Same("a date", "2027-02-03", card.Text("Edge Due"));
            Same("one for drawings isn't on a part", "", card.Text("Edge Sheet"));
            // One retired and one renamed while the file is in use.
            foreach (Answer variable in _helper.ServerList("/variables"))
                if (variable.Text("name") == "Edge Bought" || variable.Text("name") == "Edge Standard")
                    Server("PUT", "/admin/variables/" + variable.Text("id"), new { name = variable.Text("name").Replace("Standard", "Norm"), type = variable.Text("type"),
                        properties = variable.Texts("properties"), applies_to = variable.Texts("applies_to"), retired = variable.Text("name") == "Edge Bought", changed = variable.Number("changed") });
            Actions(user).Do("check-out", null);
            Add(part, "", "Standard", swCustomInfoType_e.swCustomInfoText, "ISO 4017");
            Actions(user).Do("check-in", null);
            Same("under its new name", "ISO 4017", Card(path).Text("Edge Norm"));
        }

        static void RequiredVariable()
        {
            Answer made = Server("POST", "/admin/variables", new { name = "Edge Needed", type = "text", property = "Needed", applies_to = new[] { "part" }, required_for_release = true });
            IModelDoc2 part = Part("Needs.SLDPRT");
            string path = At("Needs.SLDPRT");
            Person user = new Person { Yes = false };
            try
            {
                Actions(user).Do("check-in", null);
                foreach (string step in new[] { "Start Work", "Check", "Approve" })
                    if (Now(path).Step("step:" + step) != null) Actions(user).Do("step:" + step, null);
                string state = Now(path).State;
                Denied("a release without it is refused, by name", "Edge Needed", delegate { Actions(user).Do("step:Release", null); });
                Sound("and nothing is half done", path, state, false);
                user.Comment = "Fill it in";
                Actions(user).Do("step:Send back", null);
                Actions(user).Do("check-out", null);
                new CadFile(_sw, Doc(path)).WriteProperty("Needed", "here");
                Actions(user).Do("check-in", null);
                foreach (string step in new[] { "Check", "Approve", "Release" }) Actions(user).Do("step:" + step, null);
                Sound("with it", path, "Released", false);
            }
            finally
            {
                Server("PUT", "/admin/variables/" + made.Text("id"), new { name = "Edge Needed", type = "text", property = "Needed", retired = true, changed = made.Number("changed") });
            }
        }

        static void RenameForReal()
        {
            Part("Old name.SLDPRT");
            Drawing("Old name.SLDDRW", "Old name.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            Assembly("Uses it.SLDASM", "Old name.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            Person user = new Person();
            Actions(user).Do("rename", new[] { At("Old name.SLDPRT") });
            Say("nothing typed, nothing done", File.Exists(At("Old name.SLDPRT")), "");
            foreach (string wrong in new[] { "a/b.SLDPRT", "a:b.SLDPRT", "con.SLDPRT" })
            {
                user.NewName = wrong;
                try { Actions(user).Do("rename", new[] { At("Old name.SLDPRT") }); }
                catch (VaultException ex) { Console.WriteLine("       " + wrong + ": " + ex.Message.Replace("\n", " ")); }
                Say("the name " + wrong + " is refused", File.Exists(At("Old name.SLDPRT")), "");
            }
            user.NewName = "New name.SLDPRT";
            Actions(user).Do("rename", new[] { At("Old name.SLDPRT") });
            Say("part and drawing are renamed", File.Exists(At("New name.SLDPRT")) && File.Exists(At("New name.SLDDRW")), "");
            foreach (string name in new[] { "New name.SLDPRT", "New name.SLDDRW", "Uses it.SLDASM" }) Sound("renamed, " + name, At(name), Now(At(name)).State, false);
            user.NewName = "NEW name.SLDPRT";
            Actions(user).Do("rename", new[] { At("New name.SLDPRT") });
            Same("only the capitals", "NEW name.SLDPRT", Path.GetFileName(Directory.GetFiles(_folder, "new name.sldprt")[0]));
        }

        /// <summary>A part made from one that is in the vault, with Save As. It is a file of its own, and needs a number of its own.</summary>
        static void SavedAs()
        {
            IModelDoc2 part = Part("Original.SLDPRT");
            Actions(new Person()).Do("check-in", null);
            string number = Now(At("Original.SLDPRT")).PartNumber;
            SaveAs(part, At("Derived.SLDPRT"));
            Actions(new Person()).Do("check-in", null);
            string own = Now(At("Derived.SLDPRT")).PartNumber;
            Say("it has a number of its own", own != "" && own != number, own + " and " + number);
            Same("and shows it", own, Property(Doc(At("Derived.SLDPRT")), "PartNo"));
            Same("the card says the same", own, _helper.Run("status", At("Derived.SLDPRT")).Part("card").Text("part_number"));
            foreach (string step in new[] { "Start Work", "Check", "Approve", "Release" })
                if (Now(At("Derived.SLDPRT")).Step("step:" + step) != null) Actions(new Person()).Do("step:" + step, null);
            SaveAs(Doc(At("Derived.SLDPRT")), At("From released.SLDPRT"));
            Actions(new Person()).Do("check-in", null);
            IModelDoc2 made = Doc(At("From released.SLDPRT"));
            Same("one made from a released part isn't approved", "", Property(made, "ApprovedBy") + Property(made, "CheckedBy") + Property(made, "ApprovedDate"));
        }

        /// <summary>Changes a part that is only open as part of an assembly, without saving it.</summary>
        static void ChangeInside(string path)
        {
            new CadFile(_sw, Doc(path)).WriteProperty("Description", "Only in memory");
            Doc(path).SetSaveFlag();
            Say("changed inside its assembly", Doc(path).GetSaveFlag() && !VaultActions.HasWindow(Doc(path)), "");
        }

        /// <summary>Renaming one part closes its assembly, and with it the other parts that are only open there.</summary>
        static void RenameBesideUnsaved()
        {
            string one = At("RU one.SLDPRT"), two = At("RU two.SLDPRT"), top = At("RU top.SLDASM");
            Part("RU one.SLDPRT");
            Part("RU two.SLDPRT");
            Assembly("RU top.SLDASM", "RU one.SLDPRT", "RU two.SLDPRT");
            Assembly("RU other.SLDASM", "RU two.SLDPRT");
            Person user = new Person { NewName = "RU second name.SLDPRT" };
            Actions(user).Do("check-in", new[] { top });
            Actions(user).Do("check-in", new[] { At("RU other.SLDASM") });

            // As it is most days: looked at and rebuilt, and nothing changed.
            _sw.CloseAllDocuments(true);
            Open(top).EditRebuild3();
            user.Asked.Clear();
            Actions(user).Do("rename", new[] { one });
            Say("an ordinary rename asks nothing", user.Asked.Count == 0, string.Join("; ", user.Asked));
            one = At("RU second name.SLDPRT");
            Say("and is done", File.Exists(one), "");
            user.NewName = "RU third name.SLDPRT";

            _sw.CloseAllDocuments(true);
            Open(top);
            ChangeInside(two);
            user.Yes = false;
            user.Asked.Clear();
            string refused = Try(user, "rename", "RU second name.SLDPRT");
            Say("a part that isn't checked out is asked about", user.Asked.Exists(a => a.Contains("RU two.SLDPRT")), string.Join("; ", user.Asked));
            Say("no renames nothing", refused.Contains("Nothing was renamed") && File.Exists(one), refused);
            Same("and keeps the change", "Only in memory", Property(Doc(two), "Description"));

            Actions(user).Do("check-out", new[] { two });
            refused = Try(user, "rename", "RU second name.SLDPRT");
            Say("one that is checked out is refused", refused.Contains("Save or close these first") && refused.Contains("RU two.SLDPRT"), refused);
            Same("with the change kept", "Only in memory", Doc(two) == null ? "(closed)" : Property(Doc(two), "Description"));

            // Another open assembly keeps it open, so nothing is lost.
            Open(At("RU other.SLDASM"));
            user.Asked.Clear();
            refused = Try(user, "rename", "RU second name.SLDPRT");
            Say("one that stays open is no hindrance", refused == "" && user.Asked.Count == 0 && File.Exists(At("RU third name.SLDPRT")), refused);
            Same("and has its change", "Only in memory", Doc(two) == null ? "(closed)" : Property(Doc(two), "Description"));
        }
    }
}
