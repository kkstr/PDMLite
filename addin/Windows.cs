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
            try
            {
                Answer current = helper.Run("settings");
                server = current.Text("server");
                folder = current.Text("folder");
            }
            catch (VaultException) { } // Not set up yet, so offer the defaults.

            using (Form form = NewForm("PDMLite settings", 460, 250))
            {
                TextBox[] boxes = { new TextBox { Text = server }, new TextBox { UseSystemPasswordChar = true }, new TextBox { Text = folder } };
                string[] labels = { "Server address", "Key for this computer (from: pdm key-add NAME)", "Vault folder on this computer, shown in File Explorer" };
                TableLayoutPanel rows = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1 };
                for (int i = 0; i < boxes.Length; i++)
                {
                    boxes[i].Dock = DockStyle.Fill;
                    rows.Controls.Add(new Label { Text = labels[i], AutoSize = true });
                    rows.Controls.Add(boxes[i]);
                }
                form.Controls.Add(rows);
                AddButtons(form, "Connect");
                while (form.ShowDialog() == DialogResult.OK)
                {
                    try
                    {
                        Answer me = helper.Send(new { server = boxes[0].Text.Trim(), key = boxes[1].Text.Trim(), folder = boxes[2].Text.Trim() }, "setup");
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
