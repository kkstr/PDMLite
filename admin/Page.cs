// A page of PDM Admin, and the kind that most are: a list, and the details of the one chosen.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public abstract class Page : Panel
    {
        public readonly AdminWindow Window;
        public readonly string Title;
        protected float S = 1;

        protected Page(AdminWindow window, string title)
        {
            Window = window;
            Title = title;
            BackColor = window.Theme.Back;
        }

        protected Make Make { get { return Window.Make; } }
        protected IAdminClient Client { get { return Window.Client; } }
        protected Theme Theme { get { return Window.Theme; } }

        public abstract Task Load();
        public virtual void Rescale(float s) { S = s; }
        /// <summary>Whether something was typed or chosen and not saved.</summary>
        public virtual bool Dirty { get { return false; } }
        public abstract void Say(string message, bool wrong);
        /// <summary>Drops what was read and typed, for another sign-in.</summary>
        public abstract void Forget();
    }

    public abstract class ListPage : Page
    {
        protected readonly ListView Items;
        protected readonly Scroller Details;
        protected readonly Flow ListButtons = new Flow { Dock = DockStyle.Bottom, Inside = 8 };
        readonly Panel _left = new Panel { Dock = DockStyle.Left };
        readonly Panel _line, _rule;
        readonly Stack _bar = new Stack { Dock = DockStyle.Bottom, Inside = 12 };
        readonly Label _message;
        readonly ThemedButton _save, _discard, _theirs;
        /// <summary>In units.</summary>
        protected int ListWidth = 315;

        List<object> _listed = new List<object>();
        /// <summary>The one in the details as the server gave it, or null for a new one.</summary>
        protected object Chosen { get; private set; }
        bool _shown, _filling, _busy;
        string _baseline = "";

        protected ListPage(AdminWindow window, string title, params string[] columns) : base(window, title)
        {
            Items = Make.List(columns);
            Items.Dock = DockStyle.Fill;
            Details = new Scroller(window.Theme) { Dock = DockStyle.Fill };
            _left.Controls.Add(Items);
            _left.Controls.Add(ListButtons);
            _line = Make.Line(DockStyle.Left);
            _rule = Make.Line(DockStyle.Bottom);
            Items.ShowItemToolTips = true;
            _message = Make.Text("");
            _bar.Add(_message, 0);
            Flow buttons = new Flow();
            _save = buttons.Add(Make.Button("Save changes", delegate { Window.Go(Save); }));
            _discard = buttons.Add(Make.Button("Discard changes", Discard));
            _theirs = buttons.Add(Make.Button("Load what the server has", delegate { Window.Go(Theirs); }));
            Look.Of(_theirs).Hidden = true;
            _bar.Add(buttons);

            Controls.Add(Details);
            Controls.Add(_rule);
            Controls.Add(_bar);
            Controls.Add(_line);
            Controls.Add(_left);

            Items.SelectedIndexChanged += delegate { Ui.Guard(Picked); };
        }

        /// <summary>Gets what the page shows, in the order to list it.</summary>
        protected abstract Task<List<object>> Fetch();
        protected abstract string[] Row(object item);
        /// <summary>Whether a row is not in use, such as a disabled user.</summary>
        protected virtual bool Dim(object item) { return false; }
        /// <summary>Fills the details for one, or for a new one if null.</summary>
        protected abstract void Fill(Stack into, object item);
        /// <summary>What keeps it from being saved, or null.</summary>
        protected virtual string Check() { return null; }
        /// <summary>Sends it, and returns the ID it has.</summary>
        protected abstract Task<int> Store();
        protected virtual string AddText { get { return "Add"; } }

        public override bool Dirty { get { return _shown && Values() != _baseline; } }

        public override void Say(string message, bool wrong)
        {
            _message.Text = message;
            _message.ForeColor = wrong ? Theme.Warning : Theme.Faint;
            FitBar();
        }

        public override void Forget()
        {
            _shown = false;
            Chosen = null;
            _listed = new List<object>();
            _filling = true;
            Items.Items.Clear();
            _filling = false;
            Details.Content.Empty();
            Say("", false);
        }

        public override Task Load() { return Refresh(Chosen == null ? 0 : Json.Int(Chosen, "id")); }

        /// <summary>Reads the list again and shows one of it.</summary>
        protected async Task Refresh(int id)
        {
            _busy = true;
            Buttons();
            try { _listed = await Fetch(); }
            finally
            {
                _busy = false;
                Buttons();
            }
            FillList();
            // Something may have been typed while the answer was on its way.
            if (Dirty) { Reselect(); return; }
            object found = _listed.Find(item => Json.Int(item, "id") == id) ?? (_listed.Count > 0 ? _listed[0] : null);
            Show(found);
        }

        /// <summary>Reads the list again and leaves the details as they are.</summary>
        protected async Task RefreshList()
        {
            _listed = await Fetch();
            FillList();
            Reselect();
            foreach (ListViewItem row in Items.Items)
                if (row.Selected) row.EnsureVisible();
        }

        void FillList()
        {
            _filling = true;
            Items.BeginUpdate();
            Items.Items.Clear();
            foreach (object item in _listed)
            {
                ListViewItem row = new ListViewItem(Row(item)) { Tag = item };
                row.ToolTipText = string.Join(", ", Row(item));
                if (Dim(item)) row.ForeColor = Theme.Faint;
                Items.Items.Add(row);
            }
            Items.EndUpdate();
            Ui.FitColumns(Items, S, Ui.Px(S, 170));
            _filling = false;
        }

        /// <summary>Puts one in the details, replacing what was there.</summary>
        protected void Show(object item)
        {
            Chosen = item;
            _shown = false;
            _filling = true;
            foreach (ListViewItem row in Items.Items)
            {
                row.Selected = item != null && Json.Int(row.Tag, "id") == Json.Int(item, "id");
                if (row.Selected) row.EnsureVisible();
            }
            _filling = false;
            Details.SuspendLayout();
            Details.Content.Empty();
            Fill(Details.Content, item);
            Watch(Details.Content);
            Details.ResumeLayout();
            Details.AutoScrollPosition = Point.Empty;
            _save.Text = item == null ? AddText : "Save changes";
            Look.Of(_theirs).Hidden = true;
            _shown = true;
            _baseline = Values();
            Say("", false);
            Buttons();
            Details.Refit();
        }

        /// <summary>A new one, asked for with a button.</summary>
        protected void New()
        {
            if (_busy || !MayLeave()) return;
            Show(null);
            foreach (Control control in Details.Content.Controls)
                if (control is TextBox) { control.Focus(); break; }
        }

        protected bool MayLeave()
        {
            return !Dirty || Window.Confirm("What you typed here hasn't been saved. Leave it and lose it?", "Lose changes");
        }

        void Picked()
        {
            if (_filling || Items.SelectedItems.Count == 0) return;
            object item = Items.SelectedItems[0].Tag;
            if (Chosen != null && Json.Int(item, "id") == Json.Int(Chosen, "id")) return;
            // Put off, so that the list is done with the click before a question or a new form.
            Action change = delegate
            {
                if (!_busy && MayLeave()) Show(item);
                else Reselect();
            };
            if (IsHandleCreated) BeginInvoke((Action)delegate { Ui.Guard(change); });
            else change();
        }

        void Reselect()
        {
            _filling = true;
            foreach (ListViewItem row in Items.Items) row.Selected = Chosen != null && Json.Int(row.Tag, "id") == Json.Int(Chosen, "id");
            _filling = false;
        }

        /// <summary>Everything typed and ticked, to tell whether any of it changed. Kept only in memory.</summary>
        string Values()
        {
            List<object> values = new List<object>();
            Collect(Details.Content, values);
            return Json.Write(values);
        }

        static void Collect(Control from, List<object> into)
        {
            foreach (Control control in from.Controls)
            {
                if (control is TextBox || control is ComboBox) into.Add(control.Text);
                else if (control is CheckBox) into.Add(((CheckBox)control).Checked);
                Collect(control, into);
            }
        }

        void Watch(Control from)
        {
            foreach (Control control in from.Controls)
            {
                EventHandler touched = delegate { Ui.Guard(Buttons); };
                if (control is TextBox) control.TextChanged += touched;
                else if (control is ComboBox) ((ComboBox)control).SelectedIndexChanged += touched;
                else if (control is CheckBox) ((CheckBox)control).CheckedChanged += touched;
                Watch(control);
            }
        }

        protected void Buttons()
        {
            if (!_shown) return;
            bool dirty = Dirty;
            _save.Enabled = !_busy && (dirty || Chosen == null);
            _discard.Enabled = !_busy && (dirty || Chosen == null);
        }

        public async Task Save()
        {
            if (_busy || !_save.Enabled) return;
            string problem = Check();
            if (problem != null) { Say(problem, true); return; }
            _busy = true;
            Buttons();
            Say("Saving...", false);
            int id;
            // Nothing can be typed while it is on its way, or it would be lost when the answer is shown.
            Details.Enabled = false;
            try { id = await Store(); }
            catch (AdminError e)
            {
                if (e.SignedOut || e.Status == 401) throw;
                // Everything typed stays as it is.
                Look.Of(_theirs).Hidden = !(e.Status == 409 && Chosen != null);
                Say("Not saved. " + AdminWindow.Sentence(e.Message), true);
                return;
            }
            finally
            {
                _busy = false;
                Details.Enabled = true;
                Buttons();
            }
            _shown = false;
            await Refresh(id);
            Say("Saved.", false);
        }

        void Discard()
        {
            if (_busy) return;
            object back = Chosen ?? (_listed.Count > 0 ? _listed[0] : null);
            Show(back);
        }

        async Task Theirs()
        {
            if (_busy || !Window.Confirm("This shows what the server has now. What you typed here is lost.", "Load it")) return;
            _shown = false;
            await Refresh(Json.Int(Chosen, "id"));
        }

        void FitBar()
        {
            _bar.Height = _bar.Arrange(Math.Max(1, Width - _left.Width - _line.Width), S);
        }

        public override void Rescale(float s)
        {
            base.Rescale(s);
            _left.Width = Ui.Px(s, ListWidth);
            _line.Width = _rule.Height = Math.Max(1, Ui.Px(s, 1));
            ListButtons.Height = ListButtons.Arrange(_left.Width, s);
            Details.S = s;
            FitBar();
            Details.Refit();
            if (Items.IsHandleCreated) Ui.FitColumns(Items, s, Ui.Px(s, 170));
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            if (_bar != null) Ui.Guard(FitBar);
        }

        /// <summary>A heading and what it is about, at the top of the details.</summary>
        protected void Head(Stack into, string heading, string about)
        {
            into.Add(Make.Heading(heading), 0);
            if (about != "") into.Add(Make.Note(about), 4, 520);
        }

        /// <summary>A label and the control it names.</summary>
        protected T Field<T>(Stack into, string label, T control, int width = 360) where T : Control
        {
            into.Add(Make.Text(label), 14);
            return into.Add(control, 4, width);
        }
    }
}
