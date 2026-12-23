// The variables of data cards: their order, what each is read from, and which files have it.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class VariablesPage : ListPage
    {
        static readonly string[] Types = { "text", "number", "date", "yes_no", "list" };
        static readonly string[] TypeNames = { "Text", "Number", "Date", "Yes or no", "List" };
        static readonly string[] Sources = { "property", "mass", "material" };
        static readonly string[] SourceNames = { "A custom property", "The mass of the model, in kg", "The material of the model" };
        public static readonly string[] Kinds = { "part", "assembly", "drawing", "other" };
        public static readonly string[] KindNames = { "Parts", "Assemblies", "Drawings", "Other files" };

        List<object> _all = new List<object>();
        TextBox _name, _unit, _values, _properties;
        ComboBox _type, _source;
        ThemedCheckBox[] _applies;
        ThemedCheckBox _required, _retired;

        public VariablesPage(AdminWindow window) : base(window, "Variables", "Variable", "Type")
        {
            ListButtons.Add(Make.Button("New variable", New));
            // Up and down stay side by side, on a line of their own.
            Look.Of(ListButtons.Add(Make.Button("Move up", delegate { Window.Go(delegate { return Shift(-1); }); }))).NewLine = true;
            ListButtons.Add(Make.Button("Move down", delegate { Window.Go(delegate { return Shift(1); }); }));
            Look.Of(ListButtons.Add(Make.Button("Import from property file...", delegate { Window.Go(Import); }))).NewLine = true;
        }

        protected override string AddText { get { return "Add variable"; } }

        protected override async Task<List<object>> Fetch()
        {
            return _all = Json.Items(await Client.Send("GET", "/variables", null));
        }

        public static string TypeName(string type)
        {
            int at = Array.IndexOf(Types, type);
            return at < 0 ? type : TypeNames[at];
        }

        protected override string[] Row(object variable)
        {
            return new[] { Json.Text(variable, "name") + (Json.Is(variable, "retired") ? " (retired)" : ""), TypeName(Json.Text(variable, "type")) };
        }

        protected override bool Dim(object variable) { return Json.Is(variable, "retired"); }

        /// <summary>The properties a variable is read from, also from a server that knows of only one.</summary>
        public static List<string> PropertiesOf(object variable)
        {
            List<string> all = Json.Texts(variable, "properties");
            if (all.Count == 0 && Json.Text(variable, "property") != "") all.Add(Json.Text(variable, "property"));
            return all;
        }

        protected override void Fill(Stack into, object variable)
        {
            bool isNew = variable == null, builtIn = Json.Is(variable, "built_in"), byWorkflow = Json.Is(variable, "set_by_transition");
            string workedOut = Json.Text(variable, "worked_out");
            string about = builtIn ? "Every vault has this one. Its type stays, and it can be retired but not deleted." : "";
            if (byWorkflow) about = "Only a step of the workflow fills this in. It can't be typed on a data card.";
            if (workedOut != "") about = "The vault works this out from the " + workedOut + " of the file. It can't be typed.";
            Head(into, isNew ? "New variable" : Json.Text(variable, "name"), about);
            _name = Field(into, "Name, as shown on the data card", Make.Box(Json.Text(variable, "name")));

            string type = isNew ? "text" : Json.Text(variable, "type");
            _type = null;
            into.Add(Make.Text("Type"), 14);
            if (builtIn) into.Add(Make.Note(TypeName(type)), 4);
            else _type = into.Add(Make.Choice(TypeNames, Array.IndexOf(Types, type)), 4, 220);
            _unit = Field(into, "Unit, shown after a number (such as kg)", Make.Box(Json.Text(variable, "unit")), 160);

            Label valuesLabel = into.Add(Make.Text(""), 14);
            _values = into.Add(Make.Lines(Json.Texts(variable, "values"), 96), 4, 360);
            Label valuesNote = into.Add(Make.Note(""), 4, 520);
            Action values = delegate
            {
                string chosen = _type == null ? type : Types[_type.SelectedIndex];
                bool list = chosen == "list", text = chosen == "text";
                valuesLabel.Text = list ? "Allowed texts, one on each line" : "Suggested texts, one on each line";
                valuesNote.Text = list ? "Only these can be chosen." : "Offered in a list. Anything else can be typed too.";
                Look.Of(valuesLabel).Hidden = Look.Of(_values).Hidden = Look.Of(valuesNote).Hidden = !(list || text) || workedOut != "" || byWorkflow;
                Details.Refit();
            };
            if (_type != null) _type.SelectedIndexChanged += delegate { Ui.Guard(values); };

            _properties = Field(into, "SOLIDWORKS properties, one on each line", Make.Lines(PropertiesOf(variable), 72));
            into.Add(Make.Note("Tried from the top, and the first with something in it is used. Left empty: the name."), 4, 520);
            string source = isNew ? "property" : Json.Text(variable, "source");
            _source = Field(into, "Read from", Make.Choice(SourceNames, Math.Max(0, Array.IndexOf(Sources, source))), 260);

            into.Add(Make.Heading("Files that have it"), 20);
            List<string> applies = isNew ? Kinds.ToList() : Json.Texts(variable, "applies_to");
            _applies = new ThemedCheckBox[Kinds.Length];
            for (int i = 0; i < Kinds.Length; i++) _applies[i] = into.Add(Make.Tick(KindNames[i], applies.Contains(Kinds[i])), 4);

            _required = null;
            _retired = null;
            if (!byWorkflow && workedOut == "")
                _required = into.Add(Make.Tick("Must be filled in before a file is released", Json.Is(variable, "required_for_release")), 20);
            if (!isNew && !byWorkflow)
            {
                _retired = into.Add(Make.Tick("Retired: no longer used", Json.Is(variable, "retired")), 20);
                Look.Of(into.Add(Make.Note("Values already stored are kept, and old versions still show them."), 2, 520)).UnderTick = true;
            }
            values();
        }

        protected override string Check()
        {
            string name = _name.Text;
            if (name == "" || name.Trim() != name || name.Length > 64)
                return "A variable name needs 1 to 64 characters, and no space at either end.";
            foreach (string own in new[] { "Part Number", "Revision", "State", "Release Date" })
                if (string.Equals(own, name, StringComparison.OrdinalIgnoreCase)) return "The vault fills " + own + " itself, so no variable can have that name.";
            foreach (object other in _all)
                if (string.Equals(Json.Text(other, "name"), name, StringComparison.OrdinalIgnoreCase) && (Chosen == null || Json.Int(other, "id") != Json.Int(Chosen, "id")))
                    return "There is already a variable called " + Json.Text(other, "name") + ".";
            string type = _type == null ? Json.Text(Chosen, "type") : Types[_type.SelectedIndex];
            List<string> values = Make.LinesOf(_values);
            if (type == "list" && values.Count == 0) return "A list needs at least one text.";
            if ((type == "list" || type == "text") && values.Distinct().Count() != values.Count) return "The same text is in the list twice.";
            if (values.Concat(Make.LinesOf(_properties)).Concat(new[] { _unit.Text }).Any(text => text.Length > 200))
                return "A unit, property or list text can be at most 200 characters.";
            return null;
        }

        protected override async Task<int> Store()
        {
            string type = _type == null ? Json.Text(Chosen, "type") : Types[_type.SelectedIndex];
            List<string> properties = Make.LinesOf(_properties);
            if (properties.Count == 0) properties.Add(_name.Text);
            Dictionary<string, object> body = Chosen == null ? new Dictionary<string, object>() : (Dictionary<string, object>)Json.Copy(Chosen);
            body["name"] = _name.Text;
            body["type"] = type;
            body["unit"] = _unit.Text.Trim();
            body["values"] = type == "list" || type == "text" ? Make.LinesOf(_values) : new List<string>();
            body["property"] = properties[0];
            body["properties"] = properties;
            body["source"] = Sources[_source.SelectedIndex];
            body["applies_to"] = Kinds.Where((kind, i) => _applies[i].Checked).ToList();
            body["required_for_release"] = _required != null && _required.Checked;
            if (Chosen == null) return Json.Int(await Client.Send("POST", "/admin/variables", body), "id");
            body["retired"] = _retired != null && _retired.Checked;
            int id = Json.Int(Chosen, "id");
            await Client.Send("PUT", "/admin/variables/" + id, body);
            return id;
        }

        async Task Shift(int by)
        {
            if (Chosen == null) return;
            List<int> ids = _all.ConvertAll(v => Json.Int(v, "id"));
            int at = ids.IndexOf(Json.Int(Chosen, "id")), to = at + by;
            if (at < 0 || to < 0 || to >= ids.Count) return;
            int id = ids[at];
            ids.RemoveAt(at);
            ids.Insert(to, id);
            await Client.Send("POST", "/admin/variables/order", Json.Object("ids", ids));
            // Only the list is read again, so that what is being typed about one stays.
            await RefreshList();
            Say("The order is saved.", false);
        }

        async Task Import()
        {
            if (!MayLeave()) return;
            string[] files = Window.PickFiles();
            if (files == null || files.Length == 0) return;
            ImportPlan plan;
            _all = Json.Items(await Client.Send("GET", "/variables", null));
            try { plan = ImportPlan.Make(files, _all); }
            catch (ImportError e) { Say(e.Message, true); return; }

            List<ThemedCheckBox> ticks = new List<ThemedCheckBox>();
            bool go = Window.Dialog("import", "Import from property file", "Import what is ticked", delegate(Stack content)
            {
                content.Add(Make.Text(plan.Changes.Count == 0 ? "There is nothing to change." : "Nothing changes until you press Import. Untick what you don't want."), 0);
                foreach (ImportChange change in plan.Changes)
                {
                    ThemedCheckBox tick = content.Add(Make.Tick(change.Title.Replace("&", "&&"), change.Ticked), 14);
                    ticks.Add(tick);
                    Look.Of(content.Add(Make.Note(change.Details), 2)).UnderTick = true;
                }
                if (plan.Skipped.Count == 0) return;
                content.Add(Make.Heading("Left as it is"), 20);
                foreach (string skipped in plan.Skipped) content.Add(Make.Note(skipped), 4);
            }, delegate { return ticks.Count == 0 || ticks.Any(t => t.Checked) ? null : "Nothing is ticked."; }, 620);
            if (!go || plan.Changes.Count == 0) return;

            int done = 0;
            string failed = null;
            // One variable may have two changes, such as a new name of its own. They are sent as one.
            foreach (ImportJob job in plan.Jobs(ticks.ConvertAll(t => t.Checked)))
            {
                try
                {
                    if (job.Id == 0) await Client.Send("POST", "/admin/variables", job.Body);
                    else await Client.Send("PUT", "/admin/variables/" + job.Id, job.Body);
                    done++;
                }
                catch (AdminError e)
                {
                    if (e.SignedOut || e.Status == 401) throw;
                    failed = job.Name + ": " + AdminWindow.Sentence(e.Message);
                    break;
                }
            }
            await Refresh(Chosen == null ? 0 : Json.Int(Chosen, "id"));
            string count = done == 1 ? "1 variable was saved." : done + " variables were saved.";
            Say(failed == null ? count : count + " Then it stopped at " + failed, failed != null);
        }
    }
}
