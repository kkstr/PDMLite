// The admin log: every change made to users, groups, variables and the workflow, newest first.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class HistoryPage : Page
    {
        const int Many = 100;

        readonly ListView _list;
        readonly Stack _below = new Stack { Dock = DockStyle.Bottom, Inside = 12 };
        readonly Panel _rule;
        readonly Label _what, _message;
        readonly ThemedButton _older;
        int _oldest;
        bool _busy;

        public HistoryPage(AdminWindow window) : base(window, "History")
        {
            _list = Make.List("When", "Who", "Computer", "What was done");
            _list.Dock = DockStyle.Fill;
            _list.ShowItemToolTips = true;
            // Told to the drawing test, which would otherwise call a shortened line cut off.
            _list.AccessibleDescription = "The chosen line is shown in full below.";
            _rule = Make.Line(DockStyle.Bottom);
            _what = _below.Add(Make.Text(""), 0);
            _message = _below.Add(Make.Text(""), 8);
            Flow buttons = _below.Add(new Flow(), 8);
            _older = buttons.Add(Make.Button("Show older", delegate { Window.Go(Older); }));
            buttons.Add(Make.Button("Refresh", delegate { Window.Go(Load); }));
            Controls.Add(_list);
            Controls.Add(_rule);
            Controls.Add(_below);
            // The whole of the chosen line, however long it is.
            _list.SelectedIndexChanged += delegate
            {
                Ui.Guard(delegate
                {
                    if (_list.SelectedItems.Count == 0) return;
                    _what.Text = (string)_list.SelectedItems[0].Tag;
                    Fit();
                });
            };
        }

        public override Task Load() { return Read(false); }

        Task Older() { return Read(true); }

        async Task Read(bool older)
        {
            if (_busy) return;
            _busy = true;
            _older.Enabled = false;
            try
            {
                List<object> entries = Json.Items(await Client.Send("GET", "/admin/log?limit=" + Many + (older ? "&before=" + _oldest : ""), null));
                if (!older)
                {
                    _list.Items.Clear();
                    _what.Text = "";
                }
                foreach (object entry in entries)
                {
                    string what = Json.Text(entry, "what"), who = Json.Text(entry, "user"), computer = Json.Text(entry, "computer");
                    string when = Json.When(Json.Text(entry, "at"));
                    ListViewItem row = new ListViewItem(new[] { when, who, computer, what }) { ToolTipText = what };
                    row.Tag = when + ", " + who + (computer == "" ? "" : " on " + computer) + ": " + what;
                    _list.Items.Add(row);
                    _oldest = Json.Int(entry, "id");
                }
                _older.Enabled = entries.Count == Many;
                Say(_list.Items.Count == 0 ? "Nothing has been changed yet." : "", false);
                Columns();
                if (!older && _list.Items.Count > 0) _list.Items[0].Selected = true;
            }
            finally { _busy = false; }
        }

        void Columns()
        {
            Ui.FitColumns(_list, S, Ui.Px(S, 170));
            // What was done takes the room that is left, and is shown in full under the list.
            int others = 0;
            for (int i = 0; i < _list.Columns.Count - 1; i++) others += _list.Columns[i].Width;
            ColumnHeader last = _list.Columns[_list.Columns.Count - 1];
            int room = Math.Max(Ui.Px(S, 160), _list.ClientSize.Width - others);
            last.Tag = room;
            last.Width = room;
        }

        public override void Say(string message, bool wrong)
        {
            _message.Text = message;
            _message.ForeColor = wrong ? Theme.Warning : Theme.Faint;
            Fit();
        }

        public override void Forget()
        {
            _list.Items.Clear();
            _what.Text = "";
            Say("", false);
        }

        void Fit() { _below.Height = _below.Arrange(Math.Max(1, Width), S); }

        public override void Rescale(float s)
        {
            base.Rescale(s);
            _rule.Height = Math.Max(1, Ui.Px(s, 1));
            Fit();
            if (_list.IsHandleCreated) Columns();
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            if (_below != null) Ui.Guard(delegate { Fit(); if (_list.IsHandleCreated) Columns(); });
        }
    }
}
