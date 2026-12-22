using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Threading;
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

        public string AskComment(string title)
        {
            using (Form form = NewForm(title, 420, 190))
            {
                TextBox comment = new TextBox { Multiline = true, Dock = DockStyle.Fill, AcceptsReturn = true };
                form.Controls.Add(comment);
                form.Controls.Add(new Label { Text = "What changed? (can be left blank)", Dock = DockStyle.Top, Height = 24 });
                AddButtons(form, "Check in");
                return form.ShowDialog() == DialogResult.OK ? comment.Text.Trim() : null;
            }
        }

        public string PickFile(Helper helper)
        {
            using (Form form = NewForm("Open from vault", 560, 420))
            {
                ListView list = new ListView { Dock = DockStyle.Fill, View = View.Details, FullRowSelect = true, MultiSelect = false, HideSelection = false };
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
                                file.Text("state").Replace('_', ' '), file.Text("folder") }));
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
                bool chosen = form.ShowDialog() == DialogResult.OK && list.SelectedItems.Count > 0;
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
                StartPosition = FormStartPosition.CenterScreen, MinimizeBox = false, MaximizeBox = false, ShowInTaskbar = false,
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

    /// <summary>The panel at the side of SOLIDWORKS: where the open file stands, and the buttons.</summary>
    public class SidePanel : UserControl
    {
        readonly Helper _helper;
        readonly Label _name = new Label { AutoSize = true, Font = new Font(SystemFonts.MessageBoxFont, FontStyle.Bold) };
        readonly Label _status = new Label { AutoSize = true };
        readonly FlowLayoutPanel _rows = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, WrapContents = false, AutoScroll = true, Padding = new Padding(8) };
        int _turn;

        public SidePanel(Helper helper)
        {
            _helper = helper;
            Font = SystemFonts.MessageBoxFont;
            BackColor = SystemColors.Window;
            _rows.Controls.Add(_name);
            _rows.Controls.Add(_status);
            Controls.Add(_rows);
        }

        public void AddButton(string text, Action click)
        {
            Button button = new Button { Text = text, Width = 190, Height = 28 };
            button.Click += delegate { click(); };
            _rows.Controls.Add(button);
        }

        /// <summary>Asks in the background, so that a slow server never holds up SOLIDWORKS.</summary>
        public void ShowFile(string path)
        {
            int turn = ++_turn;
            _name.Text = path == null ? "No saved file open" : Path.GetFileName(path);
            _status.Text = "";
            if (path == null) return;
            ThreadPool.QueueUserWorkItem(delegate
            {
                string text;
                try { text = VaultActions.Describe(_helper, path); }
                catch (Exception ex) { text = ex.Message; }
                try { BeginInvoke((Action)delegate { if (turn == _turn) _status.Text = text; }); }
                catch (InvalidOperationException) { } // The panel closed meanwhile.
            });
        }
    }
}
