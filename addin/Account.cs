// Who is signed in, and the windows for signing in, signing out and changing the password.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>Who is signed in, as `pdm-helper session` says it.</summary>
    public class Session
    {
        public bool SignedIn, Admin, Reachable, ClearCopies = true;
        public string User = "", FullName = "", Server = "", Folder = "";

        public static Session Read(Helper helper)
        {
            Answer answer = helper.Run("session");
            return new Session
            {
                SignedIn = answer.Is("signed_in"), Admin = answer.Is("admin"), Reachable = answer.Is("reachable"),
                ClearCopies = answer.Is("clear_copies"), User = answer.Text("user"), FullName = answer.Text("full_name"),
                Server = answer.Text("server"), Folder = answer.Text("folder"),
            };
        }

        public string Said
        {
            get
            {
                if (Server == "") return "Not set up yet";
                if (!SignedIn) return "Signed out";
                if (!Reachable) return "The server can't be reached";
                return "Signed in as " + (FullName != "" ? FullName : User);
            }
        }

        public bool Same(Session other)
        {
            return other != null && SignedIn == other.SignedIn && Admin == other.Admin && Reachable == other.Reachable &&
                User == other.User && Server == other.Server && Folder == other.Folder;
        }
    }

    /// <summary>
    /// A virus scanner or the search index can read a listed file, and that asks for the sign-in window.
    /// Such a window doesn't come back for a while after Cancel, unless somebody has signed in since.
    /// Kept in a file, so that it also holds after the program has been closed.
    /// </summary>
    public class OwnAccord
    {
        public static readonly TimeSpan Quiet = TimeSpan.FromMinutes(10);
        readonly string _file;

        public OwnAccord(string file) { _file = file; }

        /// <summary>Whether a window that nobody asked for may open.</summary>
        public bool May(DateTime now)
        {
            long cancelled;
            try
            {
                if (!File.Exists(_file) || !long.TryParse(File.ReadAllText(_file), out cancelled)) return true;
            }
            catch (IOException) { return true; }
            catch (UnauthorizedAccessException) { return true; }
            // A clock that was set back must not keep the window away for longer.
            return Math.Abs(now.Ticks - cancelled) >= Quiet.Ticks;
        }

        public void Cancelled(DateTime now)
        {
            try { File.WriteAllText(_file, now.Ticks.ToString()); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }

        public void SignedIn()
        {
            try { File.Delete(_file); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    /// <summary>The menu of the icon by the clock, for how things stand.</summary>
    public static class TrayMenu
    {
        /// <param name="chosen">Told which was chosen.</param>
        public static void Fill(ContextMenuStrip menu, Theme theme, Session session, Action<string> chosen)
        {
            theme.Apply(menu);
            menu.Items.Clear();
            Action<string, string, bool> add = delegate(string name, string text, bool usable)
            {
                ToolStripMenuItem item = new ToolStripMenuItem(text) { Name = name, Enabled = usable };
                item.Click += delegate { Ui.Guard(delegate { chosen(name); }); };
                menu.Items.Add(item);
            };
            add("said", session.Said, false);
            menu.Items.Add(new ToolStripSeparator());
            if (session.SignedIn) add("sign-out", "Sign out...", true);
            else add("sign-in", "Sign in...", true);
            add("open", "Open the vault", session.Folder != "");
            if (session.SignedIn && session.Admin) add("admin", "Administration", true);
            if (session.SignedIn) add("password", "Change password...", true);
            add("settings", "Settings...", true);
            menu.Items.Add(new ToolStripSeparator());
            add("exit", "Exit", true);
        }
    }

    /// <summary>The windows for signing in, signing out and changing the password.</summary>
    public class AccountWindows
    {
        readonly Helper _helper;
        readonly Func<bool> _dark;
        /// <summary>The test replaces this to look at a window without showing it.</summary>
        public Func<PdmForm, DialogResult> ShowForm = delegate(PdmForm form) { return form.ShowDialog(); };

        public AccountWindows(Helper helper, Func<bool> dark)
        {
            _helper = helper;
            _dark = dark;
        }

        /// <summary>True once signed in.</summary>
        public bool SignIn(Session session)
        {
            using (PdmForm form = New("sign-in", "Sign in to PDMLite", 440))
            {
                TextBox username = new TextBox { Text = session.User }, password = new TextBox { UseSystemPasswordChar = true };
                ThemedCheckBox keep = new ThemedCheckBox(form.Theme, "&Keep me signed in") { AutoSize = true };
                Label note = Note(form, "Vault at " + session.Server + ". Without the tick, you are signed out when you sign out of Windows or restart.");
                Button ok = Lay(form, "Sign in", note, "&Username", username, "&Password", password, keep);
                if (username.Text != "") form.Shown += delegate { Ui.Guard(delegate { password.Focus(); }); };
                Dictionary<string, object> request = new Dictionary<string, object>();
                return Working(form, ok, "sign-in", delegate
                {
                    request["username"] = username.Text.Trim();
                    // As typed: a password may start or end with a space.
                    request["password"] = password.Text;
                    request["keep"] = keep.Checked;
                    return request;
                });
            }
        }

        public bool ChangePassword()
        {
            using (PdmForm form = New("password", "Change password", 440))
            {
                TextBox old = new TextBox { UseSystemPasswordChar = true }, fresh = new TextBox { UseSystemPasswordChar = true },
                    again = new TextBox { UseSystemPasswordChar = true };
                Label note = Note(form, "Your other computers are signed out. This one stays signed in.");
                Button ok = Lay(form, "Change password", note, "&Present password", old, "&New password", fresh, "New password &again", again, null);
                return Working(form, ok, "api", delegate
                {
                    if (fresh.Text != again.Text) throw new VaultException("The two new passwords are not the same.");
                    return new Dictionary<string, object>
                    {
                        { "method", "POST" }, { "path", "/me/password" },
                        { "body", new Dictionary<string, object> { { "old", old.Text }, { "new", fresh.Text } } },
                    };
                });
            }
        }

        /// <summary>Asks before signing out, naming what is checked out here. True once signed out.</summary>
        public bool SignOut(Session session)
        {
            Answer asked = _helper.Send(new Dictionary<string, object>(), "sign-out");
            if (asked.Is("signed_out")) return true;
            string[] held = asked.Texts("held");
            using (PdmForm form = New("sign-out", "Sign out of PDMLite", 500))
            {
                string names = string.Join("\n", held.Take(12).ToArray()) + (held.Length > 12 ? "\nand " + (held.Length - 12) + " more" : "");
                Label what = new Label
                {
                    AutoSize = true, UseMnemonic = false,
                    Text = held.Length == 0 ? "Sign out " + session.User + "?" :
                        "These files are checked out to you. They stay on this computer, with everything they use:\n\n" + names,
                };
                ThemedCheckBox clear = new ThemedCheckBox(form.Theme, "&Clear copies from this PC when signing out") { AutoSize = true, Checked = session.ClearCopies };
                Label note = Note(form, "The password does not protect files that are already on this computer's disk: checked-out, changed, new and open files stay.");
                Button ok = Lay(form, "Sign out", what, null, clear, null, note);
                return Working(form, ok, "sign-out", delegate
                {
                    return new Dictionary<string, object> { { "confirmed", true }, { "clear_copies", clear.Checked } };
                });
            }
        }

        PdmForm New(string name, string title, int width)
        {
            PdmForm form = new PdmForm(new Theme(_dark()), name, title, width, 400, 360, 200);
            form.MaximizeBox = false;
            form.ShowInTaskbar = true;
            return form;
        }

        static Label Note(PdmForm form, string text)
        {
            return new Label { Text = text, AutoSize = true, UseMnemonic = false, ForeColor = form.Theme.Faint };
        }

        /// <summary>Rows from top to bottom: a text is the label of what follows, and null is nothing.</summary>
        static Button Lay(PdmForm form, string action, params object[] rows)
        {
            TableLayoutPanel table = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1 };
            table.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            List<Label> wraps = new List<Label>();
            foreach (object row in rows)
            {
                if (row == null) continue;
                Control control = row as Control ?? new Label { Text = (string)row, AutoSize = true };
                if (control is Label) wraps.Add((Label)control);
                TextBox box = control as TextBox;
                if (box != null)
                {
                    form.Theme.Apply(box);
                    box.Anchor = AnchorStyles.Left | AnchorStyles.Right;
                }
                table.Controls.Add(control);
            }
            Label said = new Label { AutoSize = true, UseMnemonic = false, ForeColor = form.Theme.Warning, Name = "said" };
            table.Controls.Add(said);
            wraps.Add(said);
            FlowLayoutPanel buttons = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink,
                FlowDirection = FlowDirection.RightToLeft, WrapContents = false,
            };
            ThemedButton cancel = new ThemedButton(form.Theme, "Cancel") { DialogResult = DialogResult.Cancel, AutoSize = true };
            ThemedButton ok = new ThemedButton(form.Theme, action) { AutoSize = true };
            buttons.Controls.Add(cancel);
            buttons.Controls.Add(ok);
            form.Controls.Add(table);
            form.Controls.Add(buttons);
            form.AcceptButton = ok;
            form.CancelButton = cancel;
            Action wrap = delegate
            {
                Size most = new Size(Math.Max(200, form.ClientSize.Width - form.Padding.Horizontal - Ui.Px(form.S, 8)), 0);
                foreach (Label label in wraps) label.MaximumSize = most;
                foreach (ThemedCheckBox box in table.Controls.OfType<ThemedCheckBox>()) box.MaximumSize = most;
            };
            form.Sizes.Add(delegate(float s)
            {
                buttons.Padding = new Padding(0, Ui.Px(s, 8), 0, 0);
                wrap();
            });
            form.SizeChanged += delegate { Ui.Guard(wrap); };
            form.ContentHeight = delegate
            {
                wrap();
                table.PerformLayout();
                int content = 0;
                foreach (Control control in table.Controls) content = Math.Max(content, control.Bottom + control.Margin.Bottom);
                return content + form.ClientSize.Height - table.Height + Ui.Px(form.S, 4);
            };
            return ok;
        }

        /// <summary>
        /// Shows a window whose button runs a helper command, without the window standing still. It can't be closed until the
        /// answer is there, because the command can't be called back and what came of it would never be seen.
        /// </summary>
        bool Working(PdmForm form, Button ok, string command, Func<Dictionary<string, object>> request)
        {
            Control said = form.Controls.Find("said", true)[0];
            Control cancel = (Control)form.CancelButton;
            bool running = false;
            form.FormClosing += delegate(object sender, FormClosingEventArgs e)
            {
                // Not when Windows or the program is closing.
                if (running && (e.CloseReason == CloseReason.UserClosing || e.CloseReason == CloseReason.None)) e.Cancel = true;
            };
            ok.Click += delegate
            {
                Ui.Guard(delegate
                {
                    Dictionary<string, object> asked;
                    try { asked = request(); }
                    catch (VaultException ex) { Say(form, said, ex.Message); return; }
                    running = true;
                    ok.Enabled = cancel.Enabled = false;
                    Say(form, said, "");
                    IntPtr handle = form.Handle;
                    ThreadPool.QueueUserWorkItem(delegate
                    {
                        string error = null;
                        try { _helper.Send(asked, command); }
                        catch (Exception ex) { error = ex.Message; }
                        try
                        {
                            form.BeginInvoke((Action)delegate
                            {
                                Ui.Guard(delegate
                                {
                                    running = false;
                                    ok.Enabled = cancel.Enabled = true;
                                    if (error == null) form.DialogResult = DialogResult.OK;
                                    else Say(form, said, char.ToUpper(error[0]) + error.Substring(1) + ".");
                                });
                            });
                        }
                        catch (InvalidOperationException) { } // Closed meanwhile.
                    });
                });
            };
            return ShowForm(form) == DialogResult.OK;
        }

        static void Say(PdmForm form, Control said, string text)
        {
            said.Text = text;
            int height = form.ContentHeight();
            if (height > form.ClientSize.Height) form.ClientSize = new Size(form.ClientSize.Width, height);
        }
    }
}
