// The PDM Admin window: the parts of the vault at the left, and the chosen one at the right. It is for administrators;
// others are told so and shown nothing. The server refuses them in any case.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class AdminWindow : PdmForm
    {
        public readonly IAdminClient Client;
        public readonly Make Make;
        /// <summary>The test replaces this to look at a dialog without showing it.</summary>
        public Func<PdmForm, DialogResult> ShowForm;
        /// <summary>Asks for property files. The test replaces it.</summary>
        public Func<string[]> PickFiles;
        /// <summary>Who is signed in, as GET /me gave it.</summary>
        public object Me { get; private set; }

        readonly Panel _nav = new Panel { Dock = DockStyle.Left };
        readonly Panel _host = new Panel { Dock = DockStyle.Fill };
        readonly Panel _line;
        readonly Scroller _notice;
        readonly Label _who;
        readonly List<NavButton> _buttons = new List<NavButton>();
        readonly Dictionary<string, Page> _pages = new Dictionary<string, Page>();
        Page _page;
        bool _loaded;
        /// <summary>Counts the sign-ins looked at, so that a late answer for an earlier one is dropped.</summary>
        int _round;

        public AdminWindow(Theme theme, IAdminClient client) : base(theme, "admin", "PDM Admin", 1150, 720, 760, 480)
        {
            Client = client;
            Make = new Make(theme);
            MinimizeBox = true;
            MaximizeBox = true;
            ShowInTaskbar = true;
            ShowForm = delegate(PdmForm form) { return form.ShowDialog(this); };
            PickFiles = delegate
            {
                using (OpenFileDialog open = new OpenFileDialog
                {
                    Title = "Choose the property files to import", Multiselect = true,
                    Filter = "SOLIDWORKS property files|*.prtprp;*.asmprp;*.drwprp",
                })
                    return open.ShowDialog(this) == DialogResult.OK ? open.FileNames : null;
            };

            _line = Make.Line(DockStyle.Left);
            _notice = new Scroller(theme) { Dock = DockStyle.Fill };
            _who = Make.Note("");
            _who.Dock = DockStyle.Bottom;

            Controls.Add(_host);
            Controls.Add(_notice);
            Controls.Add(_line);
            Controls.Add(_nav);

            AddPage(new UsersPage(this));
            AddPage(new GroupsPage(this));
            AddPage(new VariablesPage(this));
            AddPage(new WorkflowPage(this));
            AddPage(new JobsPage(this));
            AddPage(new HistoryPage(this));
            AddPage(new StatusPage(this));
            _nav.Controls.Add(_who);
            // Docked from the last added, so the first page is added last to be at the top.
            for (int i = _buttons.Count - 1; i >= 0; i--) _nav.Controls.Add(_buttons[i]);

            Sizes.Add(Rescale);
            Waiting("Loading...");
        }

        void AddPage(Page page)
        {
            _pages[page.Title] = page;
            page.Dock = DockStyle.Fill;
            page.Visible = false;
            _host.Controls.Add(page);
            NavButton button = new NavButton(Theme, page.Title) { Dock = DockStyle.Top };
            button.Click += delegate { Ui.Guard(delegate { Open(page.Title); }); };
            _buttons.Add(button);
        }

        void Rescale(float s)
        {
            Padding = Padding.Empty;
            _nav.Width = Ui.Px(s, 160);
            _nav.Padding = new Padding(0, Ui.Px(s, 8), 0, 0);
            _line.Width = Math.Max(1, Ui.Px(s, 1));
            foreach (NavButton button in _buttons) button.Height = Ui.Px(s, 36);
            _who.Padding = new Padding(Ui.Px(s, 12));
            FitWho();
            _notice.S = s;
            _notice.Refit();
            foreach (Page page in _pages.Values) page.Rescale(s);
        }

        void FitWho()
        {
            if (_who.Text == "") { _who.Height = 0; return; }
            int width = Math.Max(1, _nav.Width - _who.Padding.Horizontal);
            _who.Height = TextRenderer.MeasureText(_who.Text, Font, new Size(width, int.MaxValue), TextFormatFlags.WordBreak | TextFormatFlags.TextBoxControl).Height
                + _who.Padding.Vertical + 2;
        }

        /// <summary>Words in place of the pages, with a button to try again if that can help.</summary>
        void Waiting(string heading, string more = "", bool again = false)
        {
            _nav.Visible = _line.Visible = _host.Visible = false;
            _notice.Visible = true;
            _notice.Content.Empty();
            _notice.Content.Add(Make.Heading(heading), 0, 520);
            if (more != "") _notice.Content.Add(Make.Text(more), 8, 520);
            if (again) _notice.Content.Add(Make.Button("Try again", delegate { Go(Reload); }), 16);
            _notice.S = S;
            _notice.Refit();
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            Ui.Guard(delegate { if (!_loaded) Go(Reload); });
        }

        /// <summary>Looks who is signed in, and shows the pages to an administrator. Also for after signing in or out.</summary>
        public async Task Reload()
        {
            _loaded = true;
            int round = ++_round;
            Me = null;
            foreach (Page page in _pages.Values) page.Forget();
            Waiting("Loading...");
            object me;
            try { me = await Client.Send("GET", "/me", null); }
            catch (AdminError e)
            {
                if (round != _round) return;
                if (e.Older) Older();
                else if (e.SignedOut || e.Status == 401) Waiting("You are not signed in", "Sign in from the PDMLite icon by the clock, then try again.", true);
                else if (e.Status == 0) Waiting("The server can't be reached", Sentence(Plain(e.Message)) + " Check that the server is on and that this computer is connected to it.", true);
                else Waiting("PDM Admin can't start", Sentence(e.Message), true);
                return;
            }
            if (round != _round) return;
            if (Json.Int(me, "api") < 2) { Older(); return; }
            if (!Json.Is(me, "admin"))
            {
                Waiting("You are not an administrator", Json.Text(me, "user") + " can't change users, groups, variables or the workflow. " +
                    "Ask an administrator, or sign in as one from the PDMLite icon by the clock.", true);
                return;
            }
            Me = me;
            _who.Text = "Signed in as " + Json.Text(me, "user");
            _notice.Visible = false;
            _nav.Visible = _line.Visible = _host.Visible = true;
            FitWho();
            Open(_page == null ? "Users" : _page.Title);
        }

        void Older()
        {
            Waiting("The server is older", "It has no users, groups or variables to manage. Upgrade the server, then try again.", true);
        }

        /// <summary>Without what the network library adds, which says nothing to whoever reads it.</summary>
        static string Plain(string message)
        {
            const string away = "can't be reached";
            int at = message.IndexOf(away + ":", StringComparison.Ordinal);
            return at < 0 ? message : message.Substring(0, at + away.Length);
        }

        /// <summary>The server's words as a sentence. Names at the start are left as they are.</summary>
        public static string Sentence(string message)
        {
            message = (message ?? "").Trim();
            if (message == "") return "";
            foreach (string start in new[] { "there ", "the ", "a ", "an ", "that ", "from ", "two ", "someone ", "this " })
                if (message.StartsWith(start, StringComparison.Ordinal)) message = char.ToUpperInvariant(message[0]) + message.Substring(1);
            return message.EndsWith(".") || message.EndsWith("?") ? message : message + ".";
        }

        public void Open(string title)
        {
            Page page = _pages[title];
            if (_page != null && _page != page) _page.Visible = false;
            _page = page;
            page.Visible = true;
            foreach (NavButton button in _buttons) button.Chosen = button.Text == title;
            page.Rescale(S);
            // What is being typed is not to be replaced by what the server has.
            if (!page.Dirty) Go(page.Load);
        }

        public Page Current { get { return _page; } }

        public bool HasUnsavedChanges
        {
            get
            {
                foreach (Page page in _pages.Values)
                    if (page.Dirty) return true;
                return false;
            }
        }

        /// <summary>Runs something that asks the server. What goes wrong is said on the page, or in our own words.</summary>
        public async void Go(Func<Task> work)
        {
            try { await work(); }
            catch (AdminError e)
            {
                Ui.Guard(delegate
                {
                    if (e.SignedOut || e.Status == 401) Waiting("Your sign-in has ended", "Sign in from the PDMLite icon by the clock, then try again. What was typed and not saved is lost then.", true);
                    else if (_page != null && Me != null) _page.Say(Sentence(e.Message), true);
                    else Waiting("PDM Admin can't start", Sentence(e.Message), true);
                });
            }
            catch (Exception e) { Ui.Report(e); }
        }

        /// <summary>A question with a button that says what it does, and Cancel.</summary>
        public bool Confirm(string question, string action)
        {
            return Dialog("confirm", "PDM Admin", action, delegate(Stack content) { content.Add(Make.Text(question), 0); }, null);
        }

        /// <summary>
        /// A small window over this one. It stays open while check says what is wrong. Its boxes are gone when this returns,
        /// so check is also where to take what was typed.
        /// </summary>
        public bool Dialog(string name, string title, string action, Action<Stack> fill, Func<string> check, int width = 440)
        {
            using (PdmForm form = new PdmForm(Theme, "admin-" + name, title, width, 200, 360, 140) { Near = IsHandleCreated ? Handle : IntPtr.Zero })
            {
                form.MaximizeBox = false;
                Scroller body = new Scroller(Theme) { Dock = DockStyle.Fill };
                body.Content.Inside = 4;
                fill(body.Content);
                Label wrong = Make.Text("");
                wrong.ForeColor = Theme.Warning;
                body.Content.Add(wrong, 8);
                Flow buttons = new Flow { Dock = DockStyle.Bottom, ToTheRight = true };
                ThemedButton ok = buttons.Add(new ThemedButton(Theme, action));
                // A window that only shows something has one button, which closes it.
                ThemedButton cancel = action == "Close" ? ok : buttons.Add(new ThemedButton(Theme, "Cancel") { DialogResult = DialogResult.Cancel });
                ok.Click += delegate
                {
                    Ui.Guard(delegate
                    {
                        string problem = check == null ? null : check();
                        if (problem == null) form.DialogResult = DialogResult.OK;
                        else
                        {
                            wrong.Text = problem;
                            body.Refit();
                        }
                    });
                };
                form.Controls.Add(body);
                form.Controls.Add(buttons);
                form.AcceptButton = ok;
                form.CancelButton = cancel;
                Action fit = delegate
                {
                    body.S = form.S;
                    buttons.Height = buttons.Arrange(Math.Max(1, form.ClientSize.Width - form.Padding.Horizontal), form.S) + Ui.Px(form.S, 4);
                    body.Refit();
                };
                form.Sizes.Add(delegate { fit(); });
                form.ContentHeight = delegate
                {
                    fit();
                    // Room is left for what is wrong to be said.
                    return body.Content.Height + buttons.Height + form.Padding.Vertical + Ui.Px(form.S, 40);
                };
                return ShowForm(form) == DialogResult.OK;
            }
        }
    }

    /// <summary>One part of the vault in the list at the left.</summary>
    class NavButton : Button
    {
        readonly Theme _theme;
        bool _chosen, _over;

        public NavButton(Theme theme, string text)
        {
            _theme = theme;
            Text = text;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }

        public bool Chosen
        {
            get { return _chosen; }
            set { _chosen = value; Invalidate(); }
        }

        protected override void OnMouseEnter(EventArgs e) { _over = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { _over = false; Invalidate(); base.OnMouseLeave(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Ui.Guard(delegate
            {
                Rectangle all = ClientRectangle;
                using (Brush back = new SolidBrush(_chosen ? _theme.Selected : _over ? _theme.Hover : _theme.Back)) e.Graphics.FillRectangle(back, all);
                if (_chosen) using (Brush mark = new SolidBrush(_theme.Accent)) e.Graphics.FillRectangle(mark, 0, 0, all.Height / 9, all.Height);
                Rectangle room = Rectangle.FromLTRB(all.Height / 3, all.Top, all.Right, all.Bottom);
                TextRenderer.DrawText(e.Graphics, Text, Font, room, _chosen ? _theme.SelectedText : _theme.Text,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis);
                if (Focused && ShowFocusCues) ControlPaint.DrawFocusRectangle(e.Graphics, Rectangle.Inflate(all, -3, -3), _theme.Text, _theme.Back);
            });
        }
    }
}
