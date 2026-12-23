// Groups: what their members may do, and who the members are.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class GroupsPage : ListPage
    {
        static readonly string[][] Rights =
        {
            new[] { "view", "View", "See the files and download them." },
            new[] { "edit", "Edit", "Add files, check them out and in, and undo one's own check-out." },
            new[] { "rename", "Rename and move", "Give files another name or folder." },
            new[] { "delete", "Delete", "Delete files and recover them." },
            new[] { "folders", "Folders", "Make empty folders and remove them." },
            new[] { "admin", "Administrator", "Everything in PDM Admin, and undoing other people's check-outs." },
        };

        List<object> _users = new List<object>(), _all = new List<object>();
        TextBox _name;
        Dictionary<string, ThemedCheckBox> _rights;
        Dictionary<int, ThemedCheckBox> _members;

        public GroupsPage(AdminWindow window) : base(window, "Groups", "Group", "Members")
        {
            ListButtons.Add(Make.Button("New group", New));
        }

        protected override string AddText { get { return "Add group"; } }

        protected override async Task<List<object>> Fetch()
        {
            _users = Json.Items(await Client.Send("GET", "/admin/users", null));
            return _all = Json.Items(await Client.Send("GET", "/admin/groups", null));
        }

        protected override string[] Row(object group)
        {
            return new[] { Json.Text(group, "name"), Json.List(group, "members").Count.ToString() };
        }

        protected override void Fill(Stack into, object group)
        {
            bool isNew = group == null, builtIn = Json.Is(group, "built_in");
            // The group with every right is the one whose rights can't be changed.
            bool all = builtIn && Json.Text(group, "name") == "Administrators";
            Head(into, isNew ? "New group" : Json.Text(group, "name"),
                builtIn ? "One of the two groups every vault has. It can't be renamed or deleted." : "");
            _name = Field(into, "Name", Make.Box(Json.Text(group, "name")));
            if (builtIn) Make.Fixed(_name);

            into.Add(Make.Heading("Rights"), 20);
            into.Add(Make.Note(all ? "Administrators always have every right."
                : "Who may use a step of the workflow, such as Approve, is set on the Workflow page."), 4, 520);
            List<string> has = isNew ? new List<string> { "view" } : Json.Texts(group, "rights");
            _rights = new Dictionary<string, ThemedCheckBox>();
            foreach (string[] right in Rights)
            {
                ThemedCheckBox tick = into.Add(Make.Tick(right[1], has.Contains(right[0])), 10);
                tick.Enabled = !all;
                _rights[right[0]] = tick;
                Look.Of(into.Add(Make.Note(right[2]), 0, 520)).UnderTick = true;
            }

            into.Add(Make.Heading("Members"), 20);
            _members = new Dictionary<int, ThemedCheckBox>();
            List<int> members = isNew ? new List<int>() : Json.Ints(group, "members");
            foreach (object user in _users)
            {
                int id = Json.Int(user, "id");
                string full = Json.Text(user, "full_name");
                string text = Json.Text(user, "username") + (full == "" ? "" : ", " + full) + (Json.Is(user, "enabled") ? "" : " (disabled)");
                _members[id] = into.Add(Make.Tick(text.Replace("&", "&&"), members.Contains(id)), 4);
            }

            if (isNew || builtIn) return;
            into.Add(Make.Heading("Delete"), 20);
            ThemedButton delete = Make.Button("Delete this group", delegate { Window.Go(Delete); });
            delete.Enabled = members.Count == 0;
            if (members.Count > 0) into.Add(Make.Note("To delete the group, first take out its members and save."), 4, 520);
            into.Add(delete, 6);
        }

        async Task Delete()
        {
            string name = Json.Text(Chosen, "name");
            if (!Window.Confirm("Delete the group " + name + "?", "Delete")) return;
            await Client.Send("DELETE", "/admin/groups/" + Json.Int(Chosen, "id"), null);
            await Refresh(0);
            Say(name + " is deleted.", false);
        }

        protected override string Check()
        {
            string name = _name.Text;
            if (name == "" || name.Trim() != name || name.Length > 64)
                return "A group name needs 1 to 64 characters, and no space at either end.";
            foreach (object other in _all)
                if (string.Equals(Json.Text(other, "name"), name, StringComparison.OrdinalIgnoreCase) && (Chosen == null || Json.Int(other, "id") != Json.Int(Chosen, "id")))
                    return "There is already a group called " + Json.Text(other, "name") + ".";
            return null;
        }

        protected override async Task<int> Store()
        {
            List<string> rights = new List<string>();
            foreach (KeyValuePair<string, ThemedCheckBox> tick in _rights)
                if (tick.Value.Checked) rights.Add(tick.Key);
            List<int> members = new List<int>();
            foreach (KeyValuePair<int, ThemedCheckBox> tick in _members)
                if (tick.Value.Checked) members.Add(tick.Key);
            Dictionary<string, object> body = Json.Object("name", _name.Text, "rights", rights, "members", members);
            if (Chosen == null) return Json.Int(await Client.Send("POST", "/admin/groups", body), "id");
            body["changed"] = Json.Get(Chosen, "changed");
            int id = Json.Int(Chosen, "id");
            await Client.Send("PUT", "/admin/groups/" + id, body);
            return id;
        }
    }
}
