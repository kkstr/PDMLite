using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>The dialogs.</summary>
    public class Dialogs : IUser
    {
        const string Title = "PDMLite";

        public void Tell(string message) { MessageBox.Show(message, Title, MessageBoxButtons.OK, MessageBoxIcon.Information); }

        public bool Confirm(string question)
        {
            return MessageBox.Show(question, Title, MessageBoxButtons.OKCancel, MessageBoxIcon.Question) == DialogResult.OK;
        }

        public bool Ask(FileQuestion question)
        {
            bool many = question.Files.Count > 1;
            using (Form form = NewForm(question.Title + (many ? "" : " " + question.Files[0].Status.Name), 640, question.AsksComment ? 430 : 330))
            {
                form.FormBorderStyle = FormBorderStyle.Sizable;
                form.MinimumSize = form.Size;
                float scale = form.CreateGraphics().DpiX / 96f;
                FileIcons icons = new FileIcons((int)(18 * scale));
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, CheckBoxes = true, SmallImageList = icons.List };
                object[] columns = { "File", 240, "Version", 64, "State", 86, "Note", 210 };
                for (int i = 0; i < columns.Length; i += 2) list.Columns.Add((string)columns[i], (int)((int)columns[i + 1] * scale));
                foreach (FileChoice file in question.Files)
                    list.Items.Add(new ListViewItem(new[] { file.Status.Name, file.Status.Version, file.Status.State,
                        file.Status.InVault ? file.Status.Warning : "Will be added to the vault" })
                        { Checked = file.Ticked, IndentCount = file.Depth, ImageKey = icons.For(file.Status.Kind, file.Status.Badge), ToolTipText = file.Path });
                list.ShowItemToolTips = true;
                form.Controls.Add(list);
                new Theme(false).Apply(list);

                TextBox comment = new TextBox { Multiline = true, Dock = DockStyle.Fill, AcceptsReturn = true, ScrollBars = ScrollBars.Vertical };
                CheckBox keep = new CheckBox { Text = "Keep checked out", Dock = DockStyle.Bottom, Height = (int)(28 * scale) };
                if (question.AsksComment)
                {
                    Panel below = new Panel { Dock = DockStyle.Bottom, Height = (int)(125 * scale), Padding = new Padding(0, 8, 0, 0) };
                    below.Controls.Add(comment);
                    below.Controls.Add(new Label { Text = "Comment (can be left blank)", Dock = DockStyle.Top, Height = (int)(20 * scale) });
                    below.Controls.Add(keep);
                    form.Controls.Add(below);
                    form.Shown += delegate { comment.Focus(); };
                }
                if (question.Hint != "")
                    form.Controls.Add(new Label { Text = question.Hint, Dock = DockStyle.Top, Height = (int)(38 * scale) });
                Button ok = AddButtons(form, question.Button);
                Action count = delegate
                {
                    int ticked = list.CheckedItems.Count;
                    ok.Enabled = ticked > 0;
                    ok.Text = question.Button + (many ? " (" + ticked + ")" : "");
                };
                list.ItemChecked += delegate { count(); };
                count();
                if (ShowForm(form) != DialogResult.OK) return false;
                for (int i = 0; i < question.Files.Count; i++) question.Files[i].Ticked = list.Items[i].Checked;
                question.Comment = comment.Text.Trim();
                question.KeepCheckedOut = keep.Checked;
                return true;
            }
        }

        public bool AskName(RelocationQuestion question)
        {
            string type = Path.GetExtension(question.FileName);
            using (Form form = NewForm("Rename or move " + question.FileName, 560, 400))
            {
                form.FormBorderStyle = FormBorderStyle.Sizable;
                form.MinimumSize = form.Size;
                float scale = form.CreateGraphics().DpiX / 96f;
                TextBox name = new TextBox { Text = Path.GetFileNameWithoutExtension(question.FileName), Dock = DockStyle.Fill };
                ComboBox folder = new ComboBox { Text = question.OldFolder, Dock = DockStyle.Fill };
                foreach (string known in question.Folders) if (known != "") folder.Items.Add(known);
                CheckBox drawing = new CheckBox { Text = "Do the same with its drawing, " + question.Drawing, Checked = question.WithDrawing, AutoSize = true };
                Label about = new Label { AutoSize = true, MaximumSize = new Size((int)(535 * scale), 0), Margin = new Padding(3, 8, 3, 3) };
                FileIcons icons = new FileIcons((int)(18 * scale));
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, SmallImageList = icons.List };
                object[] columns = { "File", 250, "State", 86, "Note", 185 };
                for (int i = 0; i < columns.Length; i += 2) list.Columns.Add((string)columns[i], (int)((int)columns[i + 1] * scale));
                new Theme(false).Apply(list);

                TableLayoutPanel rows = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 3 };
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
                rows.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                Padding low = new Padding(3, 7, 3, 3);
                rows.Controls.Add(new Label { Text = "Name", AutoSize = true, Margin = low }, 0, 0);
                rows.Controls.Add(name, 1, 0);
                rows.Controls.Add(new Label { Text = type, AutoSize = true, Margin = low }, 2, 0);
                rows.Controls.Add(new Label { Text = "Folder", AutoSize = true, Margin = low }, 0, 1);
                rows.Controls.Add(folder, 1, 1);
                if (question.Drawing != "") { rows.Controls.Add(drawing, 1, 2); rows.SetColumnSpan(drawing, 2); }
                rows.Controls.Add(about, 0, 3);
                rows.SetColumnSpan(about, 3);
                rows.Controls.Add(list, 0, 4);
                rows.SetColumnSpan(list, 3);
                for (int i = 0; i < 4; i++) rows.RowStyles.Add(new RowStyle(SizeType.AutoSize));
                rows.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
                form.Controls.Add(rows);
                Button ok = AddButtons(form, "Rename or move");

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
                        list.Items.Add(new ListViewItem(new[] { user.Text("name"), FileStatus.StateName(user.Text("state")),
                            user.Has("checkout") ? "Checked out, check it in first" : user.Is("deleted") ? "Deleted" : "" })
                            { ImageKey = icons.For(FileStatus.KindOf(user.Text("name")), "") });
                };
                name.TextChanged += delegate { update(); };
                folder.TextChanged += delegate { update(); };
                drawing.CheckedChanged += delegate { update(); };
                update();
                form.AcceptButton = ok;
                form.Shown += delegate { name.Focus(); name.SelectAll(); };
                return ShowForm(form) == DialogResult.OK;
            }
        }

        /// <summary>The test replaces this to look at a dialog without showing it.</summary>
        public Func<Form, DialogResult> ShowForm = delegate(Form form) { return form.ShowDialog(); };

        public string PickFile(Helper helper)
        {
            using (Form form = NewForm("Open from vault", 560, 420))
            {
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, MultiSelect = false, HideSelection = false };
                FileIcons icons = new FileIcons((int)(18 * form.CreateGraphics().DpiX / 96f));
                list.SmallImageList = icons.List;
                new Theme(false).Apply(list);
                list.Columns.Add("Name", 230);
                list.Columns.Add("Part number", 90);
                list.Columns.Add("State", 90);
                list.Columns.Add("Folder", 110);
                TextBox text = new TextBox { Dock = DockStyle.Fill };
                Button search = new Button { Text = "Search", Dock = DockStyle.Right };
                Panel top = new Panel { Dock = DockStyle.Top, Height = 32 };
                top.Controls.Add(text);
                top.Controls.Add(search);
                form.Controls.Add(list);
                form.Controls.Add(top);
                Button open = AddButtons(form, "Open");

                EventHandler find = delegate
                {
                    try
                    {
                        List<Answer> files = helper.Search(text.Text);
                        list.Items.Clear();
                        foreach (Answer file in files)
                            list.Items.Add(new ListViewItem(new[] { file.Text("name"), file.Text("part_number"),
                                FileStatus.StateName(file.Text("state")), file.Text("folder") }) { ImageKey = icons.For(FileStatus.KindOf(file.Text("name")), "") });
                        if (list.Items.Count > 0) list.Items[0].Selected = true;
                    }
                    catch (VaultException ex) { Tell(ex.Message); }
                };
                search.Click += find;
                // Enter searches while typing, and opens once the list has the focus.
                text.Enter += delegate { form.AcceptButton = search; };
                list.Enter += delegate { form.AcceptButton = open; };
                list.DoubleClick += delegate { if (list.SelectedItems.Count > 0) form.DialogResult = DialogResult.OK; };
                form.Shown += delegate { text.Focus(); find(null, null); };
                bool chosen = ShowForm(form) == DialogResult.OK && list.SelectedItems.Count > 0;
                return chosen ? list.SelectedItems[0].Text : null;
            }
        }

        public void EditSettings(Helper helper)
        {
            string server = "http://127.0.0.1:7300";
            string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments), "PDMLite");
            bool connected = false;
            try
            {
                Answer current = helper.Run("settings");
                server = current.Text("server");
                folder = current.Text("folder");
                connected = true;
            }
            catch (VaultException) { } // Not set up yet, so offer the defaults.

            using (Form form = NewForm("PDMLite settings", 460, 410))
            {
                TextBox address = new TextBox { Text = server, Dock = DockStyle.Fill };
                TextBox username = new TextBox { Dock = DockStyle.Fill };
                TextBox password = new TextBox { UseSystemPasswordChar = true, Dock = DockStyle.Fill };
                CheckBox byKey = new CheckBox { Text = "Use a key instead (from: pdm key-add NAME)", AutoSize = true };
                TextBox key = new TextBox { UseSystemPasswordChar = true, Dock = DockStyle.Fill, Enabled = false };
                TextBox place = new TextBox { Text = folder, Dock = DockStyle.Fill };
                TableLayoutPanel rows = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1 };
                Action<string, Control> add = delegate(string label, Control box)
                {
                    if (label != null) rows.Controls.Add(new Label { Text = label, AutoSize = true });
                    rows.Controls.Add(box);
                };
                add("Server address", address);
                add("Username", username);
                add("Password", password);
                add(null, byKey);
                add(null, key);
                add("Vault folder on this computer, shown in File Explorer", place);
                CheckBox sameVault = new CheckBox { Text = "A new server address leads to the same vault as before", AutoSize = true };
                if (connected) add(null, sameVault);
                if (connected)
                    add(null, new Label { Text = "To change only the folder, leave the sign-in empty.", AutoSize = true });
                byKey.CheckedChanged += delegate
                {
                    key.Enabled = byKey.Checked;
                    username.Enabled = password.Enabled = !byKey.Checked;
                };
                form.Controls.Add(rows);
                AddButtons(form, "Connect");
                while (ShowForm(form) == DialogResult.OK)
                {
                    try
                    {
                        Dictionary<string, object> request = new Dictionary<string, object>();
                        request["same_vault"] = sameVault.Checked;
                        request["server"] = address.Text.Trim();
                        request["folder"] = place.Text.Trim();
                        if (byKey.Checked) request["key"] = key.Text.Trim();
                        else
                        {
                            request["username"] = username.Text.Trim();
                            // As typed: a password may start or end with a space.
                            request["password"] = password.Text;
                        }
                        Answer me = helper.Send(request, "setup");
                        Tell("Connected as " + me.Text("user") + " on " + me.Text("computer") + ".");
                        return;
                    }
                    catch (VaultException ex) { Tell(ex.Message); }
                }
            }
        }

        static Form NewForm(string title, int width, int height)
        {
            return new Form
            {
                Text = title, ClientSize = new Size(width, height), Padding = new Padding(10), Font = SystemFonts.MessageBoxFont,
                StartPosition = FormStartPosition.CenterScreen, ShowIcon = false, MinimizeBox = false, MaximizeBox = false, ShowInTaskbar = false,
            };
        }

        static Button AddButtons(Form form, string action)
        {
            FlowLayoutPanel panel = new FlowLayoutPanel { Dock = DockStyle.Bottom, Height = 40, FlowDirection = FlowDirection.RightToLeft };
            Button cancel = new Button { Text = "Cancel", DialogResult = DialogResult.Cancel, AutoSize = true };
            Button ok = new Button { Text = action, DialogResult = DialogResult.OK, AutoSize = true };
            panel.Controls.Add(cancel);
            panel.Controls.Add(ok);
            form.Controls.Add(panel);
            form.CancelButton = cancel;
            return ok;
        }
    }
}
