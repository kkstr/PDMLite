// How the vault is doing: the server, who is signed in, and what the server warns of.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class StatusPage : Page
    {
        readonly Scroller _body;

        public StatusPage(AdminWindow window) : base(window, "Vault status")
        {
            _body = new Scroller(window.Theme) { Dock = DockStyle.Fill };
            Controls.Add(_body);
        }

        public override async Task Load()
        {
            object session = await Client.Session();
            object me = await Client.Send("GET", "/me", null);
            List<object> warnings = Json.Items(await Client.Send("GET", "/warnings", null));
            List<object> users = Json.Items(await Client.Send("GET", "/admin/users", null));
            List<object> groups = Json.Items(await Client.Send("GET", "/admin/groups", null));
            List<object> variables = Json.Items(await Client.Send("GET", "/variables", null));
            object workflow = await Client.Send("GET", "/workflow", null);

            Stack into = _body.Content;
            into.Empty();
            into.Add(Make.Heading("Warnings"), 0);
            if (warnings.Count == 0) into.Add(Make.Text("The server warns of nothing."), 6);
            foreach (object warning in warnings)
            {
                Label line = Make.Text(Convert.ToString(warning));
                line.ForeColor = Theme.Warning;
                into.Add(line, 6, 600);
            }
            into.Add(Make.Note("Backups and damage checks that failed or stopped are named here. One that was never set up is not."), 8, 600);

            into.Add(Make.Heading("Server"), 24);
            into.Add(Make.Text("Address: " + Json.Text(session, "server")), 6);
            into.Add(Make.Text("Signed in as " + Json.Text(me, "user") + (Json.Text(me, "full_name") == "" ? "" : ", " + Json.Text(me, "full_name"))), 6);
            into.Add(Make.Text("Vault folder on this computer: " + Json.Text(session, "folder")), 6);

            into.Add(Make.Heading("In this vault"), 24);
            into.Add(Make.Text(Count(users, "user", "enabled", true)), 6);
            into.Add(Make.Text(groups.Count + " groups"), 6);
            into.Add(Make.Text(Count(variables, "variable", "retired", false)), 6);
            into.Add(Make.Text(Count(Json.List(workflow, "states"), "workflow state", "retired", false)), 6);

            into.Add(Make.Button("Refresh", delegate { Window.Go(Load); }), 24);
            _body.Refit();
        }

        /// <summary>Those in use, and how many more there are.</summary>
        static string Count(List<object> all, string what, string field, bool inUse)
        {
            int used = all.FindAll(item => Json.Is(item, field) == inUse).Count, others = all.Count - used;
            return used + " " + what + (used == 1 ? "" : "s") + (others == 0 ? "" : ", and " + others + (field == "enabled" ? " disabled" : " retired"));
        }

        public override void Say(string message, bool wrong)
        {
            _body.Content.Empty();
            Label text = Make.Text(message);
            if (wrong) text.ForeColor = Theme.Warning;
            _body.Content.Add(text, 0, 600);
            _body.Content.Add(Make.Button("Try again", delegate { Window.Go(Load); }), 16);
            _body.Refit();
        }

        public override void Forget() { _body.Content.Empty(); }

        public override void Rescale(float s)
        {
            base.Rescale(s);
            _body.S = s;
            _body.Refit();
        }
    }
}
