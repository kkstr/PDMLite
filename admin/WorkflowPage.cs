// The workflow: its states, the transitions between them, who may use each and what it asks for. Changes are made to a
// copy here, and sent as a whole. What the server would refuse is said before it is sent.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class WorkflowPage : Page
    {
        static readonly string[] Kinds = { "editable", "locked", "released", "obsolete" };
        static readonly string[] KindNames = { "Editable: can be checked out", "Locked: waiting, not released", "Released: locked and released", "Obsolete: locked, out of use" };
        static readonly string[] Prefills = { "none", "initials", "today" };
        static readonly string[] PrefillNames = { "Nothing", "The user's initials", "Today's date" };

        readonly Panel _left = new Panel { Dock = DockStyle.Left };
        readonly ListView _stateList, _transitionList;
        readonly Flow _stateButtons = new Flow { Inside = 8 }, _transitionButtons = new Flow { Inside = 8 };
        readonly Scroller _details;
        readonly Panel _right = new Panel { Dock = DockStyle.Right, AutoScroll = true };
        readonly WorkflowDrawing _drawing;
        readonly Stack _bar = new Stack { Dock = DockStyle.Bottom, Inside = 12 };
        readonly Panel _line, _line2, _rule;
        readonly Label _problems, _message;
        readonly ThemedButton _save, _discard, _theirs, _show;
        readonly ThemedCheckBox _showRetired;

        List<Dictionary<string, object>> _states = new List<Dictionary<string, object>>(), _transitions = new List<Dictionary<string, object>>();
        List<object> _groups = new List<object>(), _variables = new List<object>();
        Dictionary<string, object> _chosen;
        object _changed;
        string _original;
        /// <summary>Whether the server knows of what a transition can ask for.</summary>
        bool _asks;
        bool _actions;
        bool _filling, _busy;
        int _new;

        public WorkflowPage(AdminWindow window) : base(window, "Workflow")
        {
            _stateList = Make.List("State", "Kind");
            _transitionList = Make.List("Transition", "From and to");
            _stateList.ShowItemToolTips = _transitionList.ShowItemToolTips = true;
            _details = new Scroller(window.Theme) { Dock = DockStyle.Fill };
            _drawing = new WorkflowDrawing(window.Theme);
            _drawing.Picked = picked => Choose((Dictionary<string, object>)picked);
            _right.Controls.Add(_drawing);
            Ui.Native(_right, window.Theme.Dark ? "DarkMode_Explorer" : "Explorer");

            _stateButtons.Add(Make.Button("New state", NewState));
            Look.Of(_stateButtons.Add(Make.Button("Up", () => Shift(_states, -1)))).NewLine = true;
            _stateButtons.Add(Make.Button("Down", () => Shift(_states, 1)));
            _transitionButtons.Add(Make.Button("New transition", NewTransition));
            Look.Of(_transitionButtons.Add(Make.Button("Up", () => Shift(_transitions, -1)))).NewLine = true;
            _transitionButtons.Add(Make.Button("Down", () => Shift(_transitions, 1)));
            _showRetired = Make.Tick("Show retired", false);
            _transitionButtons.Add(_showRetired);
            _showRetired.CheckedChanged += delegate { Ui.Guard(Lists); };
            foreach (Control control in new Control[] { _stateList, _stateButtons, _transitionList, _transitionButtons }) _left.Controls.Add(control);

            _problems = _bar.Add(Make.Text(""), 0);
            _message = _bar.Add(Make.Text(""), 4);
            Flow buttons = _bar.Add(new Flow(), 8);
            _save = buttons.Add(Make.Button("Save the workflow", delegate { Window.Go(Save); }));
            _discard = buttons.Add(Make.Button("Discard changes", delegate { Window.Go(Discard); }));
            _theirs = buttons.Add(Make.Button("Load what the server has", delegate { Window.Go(Discard); }));
            _show = buttons.Add(Make.Button("Show drawing", ShowDrawing));
            Look.Of(_theirs).Hidden = true;

            _line = Make.Line(DockStyle.Left);
            _line2 = Make.Line(DockStyle.Right);
            _rule = Make.Line(DockStyle.Bottom);
            foreach (Control control in new Control[] { _details, _line2, _right, _rule, _bar, _line, _left }) Controls.Add(control);

            _left.SizeChanged += delegate { Ui.Guard(FitLeft); };
            _stateList.SelectedIndexChanged += delegate { Ui.Guard(delegate { Picked(_stateList); }); };
            _transitionList.SelectedIndexChanged += delegate { Ui.Guard(delegate { Picked(_transitionList); }); };
        }

        public override Task Load() { return Read(false); }

        /// <param name="replace">Whether changes made here are to be dropped.</param>
        async Task Read(bool replace)
        {
            if (_busy) return;
            _busy = true;
            Buttons();
            try
            {
                _groups = Json.Items(await Client.Send("GET", "/admin/groups", null));
                _variables = Json.Items(await Client.Send("GET", "/variables", null));
                object workflow = await Client.Send("GET", "/workflow", null);
                // Something may have been changed while the answer was on its way.
                if (replace || !Dirty) Take(workflow);
            }
            finally
            {
                _busy = false;
                Buttons();
            }
        }

        /// <summary>Takes the workflow as the server gave it.</summary>
        void Take(object workflow)
        {
            string chosenKey = _chosen == null ? null : Json.Text(_chosen, "key");
            bool wasTransition = _chosen != null && _chosen.ContainsKey("from");
            _changed = Json.Get(workflow, "changed");
            _states = Json.List(workflow, "states").Cast<Dictionary<string, object>>().ToList();
            _transitions = Json.List(workflow, "transitions").Cast<Dictionary<string, object>>().ToList();
            _asks = _transitions.Count > 0 && _transitions[0].ContainsKey("asks");
            _actions = _transitions.Count > 0 && _transitions[0].ContainsKey("actions");
            _original = Json.Write(Body());
            _chosen = (wasTransition ? _transitions : _states).FirstOrDefault(x => Json.Text(x, "key") == chosenKey)
                ?? _states.FirstOrDefault(state => !Json.Is(state, "retired"));
            Look.Of(_theirs).Hidden = true;
            _message.Text = "";
            Lists();
            Details();
        }

        /// <summary>What would be sent.</summary>
        Dictionary<string, object> Body()
        {
            List<object> states = new List<object>(), transitions = new List<object>();
            for (int i = 0; i < _states.Count; i++)
            {
                Dictionary<string, object> state = _states[i];
                Dictionary<string, object> sent = Json.Object("id", state["id"], "name", state["name"], "kind", state["kind"],
                    "order", i + 1, "retired", Json.Is(state, "retired"));
                if (state.ContainsKey("key")) sent["key"] = state["key"];
                states.Add(sent);
            }
            for (int i = 0; i < _transitions.Count; i++)
            {
                Dictionary<string, object> t = _transitions[i];
                Dictionary<string, object> sent = Json.Object("id", t["id"], "name", t["name"], "from", t["from"], "to", t["to"],
                    "effect", t["effect"], "groups", Json.Ints(t, "groups"), "order", i + 1, "retired", Json.Is(t, "retired"));
                if (t.ContainsKey("key")) sent["key"] = t["key"];
                if (_asks)
                {
                    sent["asks"] = Json.List(t, "asks").Select(ask => (object)Json.Object("variable", Json.Text(ask, "variable"), "label", Json.Text(ask, "label"),
                        "required", Json.Is(ask, "required"), "prefill", Json.Text(ask, "prefill"))).ToList();
                    sent["comment_required"] = Json.Is(t, "comment_required");
                    sent["not_by_checker"] = Json.Is(t, "not_by_checker");
                }
                // Left out, the server keeps them, so they are only sent to one that knows them.
                if (_actions) sent["actions"] = Json.List(t, "actions").ToList();
                transitions.Add(sent);
            }
            return Json.Object("changed", _changed, "states", states, "transitions", transitions);
        }

        public override bool Dirty { get { return _original != null && Json.Write(Body()) != _original; } }

        List<object> LiveStates() { return _states.Where(s => !Json.Is(s, "retired")).Cast<object>().ToList(); }
        List<object> LiveTransitions() { return _transitions.Where(t => !Json.Is(t, "retired")).Cast<object>().ToList(); }

        Dictionary<string, object> State(object id) { return _states.FirstOrDefault(s => Json.Int(s, "id") == Convert.ToInt32(id)); }
        string StateName(object id) { Dictionary<string, object> state = State(id); return state == null ? "?" : Json.Text(state, "name"); }

        /// <summary>Fills both lists, and draws, after anything changed.</summary>
        void Lists()
        {
            _filling = true;
            Fill(_stateList, _states, state => new[] { Json.Text(state, "name") + (Json.Is(state, "retired") ? " (retired)" : ""), Json.Text(state, "kind") });
            List<object> live = LiveTransitions();
            Fill(_transitionList, _transitions, t => new[]
            {
                (Json.Is(t, "retired") ? "(retired) " : (live.IndexOf(t) + 1) + "  ") + Json.Text(t, "name"),
                StateName(t["from"]) + " \u2192 " + StateName(t["to"]),
            });
            _filling = false;
            Draw();
            Buttons();
        }

        void Fill(ListView list, List<Dictionary<string, object>> items, Func<Dictionary<string, object>, string[]> row)
        {
            List<Dictionary<string, object>> shown = items.Where(x => _showRetired.Checked || !Json.Is(x, "retired") || x == _chosen).ToList();
            bool same = list.Items.Count == shown.Count && shown.Select((x, i) => list.Items[i].Tag == x).All(y => y);
            list.BeginUpdate();
            if (!same)
            {
                list.Items.Clear();
                foreach (Dictionary<string, object> item in shown) list.Items.Add(new ListViewItem(new[] { "", "" }) { Tag = item });
            }
            for (int i = 0; i < shown.Count; i++)
            {
                string[] texts = row(shown[i]);
                ListViewItem made = list.Items[i];
                made.SubItems[0].Text = texts[0];
                made.SubItems[1].Text = texts[1];
                made.ToolTipText = texts[0] + ": " + texts[1];
                made.ForeColor = Json.Is(shown[i], "retired") ? Theme.Faint : list.ForeColor;
                made.Selected = shown[i] == _chosen;
            }
            list.EndUpdate();
            Ui.FitColumns(list, S, Ui.Px(S, 150));
        }

        void Draw()
        {
            _drawing.Font = Font;
            _drawing.Draw(LiveStates(), LiveTransitions(), _chosen, S);
        }

        void Picked(ListView list)
        {
            if (_filling || list.SelectedItems.Count == 0) return;
            Dictionary<string, object> picked = (Dictionary<string, object>)list.SelectedItems[0].Tag;
            if (picked != _chosen) Later(delegate { Choose(picked); });
        }

        /// <summary>Put off, so that a list or box is done with what it is doing before it is changed.</summary>
        void Later(Action action)
        {
            if (IsHandleCreated) BeginInvoke((Action)delegate { Ui.Guard(action); });
            else action();
        }

        void Choose(Dictionary<string, object> item)
        {
            _chosen = item;
            _filling = true;
            foreach (ListView list in new[] { _stateList, _transitionList })
                foreach (ListViewItem row in list.Items)
                {
                    row.Selected = row.Tag == item;
                    if (row.Selected) row.EnsureVisible();
                }
            _filling = false;
            Draw();
            Details();
        }

        /// <summary>After something was typed or chosen in the details.</summary>
        void Changed()
        {
            _message.Text = "";
            Lists();
        }

        void Details()
        {
            _details.SuspendLayout();
            _details.Content.Empty();
            if (_chosen != null)
            {
                if (_chosen.ContainsKey("from")) TransitionDetails(_details.Content, _chosen);
                else StateDetails(_details.Content, _chosen);
            }
            _details.ResumeLayout();
            _details.Refit();
        }

        TextBox NameBox(Stack into, Dictionary<string, object> item)
        {
            into.Add(Make.Text("Name"), 14);
            TextBox name = into.Add(Make.Box(Json.Text(item, "name")), 4, 320);
            name.TextChanged += delegate { Ui.Guard(delegate { item["name"] = name.Text; Changed(); }); };
            return name;
        }

        ComboBox Choice(Stack into, string label, IEnumerable<string> names, int selected, Action<int> chosen)
        {
            into.Add(Make.Text(label), 14);
            ComboBox box = into.Add(Make.Choice(names, selected), 4, 320);
            box.SelectedIndexChanged += delegate { Ui.Guard(delegate { if (box.SelectedIndex >= 0) chosen(box.SelectedIndex); }); };
            return box;
        }

        void StateDetails(Stack into, Dictionary<string, object> state)
        {
            into.Add(Make.Heading("State"), 0);
            if (LiveStates().FirstOrDefault() == state)
                into.Add(Make.Note("New files start in this state, because it is first in the list."), 4);
            NameBox(into, state);
            Choice(into, "Kind", KindNames, Array.IndexOf(Kinds, Json.Text(state, "kind")), i =>
            {
                state["kind"] = Kinds[i];
                // What the transitions can do follows from the kinds.
                foreach (Dictionary<string, object> t in _transitions)
                    if (!Json.Is(t, "retired")) SettleEffect(t);
                Changed();
            });
            into.Add(Make.Note("The server keeps the kind of a state that has files in it, and doesn't retire it."), 4);
            EndButton(into, state, "state");
        }

        /// <summary>Retires what the server knows, which it keeps for the history, and removes what it doesn't.</summary>
        void EndButton(Stack into, Dictionary<string, object> item, string what)
        {
            bool isNew = Json.Int(item, "id") <= 0, retired = Json.Is(item, "retired");
            into.Add(Make.Button(isNew ? "Remove this " + what : retired ? "Bring back" : "Retire this " + what, () => Later(() => End(item))), 24);
        }

        void End(Dictionary<string, object> item)
        {
            bool isState = !item.ContainsKey("from"), retired = Json.Is(item, "retired"), isNew = Json.Int(item, "id") <= 0;
            if (retired) item["retired"] = false;
            else
            {
                List<Dictionary<string, object>> gone = new List<Dictionary<string, object>>();
                if (isState)
                {
                    int id = Json.Int(item, "id");
                    gone = _transitions.Where(t => !Json.Is(t, "retired") && (Json.Int(t, "from") == id || Json.Int(t, "to") == id)).ToList();
                    if (gone.Count > 0 && !Window.Confirm(Json.Text(item, "name") + " has " + (gone.Count == 1 ? "a transition" : gone.Count + " transitions") +
                        " into or out of it: " + string.Join(", ", gone.Select(t => Json.Text(t, "name"))) + ". They go with it.", isNew ? "Remove them all" : "Retire them all"))
                        return;
                }
                gone.Add(item);
                foreach (Dictionary<string, object> one in gone)
                {
                    if (Json.Int(one, "id") > 0) one["retired"] = true;
                    else if (one.ContainsKey("from")) _transitions.Remove(one);
                    else _states.Remove(one);
                }
                if (isNew) _chosen = _states.FirstOrDefault(s => !Json.Is(s, "retired"));
            }
            _message.Text = "";
            Lists();
            Details();
        }

        /// <summary>The effects a transition between these kinds of state may have.</summary>
        static string[] Effects(string from, string to)
        {
            // A move into a released state from one that isn't has to release, or the file would have no revision.
            bool releasing = (from == "editable" || from == "locked") && to == "released";
            return releasing ? new[] { "release", "keep_revision" } : new[] { "none" };
        }

        static string EffectName(string effect)
        {
            return effect == "release" ? "Release: the next revision" : effect == "keep_revision" ? "Release again on the same revision" : "No change of revision";
        }

        void SettleEffect(Dictionary<string, object> t)
        {
            Dictionary<string, object> from = State(t["from"]), to = State(t["to"]);
            if (from == null || to == null) return;
            string[] effects = Effects(Json.Text(from, "kind"), Json.Text(to, "kind"));
            if (!effects.Contains(Json.Text(t, "effect"))) t["effect"] = effects[0];
        }

        void TransitionDetails(Stack into, Dictionary<string, object> t)
        {
            into.Add(Make.Heading("Transition"), 0);
            NameBox(into, t);
            // The retired states are offered only where one is chosen already.
            foreach (string end in new[] { "from", "to" })
            {
                string field = end;
                List<Dictionary<string, object>> states = _states.Where(s => !Json.Is(s, "retired") || Json.Int(s, "id") == Json.Int(t, field)).ToList();
                Choice(into, field == "from" ? "From state" : "To state", states.Select(s => Json.Text(s, "name")),
                    states.FindIndex(s => Json.Int(s, "id") == Json.Int(t, field)), i =>
                    {
                        t[field] = states[i]["id"];
                        SettleEffect(t);
                        Changed();
                        Later(Details);
                    });
            }
            Dictionary<string, object> from = State(t["from"]), to = State(t["to"]);
            string[] effects = from == null || to == null ? new[] { "none" } : Effects(Json.Text(from, "kind"), Json.Text(to, "kind"));
            Choice(into, "What it does to the revision", effects.Select(EffectName), Array.IndexOf(effects, Json.Text(t, "effect")), i =>
            {
                t["effect"] = effects[i];
                Changed();
            });

            into.Add(Make.Heading("Who may use it"), 20);
            into.Add(Make.Note("With no group ticked: everyone who may edit."), 4);
            List<int> groups = Json.Ints(t, "groups");
            foreach (object group in _groups)
            {
                int id = Json.Int(group, "id");
                ThemedCheckBox tick = into.Add(Make.Tick(Json.Text(group, "name").Replace("&", "&&"), groups.Contains(id)), 4);
                tick.CheckedChanged += delegate
                {
                    Ui.Guard(delegate
                    {
                        List<int> now = Json.Ints(t, "groups");
                        now.Remove(id);
                        if (tick.Checked) now.Add(id);
                        now.Sort();
                        t["groups"] = now.Cast<object>().ToArray();
                        Changed();
                    });
                };
            }
            if (_asks) Asks(into, t);
            if (_actions) Actions(into, t);
            EndButton(into, t, "transition");
        }

        void Asks(Stack into, Dictionary<string, object> t)
        {
            into.Add(Make.Heading("What it asks for"), 20);
            into.Add(Make.Note("Filled in by whoever uses the transition, and shown on the data card."), 4);
            foreach (object variable in _variables.Where(v => Json.Is(v, "set_by_transition")))
            {
                string name = Json.Text(variable, "name");
                Dictionary<string, object> ask = Json.List(t, "asks").Cast<Dictionary<string, object>>().FirstOrDefault(a => Json.Text(a, "variable") == name);
                ThemedCheckBox tick = into.Add(Make.Tick("Ask for " + name.Replace("&", "&&"), ask != null), 12);
                tick.CheckedChanged += delegate
                {
                    Ui.Guard(delegate
                    {
                        List<object> asks = Json.List(t, "asks");
                        asks.RemoveAll(a => Json.Text(a, "variable") == name);
                        if (tick.Checked)
                            asks.Add(Json.Object("variable", name, "label", name, "required", true,
                                "prefill", Json.Text(variable, "type") == "date" ? "today" : "initials"));
                        t["asks"] = asks.ToArray();
                        Changed();
                        Later(Details);
                    });
                };
                if (ask == null) continue;
                into.Add(Make.Text("Words beside the box"), 6, 0, 26);
                TextBox label = into.Add(Make.Box(Json.Text(ask, "label")), 4, 300, 26);
                label.TextChanged += delegate { Ui.Guard(delegate { ask["label"] = label.Text; Changed(); }); };
                ThemedCheckBox required = into.Add(Make.Tick("Has to be filled in", Json.Is(ask, "required")), 8, 0, 26);
                required.CheckedChanged += delegate { Ui.Guard(delegate { ask["required"] = required.Checked; Changed(); }); };
                into.Add(Make.Text("Filled in beforehand with"), 6, 0, 26);
                ComboBox prefill = into.Add(Make.Choice(PrefillNames, Math.Max(0, Array.IndexOf(Prefills, Json.Text(ask, "prefill")))), 4, 240, 26);
                prefill.SelectedIndexChanged += delegate { Ui.Guard(delegate { ask["prefill"] = Prefills[prefill.SelectedIndex]; Changed(); }); };
            }
            ThemedCheckBox comment = into.Add(Make.Tick("A comment is needed", Json.Is(t, "comment_required")), 16);
            comment.CheckedChanged += delegate { Ui.Guard(delegate { t["comment_required"] = comment.Checked; Changed(); }); };
            ThemedCheckBox other = into.Add(Make.Tick("Not by the same person who checked it", Json.Is(t, "not_by_checker")), 8);
            other.CheckedChanged += delegate { Ui.Guard(delegate { t["not_by_checker"] = other.Checked; Changed(); }); };
        }

        static readonly string[] MadeKinds = { "pdf", "step", "stl", "dxf_flat", "dxf_bend", "macro" };
        static readonly string[] MadeNames =
        {
            "PDF of a drawing", "STEP of a part or assembly", "STL of a part or assembly",
            "DXF flat pattern of sheet metal", "DXF with bend lines", "Run a macro from the vault",
        };

        static List<Dictionary<string, object>> ActionsOf(Dictionary<string, object> t)
        {
            return Json.List(t, "actions").Cast<Dictionary<string, object>>().ToList();
        }

        void Actions(Stack into, Dictionary<string, object> t)
        {
            into.Add(Make.Heading("What it makes"), 20);
            into.Add(Make.Note("Done afterwards by the add-in, on a copy. The change of state never waits for it."), 4);
            foreach (Dictionary<string, object> one in ActionsOf(t))
            {
                Dictionary<string, object> action = one;
                into.Add(Make.Text("Name"), 14);
                TextBox name = into.Add(Make.Box(Json.Text(action, "name")), 4, 300);
                name.TextChanged += delegate { Ui.Guard(delegate { action["name"] = name.Text; Changed(); }); };
                ComboBox kind = into.Add(Make.Choice(MadeNames, Math.Max(0, Array.IndexOf(MadeKinds, Json.Text(action, "kind")))), 6, 300);
                kind.SelectedIndexChanged += delegate
                {
                    Ui.Guard(delegate
                    {
                        action["kind"] = MadeKinds[kind.SelectedIndex];
                        // What the kind before could be done to may not be what this one can.
                        action.Remove("applies_to");
                        action["options"] = new Dictionary<string, object>();
                        Changed();
                        Later(Details);
                    });
                };
                if (Json.Text(action, "kind") == "stl")
                {
                    ThemedCheckBox coarse = into.Add(Make.Tick("Coarse, for a smaller file", Json.Text(Json.Get(action, "options"), "quality") == "coarse"), 8);
                    coarse.CheckedChanged += delegate
                    {
                        Ui.Guard(delegate { action["options"] = Json.Object("quality", coarse.Checked ? "coarse" : "fine"); Changed(); });
                    };
                }
                if (Json.Text(action, "kind") == "macro") Macro(into, action);
                into.Add(Make.Text("Name of the file made"), 6);
                TextBox pattern = into.Add(Make.Box(Json.Text(action, "name_pattern")), 4, 300);
                pattern.TextChanged += delegate { Ui.Guard(delegate { action["name_pattern"] = pattern.Text; Changed(); }); };
                ThemedCheckBox enabled = into.Add(Make.Tick("In use", !action.ContainsKey("enabled") || Json.Is(action, "enabled")), 8);
                enabled.CheckedChanged += delegate { Ui.Guard(delegate { action["enabled"] = enabled.Checked; Changed(); }); };
                into.Add(Make.Button("Remove this action", () => Later(() =>
                {
                    t["actions"] = ActionsOf(t).Where(a => a != action).Cast<object>().ToArray();
                    Changed();
                    Details();
                })), 8);
            }
            into.Add(Make.Button("Add an action", () => Later(() =>
            {
                List<object> actions = Json.List(t, "actions");
                actions.Add(Json.Object("name", "PDF", "kind", "pdf", "options", new Dictionary<string, object>(), "name_pattern", "{name}_R{revision}", "enabled", true));
                t["actions"] = actions.ToArray();
                Changed();
                Details();
            })), 14);
        }

        /// <summary>A macro is named by the vault file, and held to the version it has now.</summary>
        void Macro(Stack into, Dictionary<string, object> action)
        {
            object options = Json.Get(action, "options");
            string file = Json.Text(options, "file"), version = Json.Text(options, "version");
            into.Add(Make.Note(version == "" ? "Give the macro's file name in the vault. It has to be released."
                : "Runs version " + version + ". A newer one is not run until it is chosen here."), 6);
            TextBox name = into.Add(Make.Box(file), 4, 300);
            into.Add(Make.Button("Use its latest version", delegate { Window.Go(() => Latest(action, name.Text.Trim())); }), 6);
        }

        async Task Latest(Dictionary<string, object> action, string file)
        {
            if (file == "") return;
            // Newest first.
            object latest = Json.Items(await Client.Send("GET", "/files/" + Uri.EscapeDataString(file) + "/versions", null)).FirstOrDefault();
            if (latest == null) return;
            action["options"] = Json.Object("file", file, "version", Json.Int(latest, "number"), "checksum", Json.Text(latest, "checksum"));
            Changed();
            Details();
        }

        string Unused(List<Dictionary<string, object>> items, string name)
        {
            string made = name;
            for (int i = 2; items.Any(x => string.Equals(Json.Text(x, "name"), made, StringComparison.OrdinalIgnoreCase)); i++) made = name + " " + i;
            return made;
        }

        void NewState()
        {
            if (_original == null) return;
            Dictionary<string, object> state = Json.Object("id", --_new, "name", Unused(_states, "New state"), "kind", "locked", "retired", false);
            _states.Add(state);
            _chosen = state;
            Changed();
            Details();
        }

        void NewTransition()
        {
            List<object> states = LiveStates();
            if (_original == null || states.Count == 0) return;
            // From the chosen state to the one after it.
            int at = _chosen == null || _chosen.ContainsKey("from") ? 0 : Math.Max(0, states.IndexOf(_chosen));
            object from = states[at], to = states[(at + 1) % states.Count];
            Dictionary<string, object> t = Json.Object("id", --_new, "name", Unused(_transitions, "New transition"),
                "from", Json.Get(from, "id"), "to", Json.Get(to, "id"), "effect", "none", "groups", new object[0], "retired", false,
                "asks", new object[0], "comment_required", false, "not_by_checker", false, "actions", new object[0]);
            SettleEffect(t);
            _transitions.Add(t);
            _chosen = t;
            Changed();
            Details();
        }

        void Shift(List<Dictionary<string, object>> items, int by)
        {
            if (_chosen == null) return;
            int at = items.IndexOf(_chosen);
            if (at < 0) return;
            // Past the retired ones that aren't shown.
            int to = at + by;
            while (to >= 0 && to < items.Count && Json.Is(items[to], "retired") && !_showRetired.Checked) to += by;
            if (to < 0 || to >= items.Count) return;
            items.RemoveAt(at);
            items.Insert(to, _chosen);
            Changed();
            Details();
        }

        /// <summary>What the server would refuse. The same rules as it has.</summary>
        public List<string> Problems()
        {
            List<string> wrong = new List<string>();
            if (_original == null) return wrong;
            Func<object, bool> plain = x => { string n = Json.Text(x, "name"); return n != "" && n.Trim() == n && n.Length <= 64; };
            if (!_states.All(plain) || !_transitions.All(plain)) wrong.Add("Every name needs 1 to 64 characters, and no space at either end.");
            foreach (var same in _states.GroupBy(s => Json.Text(s, "name").ToLowerInvariant()).Where(g => g.Count() > 1))
                wrong.Add("Two states are called " + Json.Text(same.First(), "name") + ". Retired ones count too.");
            List<Dictionary<string, object>> states = _states.Where(s => !Json.Is(s, "retired")).ToList();
            List<Dictionary<string, object>> live = _transitions.Where(t => !Json.Is(t, "retired")).ToList();
            if (states.Count == 0) { wrong.Add("There is no state."); return wrong; }
            if (Json.Text(states[0], "kind") != "editable") wrong.Add(Json.Text(states[0], "name") + " is where files start, so it must be editable.");
            foreach (Dictionary<string, object> t in live)
            {
                Dictionary<string, object> from = State(t["from"]), to = State(t["to"]);
                string name = Json.Text(t, "name");
                if (from == null || to == null) wrong.Add(name + " leads to nowhere.");
                else if (Json.Is(from, "retired") || Json.Is(to, "retired")) wrong.Add(name + " uses a retired state.");
                else
                {
                    string[] effects = Effects(Json.Text(from, "kind"), Json.Text(to, "kind"));
                    if (!effects.Contains(Json.Text(t, "effect")))
                        wrong.Add(effects[0] == "none" ? name + " releases, so it must go from an editable or locked state to a released one."
                            : name + " leads to a released state, so it has to release.");
                }
                if (Json.List(t, "asks").Any(a => { string l = Json.Text(a, "label"); return l == "" || l.Trim() != l || l.Length > 64; }))
                    wrong.Add(name + ": the words beside each box need 1 to 64 characters.");
            }
            if (!live.Any(t => Json.Text(t, "effect") == "release")) wrong.Add("There has to be a transition that releases.");
            List<int> reached = new List<int> { Json.Int(states[0], "id") };
            for (int next = 0; next < reached.Count; next++)
                foreach (Dictionary<string, object> t in live.Where(t => Json.Int(t, "from") == reached[next]))
                    if (!reached.Contains(Json.Int(t, "to"))) reached.Add(Json.Int(t, "to"));
            foreach (Dictionary<string, object> state in states)
            {
                if (!reached.Contains(Json.Int(state, "id"))) wrong.Add("No transition leads to " + Json.Text(state, "name") + " from where files start.");
                if (Json.Text(state, "kind") == "editable" && Releases(Json.Int(state, "id"), live).Count > 1)
                    wrong.Add("From " + Json.Text(state, "name") + " a file could be released both on a new revision and on the same one.");
            }
            return wrong;
        }

        /// <summary>The kinds of release that can be reached from a state without passing through a release or obsolete.</summary>
        List<string> Releases(int state, List<Dictionary<string, object>> live)
        {
            List<int> seen = new List<int> { state };
            List<string> found = new List<string>();
            for (int next = 0; next < seen.Count; next++)
                foreach (Dictionary<string, object> t in live.Where(t => Json.Int(t, "from") == seen[next]))
                {
                    string effect = Json.Text(t, "effect");
                    if (effect != "none")
                    {
                        if (!found.Contains(effect)) found.Add(effect);
                        continue;
                    }
                    Dictionary<string, object> to = State(t["to"]);
                    string kind = to == null ? "" : Json.Text(to, "kind");
                    if ((kind == "editable" || kind == "locked") && !seen.Contains(Json.Int(t, "to"))) seen.Add(Json.Int(t, "to"));
                }
            return found;
        }

        void Buttons()
        {
            bool dirty = Dirty;
            List<string> wrong = Problems();
            _problems.Text = wrong.Count == 0 ? "" : "The server would refuse this:\r\n" + string.Join("\r\n", wrong.Take(4)) +
                (wrong.Count > 4 ? "\r\nand " + (wrong.Count - 4) + " more." : "");
            _problems.ForeColor = Theme.Warning;
            _save.Enabled = !_busy && dirty && wrong.Count == 0;
            _discard.Enabled = !_busy && dirty;
            FitBar();
        }

        public async Task Save()
        {
            if (_busy || !Dirty || Problems().Count > 0) return;
            _busy = true;
            Buttons();
            Say("Saving...", false);
            object saved;
            _details.Enabled = _left.Enabled = false;
            try { saved = await Client.Send("PUT", "/admin/workflow", Body()); }
            catch (AdminError e)
            {
                if (e.SignedOut || e.Status == 401) throw;
                // The copy here stays as it is.
                Look.Of(_theirs).Hidden = e.Status != 409;
                Say("Not saved. " + AdminWindow.Sentence(e.Message), true);
                return;
            }
            finally
            {
                _busy = false;
                _details.Enabled = _left.Enabled = true;
                Buttons();
            }
            Take(saved);
            Say("Saved.", false);
        }

        async Task Discard()
        {
            if (_busy || Dirty && !Window.Confirm("This shows the workflow as the server has it. Your changes here are lost.", "Lose changes")) return;
            await Read(true);
        }

        void ShowDrawing()
        {
            Window.Dialog("drawing", "Workflow", "Close", delegate(Stack content)
            {
                WorkflowDrawing drawing = new WorkflowDrawing(Theme) { Font = Font };
                drawing.Draw(LiveStates(), LiveTransitions(), _chosen, S);
                Look.Of(drawing).Height = (int)Math.Ceiling(drawing.Height / S);
                content.Add(drawing, 0);
            }, null, 420);
        }

        public override void Say(string message, bool wrong)
        {
            _message.Text = message;
            _message.ForeColor = wrong ? Theme.Warning : Theme.Faint;
            FitBar();
        }

        public override void Forget()
        {
            _states.Clear();
            _transitions.Clear();
            _chosen = null;
            _original = null;
            _stateList.Items.Clear();
            _transitionList.Items.Clear();
            _details.Content.Empty();
            _drawing.Draw(new List<object>(), new List<object>(), null, S);
            _problems.Text = _message.Text = "";
        }

        void FitLeft()
        {
            int width = _left.Width;
            if (width <= 0) return;
            int above = _stateButtons.Arrange(width, S), below = _transitionButtons.Arrange(width, S);
            int rest = Math.Max(0, _left.Height - above - below), first = rest * 2 / 5;
            _stateList.SetBounds(0, 0, width, first);
            _stateButtons.SetBounds(0, first, width, above);
            _transitionList.SetBounds(0, first + above, width, rest - first);
            _transitionButtons.SetBounds(0, first + above + rest - first, width, below);
        }

        /// <summary>The drawing has a column of its own when there is room for it, and a button otherwise.</summary>
        void FitSides()
        {
            _left.Width = Ui.Px(S, 325);
            bool room = Width >= Ui.Px(S, 325 + 300 + 320);
            _right.Width = Ui.Px(S, 320);
            _right.Visible = _line2.Visible = room;
            Look.Of(_show).Hidden = room;
            FitBar();
        }

        void FitBar()
        {
            int width = Width - _left.Width - (_right.Visible ? _right.Width + _line2.Width : 0) - _line.Width;
            _bar.Height = _bar.Arrange(Math.Max(1, width), S);
        }

        public override void Rescale(float s)
        {
            base.Rescale(s);
            _line.Width = _line2.Width = _rule.Height = Math.Max(1, Ui.Px(s, 1));
            FitSides();
            FitLeft();
            _details.S = s;
            _details.Refit();
            if (_original != null) Lists();
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            if (_bar != null && _show != null) Ui.Guard(delegate { FitSides(); FitLeft(); });
        }
    }
}
