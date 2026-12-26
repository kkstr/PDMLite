// Draws every window and the side panel to pictures, in both themes and at several scales, without showing
// anything: the windows are off the screen and are never allowed to take the focus. Run render.ps1.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace PdmLite.Test
{
    static class Render
    {
        [DllImport("kernel32.dll")] static extern uint SetErrorMode(uint mode);
        delegate IntPtr Hook(int code, IntPtr w, IntPtr l);
        [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int kind, Hook hook, IntPtr module, int thread);
        [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr w, IntPtr l);
        [DllImport("kernel32.dll")] static extern int GetCurrentThreadId();
        [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);

        static string _out;
        static readonly Rectangle Away = new Rectangle(-30000, -30000, 4000, 3000);
        static int _failures;

        [STAThread]
        static int Main(string[] args)
        {
            // Nothing may ever appear on the screen: no crash box from Windows and none from Windows Forms.
            // This comes before the first window.
            SetErrorMode(0x0001 | 0x0002);
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
            AppDomain.CurrentDomain.UnhandledException += delegate(object sender, UnhandledExceptionEventArgs e)
            {
                Console.WriteLine("FAIL: " + e.ExceptionObject);
                Environment.Exit(100);
            };
            try { return Run(args); }
            catch (Exception e)
            {
                Console.WriteLine("FAIL: " + e);
                return 100;
            }
        }

        static int Run(string[] args)
        {
            Ui.PerMonitorProgram();
            Application.EnableVisualStyles();
            Ui.Store = null;
            Ui.Failed = delegate(Exception e)
            {
                _failures++;
                Console.WriteLine("FAIL " + e);
            };
            // Windows of this thread can't be activated, so none can take the focus from what is being done.
            Hook never = delegate(int code, IntPtr w, IntPtr l) { return code == 5 ? (IntPtr)1 : CallNextHookEx(IntPtr.Zero, code, w, l); };
            SetWindowsHookEx(5, never, IntPtr.Zero, GetCurrentThreadId());
            Helper helper = new Helper(args[0]);
            _out = args[1];
            Directory.CreateDirectory(_out);
            OwnAccordRule();
            ExportRule();
            UnreadRule();
            AccountRule(helper);
            StateImagesRule();
            foreach (bool dark in new[] { true, false })
            {
                Contrast(new Theme(dark));
                foreach (float scale in args.Skip(2).Select(a => int.Parse(a) / 100f))
                    Draw(helper, dark, scale);
            }
            GC.KeepAlive(never);
            Console.WriteLine(_failures == 0 ? "PASS" : "FAIL: " + _failures);
            return _failures;
        }

        [DllImport("comctl32.dll")]
        static extern int ImageList_GetImageCount(IntPtr list);

        /// <summary>A window with check boxes takes no other picture list with it when it goes, not even much later.</summary>
        static void StateImagesRule()
        {
            Dialogs dialogs = new Dialogs(delegate { return false; }, delegate { return IntPtr.Zero; });
            dialogs.ShowForm = delegate(PdmForm form) { form.Prepare(1, Away); form.Show(); form.Hide(); return DialogResult.Cancel; };
            Ui.Forced = 1;
            Comments.Given = new string[0];
            int killed = 0;
            for (int round = 0; round < 10; round++)
            {
                for (int i = 0; i < 5; i++)
                    dialogs.Ask(new FileQuestion { Title = "Check in", Button = "Check in", Hint = "", AsksComment = true,
                        Files = new List<FileChoice> { new FileChoice { Status = new FileStatus(@"C:\x\A.SLDPRT", new Answer(null)) } } });
                List<ImageList> others = new List<ImageList>();
                for (int i = 0; i < 30; i++) others.Add(Icons.CheckBoxes(18, new Theme(false)));
                List<IntPtr> handles = others.Select(list => list.Handle).ToList();
                GC.Collect();
                GC.WaitForPendingFinalizers();
                killed += handles.Count(handle => ImageList_GetImageCount(handle) != 2);
                GC.KeepAlive(others);
                if (killed > 0) break;
            }
            if (killed > 0) _failures++;
            Console.WriteLine("{0} state images: closing a window leaves other pictures alone ({1} lost)", killed == 0 ? "ok  " : "FAIL", killed);
        }

        /// <summary>While a command runs, its window stays: it can't be called back, and its answer has to be seen.</summary>
        static void AccountRule(Helper helper)
        {
            Action<string, bool> need = delegate(string what, bool good)
            {
                if (!good) _failures++;
                Console.WriteLine("{0} account window: {1}", good ? "ok  " : "FAIL", what);
            };
            Ui.Forced = 1;
            AccountWindows account = new AccountWindows(helper, delegate { return true; });
            foreach (string password in new[] { "right", "wrong" })
            {
                account.ShowForm = delegate(PdmForm form)
                {
                    form.Prepare(1, Away);
                    form.Show();
                    form.Controls.OfType<TableLayoutPanel>().First().Controls.OfType<TextBox>().Last().Text = password;
                    Button ok = (Button)form.AcceptButton, cancel = (Button)form.CancelButton;
                    ok.PerformClick();
                    // Nothing has been pumped yet, so the answer can't have come in.
                    cancel.PerformClick();
                    form.Close();
                    need(password + ", stays while it runs", form.Visible && !ok.Enabled && !cancel.Enabled && form.DialogResult == DialogResult.None);
                    for (int i = 0; i < 100 && !ok.Enabled; i++) Pump(100);
                    if (password == "right") need("then it is done", form.DialogResult == DialogResult.OK);
                    else
                    {
                        need("a refusal is shown", form.Visible && form.Controls.Find("said", true)[0].Text == "The password is wrong.");
                        cancel.PerformClick();
                        need("and Cancel works again", form.DialogResult == DialogResult.Cancel);
                    }
                    return form.DialogResult;
                };
                need(password + ", the caller is told", account.SignIn(new Session { User = "tester" }) == (password == "right"));
            }
            Ui.Forced = null;
        }

        /// <summary>A file that nothing has read can be checked out and in, but not moved on.</summary>
        static void UnreadRule()
        {
            Func<bool, FileStatus> part = delegate(bool unread)
            {
                return new FileStatus(@"C:\PDMLite vault\A.SLDPRT", Object(new
                {
                    in_vault = true, missing = false, workflow = true, held_here = false,
                    transitions = new object[] { new { id = 1, name = "Check", effect = "none" } },
                    file = new { name = "A.SLDPRT", unread = unread, state = "in_work", state_name = "In Work", state_kind = "editable" },
                }));
            };
            Action<string, bool> need = delegate(string what, bool good)
            {
                if (!good) _failures++;
                Console.WriteLine("{0} unread: {1}", good ? "ok  " : "FAIL", what);
            };
            need("change of state is refused, saying why", new[] { "change-state", "step:Check" }.All(action =>
                (part(true).Refusal(action) ?? "").Contains("Open it in SOLIDWORKS and check it in once")));
            need("it can still be checked out", part(true).Refusal("check-out") == null);
            need("a file that has been read moves on", part(false).Refusal("change-state") == null);
        }

        /// <summary>A sign-in window that nobody asked for stays away after Cancel. No window is involved.</summary>
        static void ExportRule()
        {
            Action<string, bool> need = delegate(string what, bool good)
            {
                if (!good) _failures++;
                Console.WriteLine("{0} export: {1}", good ? "ok  " : "FAIL", what);
            };
            need("taken only when still and nothing is unsaved",
                ExportRules.MayTake(true, false) && !ExportRules.MayTake(false, false) && !ExportRules.MayTake(true, true));
            need("not in a hidden SOLIDWORKS, nor behind an open window",
                ExportRules.Suits(true, false) && !ExportRules.Suits(false, false) && !ExportRules.Suits(true, true));
            DateTime now = new DateTime(2026, 1, 1, 12, 0, 0, DateTimeKind.Utc), end = now.AddMinutes(30);
            need("done when all is still clear", ExportRules.Taken(true, true, false, true, now, end, false) == ExportRules.Next.Export);
            need("held while the user is back, has unsaved work or has the file open",
                ExportRules.Taken(true, false, false, true, now, end, false) == ExportRules.Next.Hold &&
                ExportRules.Taken(true, true, true, true, now, end, false) == ExportRules.Next.Hold &&
                ExportRules.Taken(true, true, false, false, now, end, false) == ExportRules.Next.Hold);
            need("let go of after the limit", ExportRules.Taken(true, true, false, true, end.AddSeconds(1), end, true) == ExportRules.Next.LetGo);
            need("given back while the user is at work, where the server can",
                ExportRules.Taken(true, false, false, true, now, end, true) == ExportRules.Next.GiveBack &&
                ExportRules.Taken(true, true, true, true, now, end, true) == ExportRules.Next.GiveBack &&
                ExportRules.Taken(true, true, false, false, now, end, true) == ExportRules.Next.GiveBack &&
                ExportRules.Taken(true, true, false, true, now, end, true) == ExportRules.Next.Export);

            need("nor done behind a window that was opened since",
                ExportRules.Taken(false, true, false, true, now, end, true) == ExportRules.Next.GiveBack &&
                ExportRules.Taken(false, true, false, true, now, end, false) == ExportRules.Next.Hold);

            string file = Path.Combine(_out, "rule.exporting");
            ExportMark mark = new ExportMark(file);
            mark.Clear();
            need("no mark, no stopped job", !mark.There && mark.Left(process => false) == 0);
            need("the first one makes the mark", mark.Make(7, 1234));
            need("another one can't, and leaves it alone", !new ExportMark(file).Make(8, 5678) && File.ReadAllText(file) == "7 1234" &&
                Directory.GetFiles(_out, "rule.exporting*").Length == 1);
            need("a mark of a running SOLIDWORKS is left alone", new ExportMark(file).Left(process => process == 1234) == 0 && mark.There);
            need("a mark left by one that is gone names its job", new ExportMark(file).Left(process => false) == 7 && mark.There);
            mark.Clear();
            need("cleared after an export that came back", !mark.There);
            File.WriteAllText(file, "7");
            need("a mark cut off half written is dropped", mark.Left(process => false) == 0 && !mark.There);

            need("opens drawings and models that were exported", ExportRules.MayOpen("A_R0.PDF") && ExportRules.MayOpen("A.step") && ExportRules.MayOpen("A.dxf"));
            need("opens nothing that could run", !ExportRules.MayOpen("A.exe") && !ExportRules.MayOpen("A.bat") && !ExportRules.MayOpen("A.lnk") &&
                !ExportRules.MayOpen("A.pdf.cmd") && !ExportRules.MayOpen("A"));
        }

        static void OwnAccordRule()
        {
            string file = Path.Combine(_out, "rule.asked");
            OwnAccord rule = new OwnAccord(file);
            rule.SignedIn();
            DateTime now = new DateTime(2026, 1, 1, 12, 0, 0, DateTimeKind.Utc);
            Action<string, bool> need = delegate(string what, bool good)
            {
                if (!good) _failures++;
                Console.WriteLine("{0} own accord: {1}", good ? "ok  " : "FAIL", what);
            };
            need("opens when never cancelled", rule.May(now));
            rule.Cancelled(now);
            need("stays away just after Cancel", !rule.May(now.AddSeconds(31)));
            need("stays away for ten minutes, also after the program is started again", !new OwnAccord(file).May(now.AddMinutes(9.9)));
            need("opens after ten minutes", rule.May(now.AddMinutes(10)));
            rule.SignedIn();
            need("opens once somebody has signed in since", rule.May(now.AddSeconds(31)));
        }

        static double Light(Color c)
        {
            Func<int, double> part = delegate(int v) { double x = v / 255.0; return x <= 0.04045 ? x / 12.92 : Math.Pow((x + 0.055) / 1.055, 2.4); };
            return 0.2126 * part(c.R) + 0.7152 * part(c.G) + 0.0722 * part(c.B);
        }

        static void Contrast(Theme theme)
        {
            Action<string, Color, Color, double> need = delegate(string what, Color fore, Color back, double least)
            {
                double a = Light(fore), b = Light(back), ratio = (Math.Max(a, b) + 0.05) / (Math.Min(a, b) + 0.05);
                bool good = ratio >= least;
                if (!good) _failures++;
                Console.WriteLine("{0} {1} {2}: {3:0.0}:1 (at least {4})", good ? "ok  " : "FAIL", theme.Dark ? "dark" : "light", what, ratio, least);
            };
            need("text", theme.Text, theme.Back, 7);
            need("side notes", theme.Faint, theme.Back, 7);
            need("warnings", theme.Warning, theme.Back, 7);
            need("disabled", theme.Disabled, theme.Back, 4.5);
            need("selected row", theme.SelectedText, theme.Selected, 7);
            need("typed text", theme.Text, theme.Field, 7);
        }

        static void Pump(int milliseconds)
        {
            DateTime end = DateTime.UtcNow.AddMilliseconds(milliseconds);
            do { Application.DoEvents(); Thread.Sleep(20); } while (DateTime.UtcNow < end);
        }

        static void Save(Form form, string name)
        {
            using (Bitmap picture = new Bitmap(form.Width, form.Height, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(picture))
                {
                    IntPtr dc = g.GetHdc();
                    PrintWindow(form.Handle, dc, 2);
                    g.ReleaseHdc(dc);
                    // Parts that are off every screen are never painted, so what is inside is asked for separately.
                    using (Bitmap inside = new Bitmap(form.Width, form.Height, PixelFormat.Format32bppArgb))
                    {
                        form.DrawToBitmap(inside, new Rectangle(0, 0, form.Width, form.Height));
                        Point corner = form.PointToScreen(Point.Empty);
                        Rectangle client = new Rectangle(corner.X - form.Left, corner.Y - form.Top, form.ClientSize.Width, form.ClientSize.Height);
                        g.DrawImage(inside, client, client, GraphicsUnit.Pixel);
                    }
                }
                int edge = Math.Max(0, (form.Width - form.ClientSize.Width) / 2 - 1);
                Rectangle seen = new Rectangle(edge, 0, form.Width - 2 * edge, form.Height - edge);
                using (Bitmap window = picture.Clone(seen, picture.PixelFormat))
                    window.Save(Path.Combine(_out, name + ".png"), ImageFormat.Png);
            }
        }

        /// <summary>Nothing may be cut off: every control with words on it has room for them.</summary>
        static void Room(Control control, string window)
        {
            foreach (Control child in control.Controls)
            {
                if (!child.Visible) continue;
                if ((child is Label && ((Label)child).AutoSize) || child is ThemedButton || child is CheckBox)
                {
                    Rectangle at = control.RectangleToClient(child.RectangleToScreen(child.ClientRectangle));
                    Size wants = child.GetPreferredSize(child.MaximumSize);
                    bool scrolls = control is ScrollableControl && ((ScrollableControl)control).AutoScroll;
                    if (child.Width < wants.Width - 1 || child.Height < wants.Height - 1 || (!scrolls && (at.Right > control.ClientSize.Width + 1 || at.Bottom > control.ClientSize.Height + 1)))
                    {
                        _failures++;
                        Console.WriteLine("FAIL {0}: cut off: {1}", window, child.Text);
                    }
                }
                Room(child, window);
            }
        }

        static Answer Object(object value)
        {
            var json = new System.Web.Script.Serialization.JavaScriptSerializer();
            return new Answer(json.DeserializeObject(json.Serialize(value)));
        }

        static void Draw(Helper helper, bool dark, float scale)
        {
            string tail = "-" + (dark ? "dark" : "light") + "-" + (int)(scale * 100);
            Ui.Forced = scale;
            Dialogs dialogs = new Dialogs(delegate { return dark; }, delegate { return IntPtr.Zero; });
            string next = "";
            dialogs.ShowForm = delegate(PdmForm form)
            {
                form.Prepare(scale, Away);
                form.Show();
                if (next == "check-in-replace") ((CheckBox)form.Controls.Find("replace", true)[0]).Checked = true;
                Pump(1500);
                Save(form, next + tail);
                Room(form, next + tail);
                // The settings are all in sight where the screen is high enough, so there is nothing to scroll.
                foreach (Control c in form.Controls)
                    if (next == "settings" && c is ScrollableControl && ((ScrollableControl)c).VerticalScroll.Visible)
                    {
                        _failures++;
                        Console.WriteLine("FAIL {0}: has a scroll bar", next + tail);
                    }
                form.Hide();
                return DialogResult.Cancel;
            };

            next = "check-in";
            FileQuestion question = new FileQuestion { Title = "Check in", Button = "Check in", AsksComment = true, AsksKeep = true, AsksReplace = true, CanReplace = true,
                Hint = "Parts that are new or changed are ticked, because the files that use them need them in the vault." };
            question.Files = new List<FileChoice>();
            string[] names = { "Workbench frame.SLDASM", "Bracket left.SLDPRT", "Bracket right.SLDPRT", "Leg with a long descriptive name, welded.SLDPRT", "New gusset.SLDPRT" };
            List<FileStatus> statuses = helper.Overview(names.Select(n => @"C:\PDMLite vault\Projects\" + n));
            for (int i = 0; i < names.Length; i++)
                question.Files.Add(new FileChoice { Status = statuses[i], Depth = i == 0 ? 0 : 1, Ticked = i != 2 });
            Comments.Given = new[] { "Hole moved 2 mm", "Material changed to 6082" };
            dialogs.Ask(question);
            next = "check-in-replace";
            List<Answer> about = helper.About(question.Files.Select(f => f.Path), "overwritable");
            for (int i = 0; i < about.Count; i++)
            {
                question.Files[i].Bound = about[i].Text("reason");
                question.Files[i].Replaces = about[i].Has("reason") ? 0 : about[i].Number("version");
            }
            dialogs.Ask(question);
            next = "check-in-outside";
            FileQuestion outside = new FileQuestion { Title = "Check in", Button = "Check in", AsksComment = true, AsksKeep = true, Files = question.Files.Take(2).ToList(),
                Hint = "Parts from outside the vault folder get a copy in it, which is used from then on. The files outside stay as they are." };
            string[] places = { "Will be copied to Hardware\\Bolts & Screws and added to the vault", "The vault has it in Hardware\\Nuts & Washers, and that one will be used",
                "The vault's copy in Hardware\\Bearings gets 6204 from the library, as a new version" };
            string[] parts = { "hex bolt_iso.SLDPRT", "plain washer_iso.SLDPRT", "ball bearing_iso.SLDPRT" };
            statuses = helper.Overview(parts.Select(n => @"C:\Library\" + n));
            for (int i = 0; i < parts.Length; i++)
                outside.Files.Add(new FileChoice { Status = statuses[i], Depth = 1, Ticked = true, Outside = new Outsider { Path = @"C:\Library\" + parts[i], How = Taking.Copy, Note = places[i] } });
            dialogs.Ask(outside);
            next = "check-in-bound";
            dialogs.Ask(new FileQuestion { Title = "Check in", Button = "Check in", AsksComment = true, AsksKeep = true, AsksReplace = true,
                Files = new List<FileChoice> { question.Files[1] },
                Hint = "The latest version can't be replaced, because version 2 of \"Workbench frame.SLDASM\" uses it." });

            next = "check-state";
            FileQuestion check = new FileQuestion { Title = "Check", Button = "Check", AsksComment = true, Files = question.Files,
                Hint = "The files that these use are ticked too, because they go together." };
            check.Fields.Add(new AskField { Variable = "Checked By", Label = "Checked by", Required = true, Value = "tt" });
            check.Fields.Add(new AskField { Variable = "Checked Date", Label = "Checked date", Required = true, IsDate = true, Value = "2026-01-02" });
            dialogs.Ask(check);
            next = "pick-step";
            dialogs.PickStep("Bracket left.SLDPRT is Checked", new[] { "Approve", "Send back" });

            next = "rename";
            dialogs.AskName(new RelocationQuestion(Object(new
            {
                file = new { name = "Bracket left.SLDPRT", folder = "Projects/Bracket" },
                drawing = new { name = "Bracket left.SLDDRW" },
                folders = new[] { "Projects/Bracket", "Projects/Workbench" },
                users = new object[] { new { name = "Workbench frame.SLDASM", state = "released" }, new { name = "Bracket left.SLDDRW", state = "in_work", checkout = new { user = "second" } } },
                drawing_users = new object[0],
            })));
            next = "open-from-vault";
            dialogs.PickFile(helper);
            Browse(dialogs, helper, tail);
            next = "settings";
            dialogs.EditSettings(helper);
            next = "message";
            dialogs.Tell("Bracket left.SLDPRT is checked out by second on LAPTOP, so nothing was done. Ask for it to be checked in first, and then try again.");
            next = "question";
            dialogs.Discard("SOLIDWORKS has changes that aren't saved in: Bracket left.SLDPRT.\n\nGetting the newer version from the vault throws them away. To keep them, cancel, and save each under another name first (File > Save As, saving a copy).\n\nContinue, and lose any changes?", "Discard changes");

            AccountWindows account = new AccountWindows(helper, delegate { return dark; }) { ShowForm = dialogs.ShowForm };
            Session session = new Session { User = "tester", Server = "http://vault.example:7300" };
            foreach (bool signed in new[] { false, true })
                using (ContextMenuStrip menu = new ContextMenuStrip())
                {
                    TrayMenu.Fill(menu, new Theme(dark), new Session { SignedIn = signed, Admin = true, Reachable = true, FullName = "A Tester",
                        Server = session.Server, Folder = @"C:\PDMLite vault" }, delegate { });
                    // The text size the menu has on a monitor at this scale.
                    menu.Font = Ui.Font(scale, false);
                    // Drawn without ever being opened.
                    menu.CreateControl();
                    menu.Size = menu.GetPreferredSize(Size.Empty);
                    menu.PerformLayout();
                    using (Bitmap picture = new Bitmap(menu.Width, menu.Height))
                    {
                        menu.DrawToBitmap(picture, new Rectangle(Point.Empty, menu.Size));
                        picture.Save(Path.Combine(_out, "tray-menu-signed-" + (signed ? "in" : "out") + tail + ".png"), ImageFormat.Png);
                    }
                }
            next = "sign-in";
            account.SignIn(session);
            next = "change-password";
            account.ChangePassword();
            next = "sign-out";
            account.SignOut(session);

            FileNode root = new FileNode(@"C:\PDMLite vault\Projects\Workbench frame.SLDASM");
            foreach (string name in names.Skip(1)) root.Children.Add(new FileNode(@"C:\PDMLite vault\Projects\" + name));
            foreach (string page in new[] { "Data card", "History", "Exports" })
                using (Form host = new Form { FormBorderStyle = FormBorderStyle.None, StartPosition = FormStartPosition.Manual, ShowInTaskbar = false, AutoScaleMode = AutoScaleMode.None })
                {
                    host.Location = Away.Location;
                    host.ClientSize = new Size((int)(380 * scale), (int)(680 * scale));
                    SidePanel panel = new SidePanel(helper, dark, delegate { }) { Dock = DockStyle.Fill };
                    host.Controls.Add(panel);
                    host.Show();
                    panel.ShowFiles(root, new HashSet<string>());
                    Pump(2500);
                    // Each page in turn, ending on the one to be drawn, also after the panel has been at another scale.
                    foreach (string tab in new[] { "Data card", "History", "Where used", "Exports", page })
                    {
                        Press(panel, tab);
                        Pump(100);
                        Apart(panel, tab + tail);
                        foreach (float other in new[] { scale * 1.25f, scale })
                        {
                            Ui.Forced = other;
                            panel.Rescale(other);
                            Pump(100);
                            Apart(panel, tab + tail + " rescaled");
                        }
                    }
                    Pump(300);
                    Save(host, "panel-" + page.Replace(' ', '-').ToLowerInvariant() + tail);
                }
        }

        /// <summary>Goes through the folders of Open from vault the way a person does.</summary>
        static void Browse(Dialogs dialogs, Helper helper, string tail)
        {
            Func<PdmForm, DialogResult> usual = dialogs.ShowForm;
            dialogs.ShowForm = delegate(PdmForm form)
            {
                form.Prepare(Ui.Forced ?? 1, Away);
                form.Show();
                Pump(1500);
                ListView list = form.Controls.OfType<ListView>().First();
                List<Control> parts = form.Controls.OfType<TableLayoutPanel>().First().Controls.Cast<Control>().ToList();
                TextBox text = parts.OfType<TextBox>().First();
                Button up = parts.OfType<Button>().First(b => b.Text == "&Up"), search = parts.OfType<Button>().First(b => b.Text != "&Up");
                Button open = form.Controls.OfType<FlowLayoutPanel>().First().Controls.OfType<Button>().First(b => b.Text == "Open");
                Action<string, string> rows = delegate(string step, string wanted)
                {
                    string got = string.Join("|", list.Items.Cast<ListViewItem>().Select(i => i.Text));
                    if (got == wanted) return;
                    _failures++;
                    Console.WriteLine("FAIL open-from-vault{0}: {1} shows {2}, not {3}", tail, step, got, wanted);
                };
                Action<string> enter = delegate(string name)
                {
                    foreach (ListViewItem item in list.Items) item.Selected = item.Text == name;
                    open.PerformClick();
                    Pump(50);
                };
                rows("the vault", "Projects|Templates|Plan.pdf");
                enter("Projects");
                rows("Projects", "Bracket|Empty|Workbench");
                Save(form, "open-from-vault-in-folder" + tail);
                Room(form, "open-from-vault-in-folder" + tail);
                enter("Empty");
                rows("an empty folder", "");
                up.PerformClick();
                if (list.SelectedItems.Count != 1 || list.SelectedItems[0].Text != "Empty") { _failures++; Console.WriteLine("FAIL going up selects where one came from"); }
                enter("Bracket");
                rows("Bracket", "Bracket left.SLDPRT|Bracket right.SLDPRT");
                text.Text = "bracket";
                search.PerformClick();
                rows("a search", "Bracket left.SLDPRT");
                Save(form, "open-from-vault-found" + tail);
                Room(form, "open-from-vault-found" + tail);
                text.Text = "";
                rows("the folder after a search", "Bracket left.SLDPRT|Bracket right.SLDPRT");
                enter("Bracket right.SLDPRT");
                DialogResult result = form.DialogResult;
                form.Hide();
                return result;
            };
            string picked = dialogs.PickFile(helper);
            dialogs.ShowForm = usual;
            if (picked != "Bracket right.SLDPRT") { _failures++; Console.WriteLine("FAIL open-from-vault{0}: opened {1}", tail, picked); }
        }

        /// <summary>Nothing docked in the panel may lie over something else, such as a page over the row of page names.</summary>
        static void Apart(Control control, string where)
        {
            List<Control> shown = control.Controls.Cast<Control>().Where(c => c.Visible && c.Width > 0 && c.Height > 0).ToList();
            for (int i = 0; i < shown.Count; i++)
                for (int j = i + 1; j < shown.Count; j++)
                    if (shown[i].Bounds.IntersectsWith(shown[j].Bounds))
                    {
                        _failures++;
                        Console.WriteLine("FAIL {0}: {1} lies over {2}", where, shown[i].GetType().Name, shown[j].GetType().Name);
                    }
            foreach (Control child in shown)
                if (!(child is ToolStrip || child is ListView)) Apart(child, where);
        }

        static void Press(Control control, string tab)
        {
            ToolStrip strip = control as ToolStrip;
            if (strip != null)
                foreach (ToolStripItem item in strip.Items)
                    if (item.Text == tab && item.DisplayStyle == ToolStripItemDisplayStyle.Text) item.PerformClick();
            foreach (Control child in control.Controls) Press(child, tab);
        }
    }
}
