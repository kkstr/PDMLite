using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Windows.Forms;
using Microsoft.Win32;

namespace PdmLite
{
    /// <summary>The dialogs.</summary>
    /// <summary>The last ten comments typed on this PC, to use again.</summary>
    static class Comments
    {
        const string Value = "Comments";

        /// <summary>Comments to show instead of the stored ones, for drawing the window without the registry.</summary>
        public static string[] Given = null;

        public static List<string> Earlier()
        {
            if (Given != null) return new List<string>(Given);
            List<string> found = new List<string>();
            if (Ui.Store == null) return found;
            using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Ui.Store))
            {
                string[] kept = key == null ? null : key.GetValue(Value) as string[];
                if (kept != null) found.AddRange(kept);
            }
            return found;
        }

        public static void Used(string comment)
        {
            if (comment == "" || Ui.Store == null) return;
            List<string> kept = Earlier();
            kept.Remove(comment);
            kept.Insert(0, comment);
            using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Ui.Store))
                key.SetValue(Value, kept.GetRange(0, Math.Min(10, kept.Count)).ToArray(), RegistryValueKind.MultiString);
        }
    }

    public class Dialogs : IUser
    {
        const string Title = "PDMLite";
        readonly Func<bool> _dark;
        readonly Func<IntPtr> _near;

        public Dialogs() : this(delegate { return Ui.WindowsIsDark; }, delegate { return IntPtr.Zero; }) { }

        /// <param name="dark">Whether the windows around these are dark.</param>
        /// <param name="near">The window they belong to, or zero.</param>
        public Dialogs(Func<bool> dark, Func<IntPtr> near)
        {
            _dark = dark;
            _near = near;
        }

        public void Tell(string message) { Message(message, null, false); }

        public bool Confirm(string question) { return Message(question, "OK", false); }

        public bool Discard(string question, string action) { return Message(question, action, true); }

        /// <param name="action">What the button says in a question, or null to only tell.</param>
        /// <param name="loses">Whether work is thrown away by going on. Enter then cancels.</param>
        bool Message(string message, string action, bool loses)
        {
            bool asks = action != null;
            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("message", Title, 500, 220, 350, 150))
            {
                form.MaximizeBox = false;
                Label text = new Label { Text = message, AutoSize = true, UseMnemonic = false };
                Panel room = new Panel { Dock = DockStyle.Fill, AutoScroll = true };
                room.Controls.Add(text);
                form.Controls.Add(room);
                Button ok = AddButtons(form, action ?? "OK", asks);
                form.AcceptButton = loses ? form.CancelButton : ok;
                // The first button to get the focus is the one that Enter presses.
                if (loses) form.Shown += delegate { Ui.Guard(delegate { ((Button)form.CancelButton).Focus(); }); };
                if (!asks) form.CancelButton = ok;
                Action wrap = delegate { text.MaximumSize = new Size(Math.Max(100, room.ClientSize.Width - SystemInformation.VerticalScrollBarWidth), 0); };
                room.SizeChanged += delegate { Ui.Guard(delegate { wrap(); }); };
                form.Sizes.Add(delegate { wrap(); });
                form.ContentHeight = delegate
                {
                    wrap();
                    int rest = form.ClientSize.Height - room.Height;
                    return Math.Max(Ui.Px(form.S, 120), text.GetPreferredSize(text.MaximumSize).Height + rest + Ui.Px(form.S, 16));
                };
                return ShowForm(form) == DialogResult.OK;
            }
        }

        public bool Ask(FileQuestion question)
        {
            bool many = question.Files.Count > 1;
            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("files", question.Title + (many ? "" : " " + question.Files[0].Status.Name),
                900, question.AsksComment ? 520 : 400, 500, question.AsksComment ? 420 : 290))
            {
                FileIcons icons = new FileIcons(18);
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, CheckBoxes = true, SmallImageList = icons.List };
                foreach (string column in new[] { "File", "Version", "State", "Note" }) list.Columns.Add(column);
                list.ShowItemToolTips = true;
                form.Controls.Add(list);
                form.Theme.Apply(list);
                Ui.Native(list, form.Theme.Dark ? "DarkMode_Explorer" : "Explorer");

                TextBox comment = new TextBox { Multiline = true, Dock = DockStyle.Fill, AcceptsReturn = true };
                form.Theme.Apply(comment);
                Ui.Native(comment, form.Theme.Dark ? "DarkMode_Explorer" : "Explorer");
                Ui.ScrollWhenNeeded(comment, delegate { return comment.TextLength > 0 ? comment.GetLineFromCharIndex(comment.TextLength) + 1 : 1; });
                CheckBox keep = new ThemedCheckBox(form.Theme, "&Keep checked out") { Dock = DockStyle.Bottom, AutoSize = true };
                CheckBox replace = new ThemedCheckBox(form.Theme, "&Replace the latest version" + (many ? " where possible" : "")) { Name = "replace", Dock = DockStyle.Bottom, AutoSize = true, Enabled = question.CanReplace };
                Panel below = null;
                if (question.AsksComment)
                {
                    below = new Panel { Dock = DockStyle.Bottom };
                    below.Controls.Add(comment);
                    List<string> earlier = Comments.Earlier();
                    if (earlier.Count > 0)
                    {
                        ComboBox again = new ComboBox { Dock = DockStyle.Top, DropDownStyle = ComboBoxStyle.DropDownList };
                        again.Items.Add("Use an earlier comment...");
                        foreach (string text in earlier) again.Items.Add(text.Replace("\r", "").Replace('\n', ' '));
                        again.SelectedIndex = 0;
                        form.Theme.Apply(again);
                        again.SelectedIndexChanged += delegate { Ui.Guard(delegate { if (again.SelectedIndex > 0) comment.Text = earlier[again.SelectedIndex - 1]; }); };
                        below.Controls.Add(again);
                    }
                    below.Controls.Add(new Label { Text = question.CommentRequired ? "&Comment (say why)" : "&Comment (can be left blank)", Dock = DockStyle.Top, AutoSize = true });
                    if (question.AsksKeep) below.Controls.Add(keep);
                    if (question.AsksReplace) below.Controls.Add(replace);
                    form.Controls.Add(below);
                    form.Shown += delegate { Ui.Guard(delegate { comment.Focus(); }); };
                }
                Label hint = null;
                if (question.Hint != "")
                {
                    hint = new Label { Text = question.Hint, Dock = DockStyle.Top, AutoSize = true, UseMnemonic = false };
                    form.Controls.Add(hint);
                }
                // What a change of state asks, above the comment.
                TableLayoutPanel asks = new TableLayoutPanel { Dock = DockStyle.Top, ColumnCount = 2, AutoSize = true };
                List<TextBox> boxes = new List<TextBox>();
                Label said = new Label { Dock = DockStyle.Bottom, AutoSize = true, UseMnemonic = false, ForeColor = form.Theme.Warning };
                if (question.Fields.Count > 0)
                {
                    asks.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                    asks.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                    foreach (AskField field in question.Fields)
                    {
                        DateTime day;
                        TextBox box = new TextBox { Name = field.Variable, Text = field.IsDate && DateTime.TryParse(field.Value, out day) ? day.ToString("d") : field.Value };
                        form.Theme.Apply(box);
                        boxes.Add(box);
                        asks.Controls.Add(new Label { Text = field.Label, AutoSize = true, Anchor = AnchorStyles.Left, UseMnemonic = false });
                        asks.Controls.Add(box);
                    }
                    below.Controls.Add(asks);
                }
                if (below != null) below.Controls.Add(said);
                Button ok = AddButtons(form, question.Button, true);
                // Reads the boxes, and says what is missing.
                Func<string> read = delegate
                {
                    for (int i = 0; i < boxes.Count; i++)
                    {
                        AskField field = question.Fields[i];
                        string text = boxes[i].Text.Trim();
                        if (field.Required && text == "") return "Fill in " + field.Label + ".";
                        DateTime day = DateTime.MinValue;
                        if (field.IsDate && text != "" && !DateTime.TryParse(text, out day))
                            return field.Label + " is a date, such as " + DateTime.Today.ToString("d") + ".";
                        field.Value = field.IsDate && text != "" ? day.ToString("yyyy-MM-dd") : text;
                    }
                    return question.CommentRequired && comment.Text.Trim() == "" ? "Say why in the comment." : "";
                };
                form.FormClosing += delegate(object sender, FormClosingEventArgs e)
                {
                    Ui.Guard(delegate
                    {
                        if (form.DialogResult != DialogResult.OK) return;
                        said.Text = read();
                        e.Cancel = said.Text != "";
                    });
                };
                bool filling = true;
                float scale = 1;
                Action count = delegate
                {
                    if (filling) return;
                    int ticked = 0;
                    // While the list is being made, not every item is there yet.
                    foreach (ListViewItem item in list.Items) if (item != null && item.Checked) ticked++;
                    ok.Enabled = ticked > 0;
                    ok.Text = question.Button + (many ? " (" + ticked + ")" : "");
                };
                Action wrap = delegate
                {
                    if (hint != null) hint.MaximumSize = new Size(Math.Max(200, form.ClientSize.Width - form.Padding.Horizontal), 0);
                };
                form.Sizes.Add(delegate(float s)
                {
                    scale = s;
                    wrap();
                    if (hint != null) hint.Padding = new Padding(0, 0, 0, Ui.Px(s, 8));
                    foreach (TextBox box in boxes) box.Width = Ui.Px(s, 160);
                    if (below != null) { below.Height = Ui.Px(s, 185 + 34 * boxes.Count + (question.AsksReplace ? 24 : 0)); below.Padding = new Padding(0, Ui.Px(s, 8), 0, 0); }
                    icons.Give(list, Ui.Px(s, 20));
                    Ui.StateImages(list, Icons.CheckBoxes(Ui.Px(s, 18), form.Theme));
                    bool[] ticks = new bool[question.Files.Count];
                    for (int i = 0; i < ticks.Length; i++) ticks[i] = list.Items.Count > i ? list.Items[i].Checked : question.Files[i].Ticked;
                    filling = true;
                    list.Items.Clear();
                    for (int i = 0; i < question.Files.Count; i++)
                    {
                        FileChoice file = question.Files[i];
                        list.Items.Add(new ListViewItem(new[] { file.Status.Name, file.Outside == null ? file.Status.Version : "-", file.Outside == null ? file.Status.State : "Outside the vault",
                            NoteOn(file, replace.Checked) })
                            { IndentCount = file.Depth, ImageKey = icons.For(file.Status.Kind, file.Status.Badge), ToolTipText = file.Path });
                        list.Items[i].Checked = ticks[i];
                    }
                    filling = false;
                    count();
                    Ui.FitColumns(list, s);
                });
                form.SizeChanged += delegate { Ui.Guard(delegate { wrap(); }); };
                replace.CheckedChanged += delegate
                {
                    Ui.Guard(delegate
                    {
                        for (int i = 0; i < list.Items.Count; i++) list.Items[i].SubItems[3].Text = NoteOn(question.Files[i], replace.Checked);
                        Ui.FitColumns(list, scale);
                    });
                };
                list.ItemChecked += delegate { Ui.Guard(delegate { count(); }); };
                if (ShowForm(form) != DialogResult.OK) return false;
                read();
                for (int i = 0; i < question.Files.Count; i++) question.Files[i].Ticked = list.Items[i].Checked;
                question.Comment = comment.Text.Trim();
                Comments.Used(question.Comment);
                question.KeepCheckedOut = keep.Checked;
                question.Replace = question.CanReplace && replace.Checked;
                return true;
            }
        }

        /// <summary>What the list says about a file, and what becomes of it if latest versions are to be replaced.</summary>
        static string NoteOn(FileChoice file, bool replace)
        {
            if (file.Outside != null) return file.Outside.Note;
            if (!file.Status.InVault) return "Will be added to the vault";
            if (!replace) return file.Status.Warning;
            return file.Replaces > 0 ? "Replaces version " + file.Replaces : "New version, because " + file.Bound;
        }

        public bool AskName(RelocationQuestion question)
        {
            string type = Path.GetExtension(question.FileName);
            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("rename", "Rename or move " + question.FileName, 660, 520, 500, 400))
            {
                TextBox name = new TextBox { Text = Path.GetFileNameWithoutExtension(question.FileName), Anchor = AnchorStyles.Left | AnchorStyles.Right };
                ComboBox folder = new ComboBox { Text = question.OldFolder, Anchor = AnchorStyles.Left | AnchorStyles.Right };
                foreach (string known in question.Folders) if (known != "") folder.Items.Add(known);
                form.Theme.Apply(name);
                form.Theme.Apply(folder);
                CheckBox drawing = new ThemedCheckBox(form.Theme, "Do the same with its &drawing, " + question.Drawing) { Checked = question.WithDrawing, AutoSize = true };
                Label about = new Label { AutoSize = true, UseMnemonic = false };
                FileIcons icons = new FileIcons(18);
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, SmallImageList = icons.List };
                foreach (string column in new[] { "File", "State", "Note" }) list.Columns.Add(column);
                form.Theme.Apply(list);
                Ui.Native(list, form.Theme.Dark ? "DarkMode_Explorer" : "Explorer");

                TableLayoutPanel rows = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 3 };
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                rows.Controls.Add(new Label { Text = "&Name", AutoSize = true, Anchor = AnchorStyles.Left }, 0, 0);
                rows.Controls.Add(name, 1, 0);
                rows.Controls.Add(new Label { Text = type, AutoSize = true, Anchor = AnchorStyles.Left }, 2, 0);
                rows.Controls.Add(new Label { Text = "&Folder", AutoSize = true, Anchor = AnchorStyles.Left }, 0, 1);
                rows.Controls.Add(folder, 1, 1);
                if (question.Drawing != "") { rows.Controls.Add(drawing, 1, 2); rows.SetColumnSpan(drawing, 2); }
                rows.Controls.Add(about, 0, 3);
                rows.SetColumnSpan(about, 3);
                rows.Controls.Add(list, 0, 4);
                rows.SetColumnSpan(list, 3);
                for (int i = 0; i < 4; i++) rows.RowStyles.Add(new RowStyle(SizeType.AutoSize));
                rows.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
                form.Controls.Add(rows);
                Button ok = AddButtons(form, "Rename or move", true);

                Action wrap = delegate
                {
                    Size most = new Size(Math.Max(200, form.ClientSize.Width - form.Padding.Horizontal - about.Margin.Horizontal), 0);
                    about.MaximumSize = drawing.MaximumSize = most;
                };
                float scale = 1;
                Action update = delegate
                {
                    question.NewName = name.Text.Trim() + type;
                    question.Folder = folder.Text.Trim();
                    question.WithDrawing = drawing.Checked && question.Drawing != "";
                    ok.Enabled = name.Text.Trim() != "" && question.Moves().Count > 0;
                    List<Answer> users = question.Users();
                    about.Text = !ok.Enabled ? "Type a new name, or pick or type another folder." : users.Count == 0 ? "No other file has to change." :
                        "These use it, so they get a new version with the new path. Their state and revision stay the same. Files that are open are closed and opened again.";
                    list.Items.Clear();
                    foreach (Answer user in users)
                        list.Items.Add(new ListViewItem(new[] { user.Text("name"), FileStatus.NameOfState(user),
                            user.Has("checkout") ? "Checked out, check it in first" : user.Is("deleted") ? "Deleted" : "" })
                            { ImageKey = icons.For(FileStatus.KindOf(user.Text("name")), "") });
                    Ui.FitColumns(list, scale);
                };
                form.Sizes.Add(delegate(float s)
                {
                    scale = s;
                    name.Margin = folder.Margin = about.Margin = drawing.Margin = new Padding(Ui.Px(s, 4), Ui.Px(s, 5), Ui.Px(s, 4), Ui.Px(s, 5));
                    wrap();
                    icons.Give(list, Ui.Px(s, 20));
                    update();
                });
                form.SizeChanged += delegate { Ui.Guard(delegate { wrap(); }); };
                name.TextChanged += delegate { Ui.Guard(delegate { update(); }); };
                folder.TextChanged += delegate { Ui.Guard(delegate { update(); }); };
                drawing.CheckedChanged += delegate { Ui.Guard(delegate { update(); }); };
                form.AcceptButton = ok;
                form.Shown += delegate { Ui.Guard(delegate { name.Focus(); name.SelectAll(); }); };
                return ShowForm(form) == DialogResult.OK;
            }
        }

        /// <summary>The test replaces this to look at a dialog without showing it.</summary>
        public Func<PdmForm, DialogResult> ShowForm = delegate(PdmForm form)
        {
            return form.Near == IntPtr.Zero ? form.ShowDialog() : form.ShowDialog(new Ui.Window(form.Near));
        };

        public string PickStep(string about, IList<string> names)
        {
            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("step", "Change state", 420, 300, 320, 200))
            {
                string picked = null;
                FlowLayoutPanel list = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, WrapContents = false, AutoScroll = true };
                Label what = new Label { Text = about, AutoSize = true, UseMnemonic = false };
                list.Controls.Add(what);
                List<ThemedButton> buttons = new List<ThemedButton>();
                foreach (string name in names)
                {
                    ThemedButton button = new ThemedButton(form.Theme, name) { AutoSize = true };
                    string chosen = name;
                    button.Click += delegate { Ui.Guard(delegate { picked = chosen; form.DialogResult = DialogResult.OK; }); };
                    buttons.Add(button);
                    list.Controls.Add(button);
                }
                ThemedButton cancel = new ThemedButton(form.Theme, "Cancel") { DialogResult = DialogResult.Cancel, AutoSize = true };
                list.Controls.Add(cancel);
                form.Controls.Add(list);
                form.CancelButton = cancel;
                form.Sizes.Add(delegate(float s)
                {
                    what.MaximumSize = new Size(Ui.Px(s, 380), 0);
                    foreach (ThemedButton button in buttons) button.MinimumSize = new Size(Ui.Px(s, 220), 0);
                    cancel.Margin = new Padding(3, Ui.Px(s, 12), 3, 3);
                });
                form.ContentHeight = delegate
                {
                    list.PerformLayout();
                    return cancel.Bottom + cancel.Margin.Bottom + form.ClientSize.Height - list.Height + Ui.Px(form.S, 4);
                };
                return ShowForm(form) == DialogResult.OK ? picked : null;
            }
        }

        /// <summary>The folder that Open from vault showed last, so that the next file is close by.</summary>
        string _openedIn = "";

        public string PickFile(Helper helper)
        {
            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("open", "Open from vault", 750, 520, 460, 330))
            {
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, MultiSelect = false, HideSelection = false };
                FileIcons icons = new FileIcons(18);
                list.SmallImageList = icons.List;
                form.Theme.Apply(list);
                Ui.Native(list, form.Theme.Dark ? "DarkMode_Explorer" : "Explorer");
                TextBox text = new TextBox { Anchor = AnchorStyles.Left | AnchorStyles.Right };
                form.Theme.Apply(text);
                ThemedButton search = new ThemedButton(form.Theme, "&Search all") { AutoSize = true };
                ThemedButton up = new ThemedButton(form.Theme, "&Up") { AutoSize = true, Anchor = AnchorStyles.Left | AnchorStyles.Right };
                Label where = new Label { AutoSize = false, AutoEllipsis = true, UseMnemonic = false, TextAlign = ContentAlignment.MiddleLeft,
                    Anchor = AnchorStyles.Left | AnchorStyles.Right };
                TableLayoutPanel top = new TableLayoutPanel { Dock = DockStyle.Top, ColumnCount = 2, RowCount = 2, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink };
                top.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
                top.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                top.Controls.Add(text, 0, 0);
                top.Controls.Add(search, 1, 0);
                top.Controls.Add(where, 0, 1);
                top.Controls.Add(up, 1, 1);
                form.Controls.Add(list);
                form.Controls.Add(top);
                Button open = AddButtons(form, "Open", true);
                // On a folder it goes in, so the button doesn't close the window by itself.
                open.DialogResult = DialogResult.None;

                float scale = 1;
                List<Answer> all = new List<Answer>(), found = null; // Found is null while looking through the folders.
                List<string> folders = new List<string>();
                string chosen = null;
                // Goes to the folder, with the row of that name selected: where one came from, when going up.
                Action<string> show = delegate(string select)
                {
                    list.BeginUpdate();
                    list.Items.Clear();
                    list.Columns.Clear();
                    foreach (string column in found == null ? new[] { "Name", "Part number", "State" } : new[] { "Name", "Part number", "State", "Folder" })
                        list.Columns.Add(column);
                    if (found == null)
                        foreach (string folder in VaultFolders.Below(_openedIn, folders))
                            list.Items.Add(new ListViewItem(new[] { VaultFolders.NameOf(folder), "", "" }) { Tag = folder, ImageKey = icons.For("folder", "") });
                    foreach (Answer file in found ?? all)
                    {
                        string folder = VaultFolders.Clean(file.Text("folder"));
                        if (found == null && !VaultFolders.Same(folder, _openedIn)) continue;
                        string[] cells = { file.Text("name"), file.Text("part_number"), FileStatus.NameOfState(file), folder };
                        if (found == null) Array.Resize(ref cells, 3);
                        list.Items.Add(new ListViewItem(cells) { ImageKey = icons.For(FileStatus.KindOf(file.Text("name")), "") });
                    }
                    ListViewItem first = list.Items.Count > 0 ? list.Items[0] : null;
                    foreach (ListViewItem item in list.Items) if (select != null && item.Text == select) first = item;
                    if (first != null) { first.Selected = true; first.Focused = true; first.EnsureVisible(); }
                    up.Enabled = found != null || _openedIn != "";
                    where.Text = found != null ? "Found in the whole vault: " + found.Count + (found.Count == 1 ? " file" : " files")
                        : _openedIn == "" ? "Vault" : "Vault  >  " + _openedIn.Replace("/", "  >  ");
                    Ui.FitColumns(list, scale);
                    list.EndUpdate();
                };
                form.Sizes.Add(delegate(float s)
                {
                    scale = s;
                    top.Padding = new Padding(0, 0, 0, Ui.Px(s, 8));
                    icons.Give(list, Ui.Px(s, 20));
                    show(null);
                });
                Action goUp = delegate
                {
                    // From what was found, back to the folder.
                    if (found != null) { found = null; text.Text = ""; show(null); return; }
                    if (_openedIn == "") return;
                    string from = VaultFolders.NameOf(_openedIn);
                    _openedIn = VaultFolders.Above(_openedIn);
                    show(from);
                };
                Action choose = delegate
                {
                    if (list.SelectedItems.Count == 0) return;
                    string folder = list.SelectedItems[0].Tag as string;
                    if (folder != null) { _openedIn = folder; show(null); return; }
                    chosen = list.SelectedItems[0].Text;
                    form.DialogResult = DialogResult.OK;
                };
                EventHandler find = delegate
                {
                    try
                    {
                        found = text.Text.Trim() == "" ? null : helper.Search(text.Text);
                        show(null);
                    }
                    catch (VaultException ex) { Tell(ex.Message); }
                };
                search.Click += delegate { Ui.Guard(delegate { find(null, EventArgs.Empty); }); };
                up.Click += delegate { Ui.Guard(goUp); };
                open.Click += delegate { Ui.Guard(choose); };
                // Emptying the box brings the folder back.
                text.TextChanged += delegate { Ui.Guard(delegate { if (found != null && text.Text == "") { found = null; show(null); } }); };
                // Enter searches while typing, and opens once the list has the focus.
                text.Enter += delegate { Ui.Guard(delegate { form.AcceptButton = search; }); };
                list.Enter += delegate { Ui.Guard(delegate { form.AcceptButton = open; }); };
                list.DoubleClick += delegate { Ui.Guard(choose); };
                list.KeyDown += delegate(object sender, KeyEventArgs e)
                {
                    if (e.KeyCode != Keys.Back && !(e.Alt && e.KeyCode == Keys.Up)) return;
                    e.Handled = e.SuppressKeyPress = true;
                    Ui.Guard(goUp);
                };
                form.Shown += delegate
                {
                    Ui.Guard(delegate
                    {
                        list.Focus();
                        try
                        {
                            all = helper.Search("");
                            folders = VaultFolders.All(all, helper.Folders());
                            // The folder of last time may be gone.
                            if (!folders.Exists(delegate(string folder) { return VaultFolders.Same(folder, _openedIn); })) _openedIn = "";
                            show(null);
                        }
                        catch (VaultException ex) { Tell(ex.Message); }
                    });
                };
                return ShowForm(form) == DialogResult.OK ? chosen : null;
            }
        }

        public void EditSettings(Helper helper)
        {
            bool addNew = true;
            string server = "http://127.0.0.1:7300";
            string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments), "PDMLite");
                        try
            {
                Answer current = helper.Run("settings");
                server = current.Text("server");
                folder = current.Text("folder");
                addNew = !current.Has("add_new_files") || current.Is("add_new_files");
            }
            catch (VaultException) { } // Not set up yet, so offer the defaults.

            using (Ui.PerMonitor())
            using (PdmForm form = NewForm("settings", "PDMLite settings", 550, 570, 440, 330))
            {
                TextBox address = new TextBox { Text = server };
                CheckBox byKey = new ThemedCheckBox(form.Theme, "Use a &key instead (from: pdm key-add NAME)") { AutoSize = true };
                TextBox key = new TextBox { UseSystemPasswordChar = true };
                TextBox place = new TextBox { Text = folder };
                TableLayoutPanel rows = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1 };
                Ui.Native(rows, form.Theme.Dark ? "DarkMode_Explorer" : "Explorer");
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
                List<Label> notes = new List<Label>();
                Action<string, Control> add = delegate(string label, Control box)
                {
                    if (label != null) { Label above = new Label { Text = label, AutoSize = true }; notes.Add(above); rows.Controls.Add(above); }
                    TextBox typed = box as TextBox;
                    if (typed != null) { form.Theme.Apply(typed); typed.Anchor = AnchorStyles.Left | AnchorStyles.Right; }
                    rows.Controls.Add(box);
                };
                add("&Server address", address);
                add(null, byKey);
                add(null, key);
                add("Vault &folder on this computer, shown in File Explorer", place);
                CheckBox sameVault = new ThemedCheckBox(form.Theme, "The folder already &holds this vault's files, so use it as it is") { AutoSize = true };
                add(null, sameVault);
                CheckBox addFiles = new ThemedCheckBox(form.Theme, "Add new files in the vault folder to the vault by &themselves") { AutoSize = true, Checked = addNew };
                add(null, addFiles);
                {
                    Label note = new Label { Text = "You sign in from the PDMLite icon by the clock. A new server address signs you out.", AutoSize = true, ForeColor = form.Theme.Faint };
                    notes.Add(note);
                    rows.Controls.Add(note);
                }
                // Read-only rather than disabled, which in a dark window can hardly be seen.
                Action<TextBox, bool> usable = delegate(TextBox box, bool yes)
                {
                    box.ReadOnly = !yes;
                    box.TabStop = yes;
                    box.BackColor = yes ? form.Theme.Field : form.Theme.Back;
                };
                Action choose = delegate { usable(key, byKey.Checked); };
                byKey.CheckedChanged += delegate { Ui.Guard(delegate { choose(); }); };
                choose();
                form.Controls.Add(rows);
                Button connect = AddButtons(form, "Save", true);
                form.AcceptButton = connect;
                Action wrap = delegate
                {
                    Size most = new Size(Math.Max(200, form.ClientSize.Width - form.Padding.Horizontal - SystemInformation.VerticalScrollBarWidth), 0);
                    foreach (Label label in notes) label.MaximumSize = most;
                    byKey.MaximumSize = sameVault.MaximumSize = addFiles.MaximumSize = most;
                };
                form.Sizes.Add(delegate { wrap(); });
                // A scroll bar only when the screen is too low for all of it.
                Func<int> needed = delegate
                {
                    int content = 0;
                    foreach (Control control in rows.Controls) content = Math.Max(content, control.Bottom + control.Margin.Bottom - rows.AutoScrollPosition.Y);
                    return content;
                };
                form.SizeChanged += delegate
                {
                    Ui.Guard(delegate
                    {
                        wrap();
                        rows.PerformLayout();
                        bool scrolls = needed() > rows.Height;
                        if (rows.AutoScroll != scrolls) rows.AutoScroll = scrolls;
                    });
                };
                form.ContentHeight = delegate
                {
                    wrap();
                    rows.PerformLayout();
                    return needed() + form.ClientSize.Height - rows.Height + Ui.Px(form.S, 4);
                };
                while (ShowForm(form) == DialogResult.OK)
                {
                    try
                    {
                        Dictionary<string, object> request = new Dictionary<string, object>();
                        request["same_vault"] = sameVault.Checked;
                        request["add_new_files"] = addFiles.Checked;
                        request["server"] = address.Text.Trim();
                        request["folder"] = place.Text.Trim();
                        if (byKey.Checked) request["key"] = key.Text.Trim();
                        else request["later"] = true;
                        Answer me = helper.Send(request, "setup");
                        Tell(me.Is("signed_out") ? "Saved. Sign in to use the vault." : "Saved. Connected as " + me.Text("user") + " on " + me.Text("computer") + ".");
                        return;
                    }
                    catch (VaultException ex) { Tell(ex.Message); }
                }
            }
        }

        PdmForm NewForm(string name, string title, int width, int height, int leastWidth, int leastHeight)
        {
            return new PdmForm(new Theme(_dark()), name, title, width, height, leastWidth, leastHeight) { Near = _near() };
        }

        static Button AddButtons(PdmForm form, string action, bool cancels)
        {
            FlowLayoutPanel panel = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink,
                FlowDirection = FlowDirection.RightToLeft, WrapContents = false,
            };
            ThemedButton ok = new ThemedButton(form.Theme, action) { DialogResult = DialogResult.OK, AutoSize = true };
            if (cancels)
            {
                ThemedButton cancel = new ThemedButton(form.Theme, "Cancel") { DialogResult = DialogResult.Cancel, AutoSize = true };
                panel.Controls.Add(cancel);
                form.CancelButton = cancel;
            }
            panel.Controls.Add(ok);
            form.Controls.Add(panel);
            form.Sizes.Add(delegate(float s) { panel.Padding = new Padding(0, Ui.Px(s, 8), 0, 0); });
            return ok;
        }
    }

    /// <summary>The vault's folders, written as Projects/Bracket. The vault itself is "". Capitals make no difference.</summary>
    public static class VaultFolders
    {
        public static string Clean(string folder) { return (folder ?? "").Replace('\\', '/').Trim('/'); }
        public static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }
        public static string NameOf(string folder) { return folder.Substring(folder.LastIndexOf('/') + 1); }
        public static string Above(string folder) { int at = folder.LastIndexOf('/'); return at < 0 ? "" : folder.Substring(0, at); }

        /// <summary>Every folder once, by name, with those above it: a file in Projects/Bracket makes Projects a folder too.</summary>
        public static List<string> All(IEnumerable<Answer> files, IEnumerable<string> known)
        {
            SortedDictionary<string, string> every = new SortedDictionary<string, string>(StringComparer.CurrentCultureIgnoreCase);
            List<string> given = new List<string>(known);
            foreach (Answer file in files) given.Add(file.Text("folder"));
            foreach (string one in given)
                for (string folder = Clean(one); folder != ""; folder = Above(folder))
                    if (!every.ContainsKey(folder)) every.Add(folder, folder);
            return new List<string>(every.Values);
        }

        public static List<string> Below(string above, IEnumerable<string> folders)
        {
            List<string> below = new List<string>();
            foreach (string folder in folders) if (Same(Above(folder), above)) below.Add(folder);
            return below;
        }
    }
}
