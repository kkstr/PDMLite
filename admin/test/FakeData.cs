// The variables, workflow and log of the vault in memory.
using System;
using System.Collections.Generic;
using System.Linq;

namespace PdmLite.Test
{
    public partial class FakeServer
    {
        readonly List<Dictionary<string, object>> _variables = new List<Dictionary<string, object>>();
        readonly List<Dictionary<string, object>> _states = new List<Dictionary<string, object>>();
        readonly List<Dictionary<string, object>> _transitions = new List<Dictionary<string, object>>();
        public readonly List<object> Warnings = new List<object> { "The last backup failed: the disk is full" };
        /// <summary>How many entries the log has.</summary>
        public int Entries = 130;
        int _workflowChanged = 1;

        partial void MoreData()
        {
            string[] every = { "part", "assembly", "drawing", "other" }, models = { "part", "assembly" };
            Variable("Description", "text", every, "Description");
            Variable("Part Name", "text", every, "PartName");
            Variable("Drawn By", "text", every, "DrawnBy");
            Variable("Checked By", "text", every, "CheckedBy")["set_by_transition"] = true;
            Variable("Checked Date", "date", every, "CheckedDate")["set_by_transition"] = true;
            Variable("Approved By", "text", every, "ApprovedBy")["set_by_transition"] = true;
            Variable("Approved Date", "date", every, "ApprovedDate")["set_by_transition"] = true;
            Variable("Material", "text", models, "Material")["source"] = "material";
            Dictionary<string, object> treatment = Variable("Surface Treatment", "text", models, "SurfaceTreatment");
            treatment["values"] = new List<string> { "Paint", "Zinc plated" };
            Dictionary<string, object> weight = Variable("Weight", "number", models, "Weight");
            weight["source"] = "mass";
            weight["unit"] = "kg";
            Variable("Watermark", "text", every, "Watermark")["worked_out"] = "state";
            Dictionary<string, object> old = Variable("Old Code", "text", every, "OldCode");
            old["built_in"] = false;
            old["retired"] = true;

            State(1, "in_work", "In Work", "editable");
            State(2, "checked", "Checked", "locked");
            State(3, "approved", "Approved", "locked");
            State(4, "released", "Released", "released");
            State(5, "minor_edit", "Minor Edit", "editable");
            State(6, "obsolete", "Obsolete", "obsolete");
            Transition(1, "check", "Check", 1, 2, "none", 3, Ask("Checked By", "Checked by", "initials"), Ask("Checked Date", "Checked date", "today"));
            Transition(2, "approve", "Approve", 2, 3, "none", 4, Ask("Approved By", "Approved by", "initials"), Ask("Approved Date", "Approved date", "today"));
            Transition(3, "release", "Release", 3, 4, "release", 0);
            Transition(4, "check-back", "Send back", 2, 1, "none", 0)["comment_required"] = true;
            Transition(5, "approve-back", "Send back", 3, 1, "none", 0)["comment_required"] = true;
            Transition(6, "new-revision", "New revision", 4, 1, "none", 0);
            Transition(7, "minor-edit", "Minor edit", 4, 5, "none", 0);
            Transition(8, "finish-minor-edit", "Finish minor edit", 5, 4, "keep_revision", 0, Ask("Checked By", "Checked by", "initials"), Ask("Checked Date", "Checked date", "today"));
            Transition(9, "retire", "Retire", 4, 6, "none", 0);
            Transition(10, "reinstate", "Reinstate", 6, 4, "none", 0);
        }

        Dictionary<string, object> Variable(string name, string type, string[] kinds, string property)
        {
            Dictionary<string, object> made = Json.Object("id", _variables.Count + 1, "name", name, "type", type, "unit", "", "values", new List<string>(),
                "applies_to", kinds.ToList(), "required_for_release", false, "property", property, "properties", new List<string> { property },
                "source", "property", "built_in", true, "retired", false, "changed", 1);
            _variables.Add(made);
            return made;
        }

        void State(int id, string key, string name, string kind)
        {
            _states.Add(Json.Object("id", id, "key", key, "name", name, "kind", kind, "order", id, "retired", false));
        }

        static Dictionary<string, object> Ask(string variable, string label, string prefill)
        {
            return Json.Object("variable", variable, "label", label, "required", true, "prefill", prefill);
        }

        Dictionary<string, object> Transition(int id, string key, string name, int from, int to, string effect, int group, params object[] asks)
        {
            Dictionary<string, object> made = Json.Object("id", id, "key", key, "name", name, "from", from, "to", to, "effect", effect,
                "groups", group == 0 ? new int[0] : new[] { group }, "asks", asks, "comment_required", false, "not_by_checker", false, "actions", new object[0],
                "order", id, "retired", false);
            _transitions.Add(made);
            return made;
        }

