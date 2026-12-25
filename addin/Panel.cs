using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>
    /// The panel at the side of SOLIDWORKS: buttons, the open file with everything it uses, and details of the selected
    /// file. It knows nothing of SOLIDWORKS itself, so it can be tried without.
    /// </summary>
    public class SidePanel : UserControl
    {
        readonly Helper _helper;
        /// <summary>Runs a command on files. No files means the open one.</summary>
        readonly Action<string, IList<string>> _run;
        readonly Theme _theme;
        float _scale = 1;
        /// <summary>What depends on the scale, done again when the panel moves to another monitor.</summary>
        readonly List<Action> _sizes = new List<Action>();
        readonly System.Windows.Forms.Timer _watch = new System.Windows.Forms.Timer { Interval = 1000 };
        readonly FileIcons _icons;
        readonly ToolStrip _buttons = new ToolStrip { GripStyle = ToolStripGripStyle.Hidden, Dock = DockStyle.Top, Padding = new Padding(4, 3, 4, 3) };
        readonly ToolStripDropDownButton _state = new ToolStripDropDownButton("State") { ToolTipText = "Change state" };
        readonly ListView _files, _card, _history, _uses, _exports;
        readonly Label _message = new Label { Dock = DockStyle.Bottom, AutoEllipsis = true, UseMnemonic = false, Padding = new Padding(6, 5, 6, 5) };
        readonly Dictionary<string, FileStatus> _statuses = new Dictionary<string, FileStatus>(StringComparer.OrdinalIgnoreCase);
        /// <summary>Branches the user closed, by the path from the top, so they stay closed after a refresh.</summary>
        readonly HashSet<string> _closed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        FileNode _root;
        int _turn, _detailsTurn;
        DateTime _asked;
        string _detailsOf;

        class Row { public FileNode Node; public string Key; }

        public SidePanel(Helper helper, bool dark, Action<string, IList<string>> run)
        {
            _helper = helper;
            _run = run;
            _theme = new Theme(dark);
            AutoScaleMode = AutoScaleMode.None;
            BackColor = _theme.Back;
            ForeColor = _theme.Text;
            _icons = new FileIcons(20);

            AddButton("check-out", "Check out");
            AddButton("check-in", "Check in");
            AddButton("undo-check-out", "Undo check-out");
            AddButton("get-latest", "Get latest version");
            _buttons.Items.Add(new ToolStripSeparator());
            _sizes.Add(delegate { _state.Image = Icons.Command("release", Px(22)); });
            _state.DropDownOpening += delegate { Ui.Guard(delegate { FillStates(_state.DropDownItems); }); };
            _state.DropDownItems.Add("-"); // Otherwise the menu wouldn't open to be filled.
            _buttons.Items.Add(_state);
            _buttons.Items.Add(new ToolStripSeparator());
            AddButton("open", "Open from vault");
            AddButton("show", "Show in File Explorer");
            AddButton("refresh", "Refresh");
            AddButton("settings", "Settings").Alignment = ToolStripItemAlignment.Right;
            _sizes.Add(delegate
            {
                _buttons.ImageScalingSize = new Size(Px(22), Px(22));
                _buttons.Padding = new Padding(Px(4), Px(3), Px(4), Px(3));
                _buttons.Font = _state.DropDown.Font = Font;
                _state.DropDown.ImageScalingSize = new Size(Px(18), Px(18));
            });
            _theme.Apply(_buttons);
            _theme.Apply(_state.DropDown);

            _files = NewList("File", 215, "Version", 58, "State", 78, "Checked out", 90, "Rev", 36, "Part number", 82);
            _files.MultiSelect = true;
            _files.ShowItemToolTips = true;
            _files.SmallImageList = _icons.List;
            _sizes.Add(delegate
            {
                ImageList branches = new ImageList { ImageSize = new Size(Px(18), Px(18)), ColorDepth = ColorDepth.Depth32Bit };
                branches.Images.Add(new Bitmap(Px(18), Px(18)));
                branches.Images.Add(Icons.Branch(true, Px(18), _theme.Faint));
                branches.Images.Add(Icons.Branch(false, Px(18), _theme.Faint));
                ImageList before = _files.StateImageList;
                _files.StateImageList = branches;
                if (before != null) before.Dispose();
                _icons.Give(_files, Px(20));
            });
            _files.SelectedIndexChanged += delegate { Ui.Guard(delegate { SelectionChanged(); }); };
            _files.MouseDown += delegate(object sender, MouseEventArgs e) { Ui.Guard(delegate { FilesMouseDown(sender, e); }); };
            _files.KeyDown += delegate(object sender, KeyEventArgs e) { Ui.Guard(delegate { FilesKeyDown(sender, e); }); };
            // Files are also saved, and changed from File Explorer, without the panel being told.
            _files.MouseEnter += delegate { Ui.Guard(delegate { if (_root != null && DateTime.UtcNow - _asked > TimeSpan.FromSeconds(15)) _run("refresh", null); }); };
            _files.ItemActivate += delegate { Ui.Guard(delegate { _run("open-local", Selected()); }); };
            _files.ContextMenuStrip = NewMenu();

            _card = NewList("Field", 120, "Value", 260);
            _history = NewList("Version", 58, "Date", 118, "By", 70, "Comment", 260);
            _uses = NewList("File", 200, "Version", 58, "Quantity", 62);
            _uses.SmallImageList = _icons.List;
            _exports = NewList("File", 190, "Action", 90, "Rev", 36, "Made", 118);
            ContextMenuStrip made = new ContextMenuStrip();
            _theme.Apply(made);
            made.Items.Add("Open", null, delegate { Ui.Guard(delegate { OpenExport(); }); });
            made.Items.Add("Save a copy...", null, delegate { Ui.Guard(delegate { SaveExport(); }); });
            _exports.ContextMenuStrip = made;
            _exports.ItemActivate += delegate { Ui.Guard(delegate { OpenExport(); }); };
            // Windows can't draw dark tabs, so these buttons stand in for them.
            Control below = Tabs("Data card", _card, "History", _history, "Where used", _uses, "Exports", _exports);

            SplitContainer split = new SplitContainer { Dock = DockStyle.Fill, Orientation = Orientation.Horizontal, BackColor = _theme.Line, SplitterWidth = Px(4) };
            _sizes.Add(delegate { split.SplitterWidth = Px(4); });
            split.Panel1.BackColor = split.Panel2.BackColor = _theme.Back;
            split.Panel1.Controls.Add(_files);
            split.Panel2.Controls.Add(below);
            bool placed = false;
            split.SizeChanged += delegate
            {
                Ui.Guard(delegate
                {
                    if (placed || split.Height < 200) return;
                    split.SplitterDistance = split.Height * 58 / 100;
                    placed = true;
                });
            };
            _sizes.Add(delegate
            {
                _message.Padding = new Padding(Px(6), Px(5), Px(6), Px(5));
                _message.Height = TextRenderer.MeasureText("Ag", Font).Height + Px(10);
            });
            Controls.Add(split);
            Controls.Add(_buttons);
            Controls.Add(_message);
            Say("", false);
            Rescale(Ui.ScaleOf(IntPtr.Zero));
            // Inside SOLIDWORKS no message says that the window went to another monitor, so it is looked at.
            DateTime signedIn = File.GetLastWriteTimeUtc(Helper.SettingsFile);
            _watch.Tick += delegate
            {
                Ui.Guard(delegate
                {
                    CheckScale();
                    // Signed in or out elsewhere: what is shown is asked for again.
                    DateTime now = File.GetLastWriteTimeUtc(Helper.SettingsFile);
                    if (now == signedIn) return;
                    signedIn = now;
                    _run("refresh", new string[0]);
                });
            };
            _watch.Start();
        }

        /// <summary>Lays the panel out for a scale.</summary>
        public void Rescale(float scale)
        {
            _scale = scale;
            SuspendLayout();
            Font = Ui.Font(scale);
            foreach (Action size in _sizes) size();
            ResumeLayout(true);
            Fill();
            _detailsOf = null;
            ShowDetails();
        }

        /// <summary>The name gives way, so that the version, the state and who has it checked out stay in sight.</summary>
        void FitFiles()
        {
            int width = _files.ClientSize.Width;
            Ui.FitColumns(_files, _scale, width);
            if (_files.Columns.Count < 4) return;
            int others = _files.Columns[1].Width + _files.Columns[2].Width + _files.Columns[3].Width;
            _files.Columns[0].Width = Math.Min(_files.Columns[0].Width, Math.Max(width * 38 / 100, width - others));
        }

        void CheckScale()
        {
            if (!IsHandleCreated || IsDisposed) return;
            float scale = Ui.ScaleOf(Handle);
            if (Math.Abs(scale - _scale) > 0.01f) Rescale(scale);
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            Ui.Guard(CheckScale);
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing) _watch.Dispose();
            base.Dispose(disposing);
        }

        int Px(int size) { return (int)Math.Round(size * _scale); }

        ToolStripButton AddButton(string command, string text)
        {
            ToolStripButton button = new ToolStripButton(text) { DisplayStyle = ToolStripItemDisplayStyle.Image, Tag = command, AutoToolTip = true };
            _sizes.Add(delegate { button.Image = Icons.Command(command, Px(22)); });
            button.Click += delegate { Ui.Guard(delegate { Do(command); }); };
            _buttons.Items.Add(button);
            return button;
        }

        ListView NewList(params object[] columns)
        {
            ListView list = new SmoothList { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, MultiSelect = false, HideSelection = false };
            for (int i = 0; i < columns.Length; i += 2) list.Columns.Add((string)columns[i], (int)columns[i + 1]);
            _theme.Apply(list);
            Ui.Native(list, _theme.Dark ? "DarkMode_Explorer" : "Explorer");
            return list;
        }

        Control Tabs(params object[] pages)
        {
            Panel all = new Panel { Dock = DockStyle.Fill };
            // The pages have a box of their own. Windows Forms moves a control that is shown for the first time to the back,
            // where it would be laid out before the row of names and cover it.
            Panel body = new Panel { Dock = DockStyle.Fill };
            EventHandler first = null;
            ToolStrip heads = new ToolStrip { GripStyle = ToolStripGripStyle.Hidden, Dock = DockStyle.Top };
            _theme.Apply(heads);
            ToolStripItem chosen = null;
            Action mark = delegate
            {
                foreach (ToolStripItem item in heads.Items)
                {
                    item.Font = Ui.Font(_scale, item == chosen);
                    item.ForeColor = item == chosen ? _theme.Text : _theme.Faint;
                }
            };
            _sizes.Add(delegate { heads.Font = Font; heads.Padding = new Padding(Px(4), Px(2), Px(4), Px(2)); mark(); });
            for (int i = 0; i < pages.Length; i += 2)
            {
                Control page = (Control)pages[i + 1];
                ToolStripButton head = new ToolStripButton((string)pages[i]) { DisplayStyle = ToolStripItemDisplayStyle.Text };
                EventHandler choose = delegate
                {
                    Ui.Guard(delegate
                    {
                        chosen = head;
                        mark();
                        for (int other = 1; other < pages.Length; other += 2) ((Control)pages[other]).Visible = pages[other] == page;
                    });
                };
                head.Click += choose;
                first = first ?? choose;
                heads.Items.Add(head);
                body.Controls.Add(page);
            }
            all.Controls.Add(body);
            all.Controls.Add(heads);
            first(null, null);
            return all;
        }

        ContextMenuStrip NewMenu()
        {
            ContextMenuStrip menu = new ContextMenuStrip();
            _theme.Apply(menu);
            menu.Opening += delegate(object sender, System.ComponentModel.CancelEventArgs e)
            {
                Ui.Guard(delegate
                {
                    menu.Items.Clear();
                    menu.Font = Font;
                    menu.ImageScalingSize = new Size(Px(18), Px(18));
                    e.Cancel = _files.SelectedItems.Count == 0;
                    if (e.Cancel) return;
                    AddItem(menu.Items, "open-local", "Open", null, true);
                    menu.Items.Add(new ToolStripSeparator());
                    foreach (string action in new[] { "check-out", "check-in", "undo-check-out", "get-latest" })
                        AddItem(menu.Items, action, action == "get-latest" ? "Get latest version" : VaultActions.Sentence(action), action, Possible(action));
                    menu.Items.Add(new ToolStripSeparator());
                    ToolStripMenuItem states = new ToolStripMenuItem("Change state", Icons.Command("release", Px(18)));
                    FillStates(states.DropDownItems);
                    _theme.Apply(states.DropDown);
                    states.DropDown.Font = Font;
                    menu.Items.Add(states);
                    AddItem(menu.Items, "rename", "Rename or move...", "rename", Possible("rename"));
                    menu.Items.Add(new ToolStripSeparator());
                    AddItem(menu.Items, "show", "Show in File Explorer", "show", true);
                });
            };
            return menu;
        }

        void AddItem(ToolStripItemCollection items, string command, string text, string icon, bool enabled)
        {
            ToolStripMenuItem item = new ToolStripMenuItem(text, icon == null ? null : Icons.Command(icon, Px(18))) { Enabled = enabled };
            item.ForeColor = _theme.Text;
            item.Click += delegate { Ui.Guard(delegate { Do(command); }); };
            items.Add(item);
        }

        void FillStates(ToolStripItemCollection items)
        {
            items.Clear();
            foreach (Step step in States())
                AddItem(items, step.Action, step.Name, Array.IndexOf(Icons.Commands, step.Action) >= 0 ? step.Action : "release", true);
            if (items.Count == 0) AddItem(items, "", "No change is possible now", null, false);
        }

        /// <summary>The state changes that every selected file allows.</summary>
        IEnumerable<Step> States()
        {
            FileStatus first = SelectedStatuses().FirstOrDefault();
            return first == null ? new Step[0] : first.Steps.Where(step => Possible(step.Action)).ToArray();
        }

        /// <summary>Whether an action can be done on all selected files. SOLIDWORKS asks this for its own buttons too.</summary>
        public bool Possible(string action)
        {
            List<FileStatus> statuses = SelectedStatuses();
            if (action == "rename" && statuses.Count > 1) return false;
            return statuses.Count > 0 && statuses.All(s => s.Refusal(action) == null);
        }

        List<FileStatus> SelectedStatuses()
        {
            List<FileStatus> found = new List<FileStatus>();
            foreach (string path in Selected())
            {
                FileStatus status;
                if (!_statuses.TryGetValue(path, out status)) return new List<FileStatus>();
                found.Add(status);
            }
            return found;
        }

        /// <summary>The selected files, or the open one if nothing is selected.</summary>
        public IList<string> Selected()
        {
            List<string> paths = _files.SelectedItems.Cast<ListViewItem>().Select(i => ((Row)i.Tag).Node.Path)
                .Distinct(StringComparer.OrdinalIgnoreCase).ToList();
            if (paths.Count == 0 && _root != null) paths.Add(_root.Path);
            return paths;
        }

        void Do(string command) { if (command != "") _run(command, Selected()); }

        void Say(string text, bool warning)
        {
            _message.Text = text;
            _message.ForeColor = warning ? _theme.Warning : _theme.Faint;
        }

        /// <summary>Shows a file and all it uses. The vault is asked in the background, so a slow server never holds up SOLIDWORKS.</summary>
        public void ShowFiles(FileNode root, HashSet<string> unsaved)
        {
            if (root == null || _root == null || !string.Equals(root.Path, _root.Path, StringComparison.OrdinalIgnoreCase)) { _closed.Clear(); _statuses.Clear(); }
            _root = root;
            _asked = DateTime.UtcNow;
            int turn = ++_turn;
            Fill();
            if (root == null) { Say("No saved file open", false); return; }
            Say("Asking the vault...", false);
            List<string> paths = root.PartsFirst().Select(f => f.Path).ToList();
            InBackground(delegate { return _helper.Overview(paths); }, delegate(object answer, string error)
            {
                if (turn != _turn) return;
                if (error != null) { Say(error, true); return; }
                _statuses.Clear();
                foreach (FileStatus status in (List<FileStatus>)answer)
                {
                    status.Unsaved = unsaved.Contains(status.Path);
                    _statuses[status.Path] = status;
                }
                _detailsOf = null;
                Fill();
                Summarise();
            });
        }

        void Summarise()
        {
            List<string> parts = new List<string>();
            Action<int, string> count = delegate(int n, string what) { if (n > 0) parts.Add(n + " " + what); };
            count(_statuses.Values.Count(s => !s.InVault && !s.Missing), "not in vault");
            count(_statuses.Values.Count(s => s.Missing), "missing");
            count(_statuses.Values.Count(s => s.HeldHere), "checked out by you");
            count(_statuses.Values.Count(s => s.Old), "out of date");
            count(_statuses.Values.Count(s => s.Changed && !s.HeldHere), "changed without check-out");
            string files = _statuses.Count == 1 ? "1 file" : _statuses.Count + " files";
            Say(files + (parts.Count == 0 ? ", all up to date" : ": " + string.Join(", ", parts)),
                _statuses.Values.Any(s => s.Missing || s.Old || (s.Changed && !s.HeldHere)));
        }

        void Fill()
        {
            HashSet<string> selected = new HashSet<string>(_files.SelectedItems.Cast<ListViewItem>().Select(i => ((Row)i.Tag).Key));
            int top = _files.TopItem == null ? 0 : _files.TopItem.Index;
            _files.BeginUpdate();
            _files.Items.Clear();
            if (_root != null) Add(_root, 0, "");
            foreach (ListViewItem item in _files.Items) if (selected.Contains(((Row)item.Tag).Key)) item.Selected = true;
            if (_files.Items.Count > 0 && _files.SelectedItems.Count == 0) _files.Items[0].Selected = true;
            FitFiles();
            _files.EndUpdate();
            if (top > 0 && top < _files.Items.Count) _files.TopItem = _files.Items[top];
            SelectionChanged();
        }

        void Add(FileNode node, int depth, string above)
        {
            string key = above + "|" + node.Name;
            FileStatus status;
            bool known = _statuses.TryGetValue(node.Path, out status);
            ListViewItem item = new ListViewItem(node.Name)
            {
                Tag = new Row { Node = node, Key = key },
                IndentCount = depth,
                ImageKey = _icons.For(FileStatus.KindOf(node.Path), known ? status.Badge : ""),
                ToolTipText = node.Path + (known && status.HeldHere ? "\nChecked out by you" : "") +
                    (known && status.Warning != "" ? "\n" + status.Warning : ""),
                StateImageIndex = node.Children.Count == 0 ? 0 : _closed.Contains(key) ? 2 : 1,
            };
            if (known)
            {
                item.SubItems.AddRange(new[] { status.Version, status.State, status.CheckedOutBy, status.Revision, status.PartNumber });
                if (status.Warning != "" && !status.HeldHere) item.ForeColor = _theme.Warning;
            }
            _files.Items.Add(item);
            if (_closed.Contains(key)) return;
            foreach (FileNode child in node.Children) Add(child, depth + 1, key);
        }

        void Toggle(ListViewItem item, bool? open)
        {
            Row row = (Row)item.Tag;
            if (row.Node.Children.Count == 0) return;
            bool isOpen = !_closed.Contains(row.Key);
            if (open == isOpen) return;
            if (isOpen) _closed.Add(row.Key); else _closed.Remove(row.Key);
            Fill();
        }

        void FilesMouseDown(object sender, MouseEventArgs e)
        {
            ListViewHitTestInfo hit = _files.HitTest(e.Location);
            if (hit.Item != null && hit.Location == ListViewHitTestLocations.StateImage) Toggle(hit.Item, null);
        }

        void FilesKeyDown(object sender, KeyEventArgs e)
        {
            if (e.KeyCode == Keys.F5) { Do("refresh"); e.Handled = true; }
            if (_files.FocusedItem == null || (e.KeyCode != Keys.Left && e.KeyCode != Keys.Right)) return;
            Toggle(_files.FocusedItem, e.KeyCode == Keys.Right);
            e.Handled = true;
        }

        void SelectionChanged()
        {
            foreach (ToolStripItem item in _buttons.Items)
            {
                string command = item.Tag as string;
                if (command == "check-out" || command == "check-in" || command == "undo-check-out" || command == "get-latest")
                    item.Enabled = Possible(command);
                if (command == "show") item.Enabled = _root != null;
            }
            _state.Enabled = States().Any();
            ShowDetails();
        }

        void ShowDetails()
        {
            IList<string> selected = Selected();
            FileStatus status;
            string name = selected.Count == 1 && _statuses.TryGetValue(selected[0], out status) && status.InVault ? status.Name : "";
            if (name == _detailsOf) return;
            _detailsOf = name;
            int turn = ++_detailsTurn;
            foreach (ListView list in new[] { _card, _history, _uses, _exports }) list.Items.Clear();
            if (name == "") return;
            InBackground(delegate { return _helper.Run("details", name); }, delegate(object answer, string error)
            {
                if (turn != _detailsTurn) return;
                if (error != null) { Say(error, true); return; }
                FillDetails((Answer)answer);
            });
        }

        void FillDetails(Answer details)
        {
            Answer card = details.Part("card"), fields = card.Part("fields"), released = card.Part("released");
            Action<string, string> line = delegate(string field, string value) { if (value != "") _card.Items.Add(new ListViewItem(new[] { field, value })); };
            line("Part Number", card.Text("part_number"));
            if (card.Is("unread")) line("Not read yet", "Open it in SOLIDWORKS and check it in once");
            foreach (string field in fields.Names()) line(field, fields.Text(field));
            Answer worked = card.Part("worked_out");
            foreach (string field in worked.Names()) line(field, worked.Text(field));
            if (card.Has("released"))
            {
                line("Revision", released.Text("revision"));
                line("Released by", released.Text("user"));
                line("Released", Local(released.Text("at")));
            }
            if (_card.Items.Count == 0) _card.Items.Add(new ListViewItem(new[] { "Nothing filled in", "" }) { ForeColor = _theme.Faint });
            foreach (Answer version in details.List("versions"))
                _history.Items.Add(new ListViewItem(new[] { version.Text("number"), Local(version.Text("at")), version.Text("user"),
                    (version.Text("comment").Replace("\r", "").Replace('\n', ' ') + Replaced(version)).Trim() }));
            foreach (Answer use in details.List("where_used"))
                _uses.Items.Add(new ListViewItem(new[] { use.Text("name"), use.Text("version"), use.Text("quantity") })
                    { ImageKey = _icons.For(FileStatus.KindOf(use.Text("name")), "") });
            if (_uses.Items.Count == 0) _uses.Items.Add(new ListViewItem(new[] { "Not used by anything", "", "" }) { ForeColor = _theme.Faint });
            foreach (Answer export in details.List("exports"))
                _exports.Items.Add(new ListViewItem(new[] { export.Text("name"), export.Text("action_name"), export.Text("revision"),
                    Local(export.Text("at")) }) { Tag = export });
            if (_exports.Items.Count == 0) _exports.Items.Add(new ListViewItem(new[] { "Nothing made from this file", "", "", "" }) { ForeColor = _theme.Faint });
            foreach (ListView list in new[] { _card, _history, _uses, _exports }) Ui.FitColumns(list, _scale);
        }

        /// <summary>Which content a version took the place of, or an empty text.</summary>
        static string Replaced(Answer version)
        {
            List<Answer> before = version.List("overwritten");
            if (before.Count == 0) return "";
            return " (replaced " + (before.Count == 1 ? "the one" : before.Count + " others, the last") + " from " + Local(before[0].Text("at")) + " by " + before[0].Text("user") + ")";
        }

        Answer ChosenExport()
        {
            return _exports.SelectedItems.Count == 0 ? null : _exports.SelectedItems[0].Tag as Answer;
        }

        /// <summary>Fetched to a new folder in Temp, and opened with whatever opens such files.</summary>
        void OpenExport()
        {
            Answer export = ChosenExport();
            if (export == null) return;
            if (!ExportRules.MayOpen(export.Text("name")))
            {
                Say("Files of this kind are not opened from here. Save a copy instead.", false);
                SaveExport();
                return;
            }
            Fetch(export, null, delegate(string path) { System.Diagnostics.Process.Start(path); });
        }

        void SaveExport()
        {
            Answer export = ChosenExport();
            if (export == null) return;
            using (SaveFileDialog ask = new SaveFileDialog { FileName = export.Text("name"), OverwritePrompt = true })
                if (ask.ShowDialog(this) == DialogResult.OK) Fetch(export, ask.FileName, delegate { });
        }

        void Fetch(Answer export, string to, Action<string> then)
        {
            Dictionary<string, object> request = new Dictionary<string, object> { { "file", export.Text("file") }, { "id", export.Number("id") } };
            if (to != null) request["to"] = to;
            InBackground(delegate { return _helper.Send(request, "save-export"); }, delegate(object answer, string error)
            {
                if (error != null) { Say(error, true); return; }
                then(((Answer)answer).Text("path"));
            });
        }

        /// <summary>The vault keeps time in UTC.</summary>
        static string Local(string at)
        {
            DateTime time;
            return DateTime.TryParse(at, System.Globalization.CultureInfo.InvariantCulture,
                System.Globalization.DateTimeStyles.None, out time) ? time.ToString("g") : at;
        }

        void InBackground(Func<object> work, Action<object, string> done)
        {
            IntPtr handle = Handle; // Answers can only come back to a panel that has a window.
            ThreadPool.QueueUserWorkItem(delegate
            {
                object answer = null;
                string error = null;
                try { answer = work(); }
                catch (Exception ex) { error = ex.Message; }
                try { BeginInvoke((Action)delegate { Ui.Guard(delegate { done(answer, error); }); }); }
                catch (InvalidOperationException) { } // The panel closed meanwhile.
            });
        }

        /// <summary>A list that doesn't flicker when it is filled again.</summary>
        class SmoothList : ListView { public SmoothList() { DoubleBuffered = true; } }
    }
}
