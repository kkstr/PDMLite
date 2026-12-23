// Users: who may sign in, their groups, passwords and the computers they are signed in on.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace PdmLite
{
    public class UsersPage : ListPage
    {
        List<object> _groups = new List<object>(), _all = new List<object>();
        TextBox _username, _fullName, _initials, _password, _again;
        ThemedCheckBox _enabled;
        Dictionary<int, ThemedCheckBox> _ticks;
        bool _hasInitials;

        public UsersPage(AdminWindow window) : base(window, "Users", "User", "Full name")
        {
            ListButtons.Add(Make.Button("New user", New));
        }

        protected override string AddText { get { return "Add user"; } }

        protected override async Task<List<object>> Fetch()
        {
            _groups = Json.Items(await Client.Send("GET", "/admin/groups", null));
            _all = Json.Items(await Client.Send("GET", "/admin/users", null));
            // A server from before checking and approving has no initials, and would not keep them.
            _hasInitials = _all.Count > 0 && Json.Has(_all[0], "initials");
            return _all;
        }

        protected override string[] Row(object user)
        {
            return new[] { Json.Text(user, "username") + (Json.Is(user, "enabled") ? "" : " (disabled)"), Json.Text(user, "full_name") };
        }

        protected override bool Dim(object user) { return !Json.Is(user, "enabled"); }

        protected override void Fill(Stack into, object user)
        {
            bool isNew = user == null;
            Head(into, isNew ? "New user" : Json.Text(user, "username"),
                isNew ? "" : "Users are never deleted, because the history names them. Disable one who should no longer get in.");
            _username = Field(into, "Username", Make.Box(Json.Text(user, "username")));
            _fullName = Field(into, "Full name", Make.Box(Json.Text(user, "full_name")));
            _initials = null;
            if (_hasInitials)
            {
                _initials = Field(into, "Initials", Make.Box(Json.Text(user, "initials")), 90);
                _initials.CharacterCasing = CharacterCasing.Upper;
                _initials.MaxLength = 5;
                into.Add(Make.Note("Filled in for them when they check or approve a file."), 4, 520);
            }
            _enabled = null;
            if (!isNew)
            {
                _enabled = into.Add(Make.Tick("Can sign in", Json.Is(user, "enabled")), 14);
                Look.Of(into.Add(Make.Note("Without the tick the user is disabled, and is signed out everywhere when you save."), 2, 520)).UnderTick = true;
            }

            _password = _again = null;
            if (isNew)
            {
                _password = Field(into, "Password, at least 8 characters", Make.Secret());
                _again = Field(into, "The same password again", Make.Secret());
            }

            into.Add(Make.Heading("Groups"), 20);
            into.Add(Make.Note("A user may do everything that any of their groups may do."), 4, 520);
            _ticks = new Dictionary<int, ThemedCheckBox>();
            List<int> member = isNew ? new List<int>() : Json.Ints(user, "groups");
            foreach (object group in _groups)
            {
                int id = Json.Int(group, "id");
                bool ticked = isNew ? Json.Text(group, "name") == "Users" : member.Contains(id);
                _ticks[id] = into.Add(Make.Tick(Json.Text(group, "name").Replace("&", "&&"), ticked), 4);
            }
            if (isNew) return;

            into.Add(Make.Heading("Password"), 20);
            into.Add(Make.Button("Set a new password...", delegate { Window.Go(SetPassword); }), 6);

            into.Add(Make.Heading("Computers signed in"), 20);
            into.Add(Make.Note("Last signed in: " + Json.When(Json.Text(user, "last_sign_in"), "never")), 4);
            Stack computers = into.Add(new Stack(), 4, 520);
            Window.Go(delegate { return ListComputers(Json.Int(user, "id"), computers); });
        }

        async Task ListComputers(int id, Stack into)
        {
            List<object> computers = Json.Items(await Client.Send("GET", "/admin/users/" + id + "/computers", null));
            // Another user may have been chosen meanwhile.
            if (into.IsDisposed) return;
            into.Empty();
            if (computers.Count == 0) into.Add(Make.Text("None."), 4);
            foreach (object computer in computers)
            {
                string name = Json.Text(computer, "computer");
                Flow row = into.Add(new Flow(), 8);
                row.Add(Make.Text(name + "\r\nSigned in " + Json.When(Json.Text(computer, "signed_in_at"), "?") +
                    "\r\nLast used " + Json.When(Json.Text(computer, "last_used"), "never")), 250);
                row.Add(Make.Button("Sign out", delegate { Window.Go(delegate { return SignOut(id, name, into); }); }));
            }
            Details.Refit();
        }

        async Task SignOut(int id, string computer, Stack into)
        {
            if (!Window.Confirm("Sign " + computer + " out? Whoever uses it has to sign in again. Files checked out there stay checked out.", "Sign out")) return;
            await Client.Send("POST", "/admin/users/" + id + "/sign-out", Json.Object("computer", computer));
            Say(computer + " is signed out.", false);
            await ListComputers(id, into);
        }

        async Task SetPassword()
        {
            object user = Chosen;
            string name = Json.Text(user, "username");
            // One's own is changed with the old one, and this computer stays signed in.
            bool own = name == Json.Text(Window.Me, "user");
            TextBox old = Make.Secret(), first = Make.Secret(), second = Make.Secret();
            string before = null;
            // Taken while the window is still there: what was in its boxes is gone once it is.
            string password = null;
            bool ok = Window.Dialog("password", "New password for " + name, "Set password", delegate(Stack content)
            {
                if (own)
                {
                    content.Add(Make.Text("Your password now"), 0);
                    content.Add(old, 4);
                }
                content.Add(Make.Text("New password, at least 8 characters"), own ? 12 : 0);
                content.Add(first, 4);
                content.Add(Make.Text("The same password again"), 12);
                content.Add(second, 4);
                content.Add(Make.Note(own ? "You stay signed in here, and are signed out on your other computers." : name + " is signed out everywhere and signs in with the new password."), 12);
            }, delegate
            {
                string problem = own && old.Text == "" ? "Type your password as it is now." : PasswordProblem(first.Text, second.Text);
                if (problem == null)
                {
                    before = old.Text;
                    password = first.Text;
                }
                return problem;
            });
            if (!ok || password == null) return;
            if (own) await Client.Send("POST", "/me/password", Json.Object("old", before, "new", password));
            else await Client.Send("POST", "/admin/users/" + Json.Int(user, "id") + "/password", Json.Object("password", password));
            // The server counts this as a change of the user. Read again, unless something is being typed.
            if (!Dirty) await Refresh(Json.Int(user, "id"));
            Say("The password is set.", false);
        }

        static string PasswordProblem(string first, string second)
        {
            if (first.Length < 8) return "The password needs at least 8 characters.";
            return first == second ? null : "The two passwords are not the same.";
        }

        protected override string Check()
        {
            string name = _username.Text;
            if (name == "" || name.Trim() != name || name.Length > 64)
                return "A username needs 1 to 64 characters, and no space at either end.";
            foreach (object other in _all)
                if (string.Equals(Json.Text(other, "username"), name, StringComparison.OrdinalIgnoreCase) && (Chosen == null || Json.Int(other, "id") != Json.Int(Chosen, "id")))
                    return "There is already a user called " + Json.Text(other, "username") + ".";
            if (_initials != null)
                foreach (char letter in _initials.Text)
                    if (!char.IsLetter(letter)) return "Initials are 1 to 5 letters.";
            return _password == null ? null : PasswordProblem(_password.Text, _again.Text);
        }

        protected override async Task<int> Store()
        {
            List<int> groups = new List<int>();
            foreach (KeyValuePair<int, ThemedCheckBox> tick in _ticks)
                if (tick.Value.Checked) groups.Add(tick.Key);
            Dictionary<string, object> body = Json.Object("username", _username.Text, "full_name", _fullName.Text, "groups", groups);
            if (_initials != null) body["initials"] = _initials.Text;
            if (Chosen == null)
            {
                body["password"] = _password.Text;
                object made = await Client.Send("POST", "/admin/users", body);
                _password.Clear();
                _again.Clear();
                return Json.Int(made, "id");
            }
            body["enabled"] = _enabled.Checked;
            body["changed"] = Json.Get(Chosen, "changed");
            int id = Json.Int(Chosen, "id");
            await Client.Send("PUT", "/admin/users/" + id, body);
            return id;
        }
    }
}