        public bool JobTried;
        object Workflow() { return Json.Object("changed", _workflowChanged, "states", _states, "transitions", _transitions); }

        /// <summary>Someone else changes the workflow or a user meanwhile.</summary>
        public void TouchWorkflow() { _workflowChanged++; }
        public void TouchUser(string name)
        {
            Dictionary<string, object> user = _users.Single(u => (string)u["username"] == name);
            user["changed"] = (int)user["changed"] + 1;
        }

        partial void More(string route, string path, object body, ref object answer)
        {
            switch (route)
            {
                case "GET /variables": answer = _variables; return;
                case "POST /admin/variables":
                {
                    Dictionary<string, object> made = Variable(Json.Text(body, "name"), Json.Text(body, "type"), new string[0], "");
                    foreach (KeyValuePair<string, object> field in (Dictionary<string, object>)body) made[field.Key] = field.Value;
                    made["built_in"] = false;
                    made["changed"] = 1;
                    answer = made;
                    return;
                }
                case "PUT /admin/variables/#":
                {
                    Dictionary<string, object> had = _variables.Single(v => (int)v["id"] == IdIn(path));
                    Unchanged(had, body);
                    int changed = (int)had["changed"] + 1;
                    foreach (KeyValuePair<string, object> field in (Dictionary<string, object>)body) had[field.Key] = field.Value;
                    had["changed"] = changed;
                    answer = had;
                    return;
                }
                case "POST /admin/variables/order":
                {
                    List<int> ids = Json.Ints(body, "ids");
                    List<Dictionary<string, object>> ordered = ids.ConvertAll(id => _variables.Single(v => (int)v["id"] == id));
                    _variables.Clear();
                    _variables.AddRange(ordered);
                    answer = _variables;
                    return;
                }
                case "GET /workflow": answer = Workflow(); return;
                case "PUT /admin/workflow":
                {
                    if (Json.Int(body, "changed") != _workflowChanged) throw Refuse(409, "someone else changed it since it was read");
                    int nextState = _states.Max(s => (int)s["id"]), nextTransition = _transitions.Max(t => (int)t["id"]);
                    Dictionary<int, int> made = new Dictionary<int, int>();
                    List<Dictionary<string, object>> states = Json.List(body, "states").Cast<Dictionary<string, object>>().ToList();
                    foreach (Dictionary<string, object> state in states)
                        if ((int)state["id"] <= 0)
                        {
                            made[(int)state["id"]] = ++nextState;
                            state["id"] = nextState;
                            state["key"] = "added_" + nextState;
                        }
                    List<Dictionary<string, object>> transitions = Json.List(body, "transitions").Cast<Dictionary<string, object>>().ToList();
                    foreach (Dictionary<string, object> t in transitions)
                    {
                        if ((int)t["id"] <= 0) { t["id"] = ++nextTransition; t["key"] = "added-" + nextTransition; }
                        foreach (string end in new[] { "from", "to" })
                            if ((int)t[end] < 0) t[end] = made[(int)t[end]];
                    }
                    _states.Clear();
                    _states.AddRange(states);
                    _transitions.Clear();
                    _transitions.AddRange(transitions);
                    _workflowChanged++;
                    answer = Workflow();
                    return;
                }
                case "GET /jobs":
                    answer = new object[]
                    {
                        Json.Object("id", 1, "file", "Bracket left.SLDPRT", "version", 4, "state", "failed", "message", "SOLIDWORKS could not open the copy, error 2.",
                            "at", "2026-01-05T09:00:00Z", "action", Json.Object("name", "STEP")),
                        Json.Object("id", 2, "file", "Workbench frame.SLDASM", "version", 2, "state", JobTried ? "waiting" : "skipped", "message", "Not sheet metal.",
                            "at", "2026-01-05T09:00:00Z", "action", Json.Object("name", "DXF")),
                    };
                    return;
                case "POST /jobs/#/again": JobTried = true; answer = Json.Object(); return;
                case "GET /warnings": answer = Warnings; return;
                case "GET /admin/log":
                {
                    int before = path.Contains("before=") ? int.Parse(path.Substring(path.IndexOf("before=") + 7)) : Entries + 1;
                    string[] what = { "added user robin in Users", "changed group Checkers: now Checkers (rights: view, edit), added robin",
                        "changed the workflow: changed transition Check, changed transition Approve, renamed state Checked to Checked by a second person", "changed variable Weight" };
                    List<object> page = new List<object>();
                    for (int id = before - 1; id > 0 && page.Count < 100; id--)
                        page.Add(Json.Object("id", id, "at", new DateTime(2026, 1, 1, 8, 0, 0, DateTimeKind.Utc).AddHours(id * 7).ToString("o"),
                            "user", id % 3 == 0 ? "robin" : "alex", "computer", "WORKSHOP-PC", "what", what[id % what.Length]));
                    answer = page;
                    return;
                }
            }
        }
    }
}
