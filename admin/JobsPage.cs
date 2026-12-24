// The export jobs that haven't made their file: what waits, what runs and what went wrong.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class JobsPage : Page
    {
        readonly ListView _list;
        readonly Stack _below = new Stack { Dock = DockStyle.Bottom, Inside = 12 };
        readonly Panel _rule;
        readonly Label _what, _message;
        readonly ThemedButton _again;
        bool _busy;

        public JobsPage(AdminWindow window) : base(window, "Jobs")
        {
            _list = Make.List("File", "Action", "State", "Why");
            _list.Dock = DockStyle.Fill;
            _list.ShowItemToolTips = true;
            // Told to the drawing test, which would otherwise call a shortened line cut off.
            _list.AccessibleDescription = "The chosen line is shown in full below.";
            _rule = Make.Line(DockStyle.Bottom);
            _what = _below.Add(Make.Text(""), 0);
            _message = _below.Add(Make.Text(""), 8);
            Flow buttons = _below.Add(new Flow(), 8);
            _again = buttons.Add(Make.Button("Try again", delegate { Window.Go(Again); }));
            _again.Enabled = false;
            buttons.Add(Make.Button("Refresh", delegate { Window.Go(Load); }));
            Controls.Add(_list);
            Controls.Add(_rule);
            Controls.Add(_below);
            _list.SelectedIndexChanged += delegate { Ui.Guard(Chosen); };
        }

        object Job { get { return _list.SelectedItems.Count == 0 ? null : _list.SelectedItems[0].Tag; } }

        void Chosen()
        {
            object job = Job;
            _again.Enabled = !_busy && job != null && (Json.Text(job, "state") == "failed" || Json.Text(job, "state") == "skipped");
            if (job != null)
            {
                string why = Json.Text(job, "message");
                _what.Text = Json.When(Json.Text(job, "at")) + ", " + Json.Text(job, "file") + " version " + Json.Text(job, "version") + ", " + Json.Text(Json.Get(job, "action"), "name") +
                    ", " + Json.Text(job, "state") + (why == "" ? "" : ": " + why);
            }
            Fit();
        }

        public override async Task Load()
        {
            if (_busy) return;
            _busy = true;
            try
            {
                List<object> jobs = Json.Items(await Client.Send("GET", "/jobs", null));
                _list.Items.Clear();
                _what.Text = "";
                // Newest first, and those that are done have their file to show for it.
                for (int i = jobs.Count - 1; i >= 0; i--)
                {
                    object job = jobs[i];
                    if (Json.Text(job, "state") == "done") continue;
                    string why = Json.Text(job, "message");
                    _list.Items.Add(new ListViewItem(new[] { Json.Text(job, "file"),
                        Json.Text(Json.Get(job, "action"), "name"), Json.Text(job, "state"), why }) { Tag = job, ToolTipText = why });
                }
                Say(_list.Items.Count == 0 ? "Nothing is waiting, and nothing has gone wrong." :
                    "Waiting jobs are done by the add-in while SOLIDWORKS is open and not being used.", false);
                Columns();
                if (_list.Items.Count > 0) _list.Items[0].Selected = true;
            }
            finally
            {
                _busy = false;
                Chosen();
            }
        }

        async Task Again()
        {
            object job = Job;
            if (job == null) return;
            await Client.Send("POST", "/jobs/" + Json.Int(job, "id") + "/again", null);
            await Load();
        }

        void Columns()
        {
            Ui.FitColumns(_list, S, Ui.Px(S, 260));
            // Why takes the room that is left, and is shown in full under the list.
            int others = 0;
            for (int i = 0; i < _list.Columns.Count - 1; i++) others += _list.Columns[i].Width;
            ColumnHeader last = _list.Columns[_list.Columns.Count - 1];
            int room = Math.Max(Ui.Px(S, 90), _list.ClientSize.Width - others);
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
