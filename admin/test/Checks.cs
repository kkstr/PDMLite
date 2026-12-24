// What PDM Admin does when used: what it sends, what it refuses to send, and that nothing typed is lost.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Forms;

namespace PdmLite.Test
{
    static partial class Program
    {
        static void Is(bool good, string what)
        {
            if (good) _passed++;
            else Wrong("check", what);
        }

        /// <summary>The control after the label with these words.</summary>
        static T After<T>(Control from, string label) where T : Control
        {
            foreach (Label found in Seen<Label>(from).Where(l => l.Text == label))
            {
                Control.ControlCollection siblings = found.Parent.Controls;
                for (int i = siblings.GetChildIndex(found) + 1; i < siblings.Count; i++)
                    if (siblings[i] is T) return (T)siblings[i];
            }
            throw new InvalidOperationException("there is nothing after " + label);
        }

        static ThemedCheckBox Box(Control from, string text) { return Seen<ThemedCheckBox>(from).First(b => b.Text == text); }
        static bool Shows(Control from, string words) { return Seen<Label>(from).Any(l => l.Text.Contains(words)); }
        static bool Enabled(Control from, string button) { return Seen<ThemedButton>(from).First(b => b.Text == button).Enabled; }
        static List<string> Changes(FakeServer server, int from) { return server.Asked.Skip(from).Where(a => !a.StartsWith("GET ")).ToList(); }

        /// <summary>Answers the next dialogs: fills them in and presses their button, or cancels.</summary>
        static void Answer(AdminWindow window, bool press, Action<PdmForm> fill = null)
        {
            window.ShowForm = delegate(PdmForm form)
            {
                form.ShowInTaskbar = false;
                form.Prepare(1, Away);
                form.Show();
                Pump();
                if (fill != null) fill(form);
                if (press) Press(form, Seen<ThemedButton>(form).First(b => b.Text != "Cancel").Text);
                DialogResult result = form.DialogResult;
                form.Hide();
                return result;
            };
        }

        static void CheckAll()
        {
            Users();
            Groups();
            Variables();
            Workflows();
            Actions();
            Frame();
            Helpers();
        }

        static void Users()
        {
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, true, 1);
            window.Open("Users");
            Pump();
            Is(!Enabled(window, "Save changes"), "nothing to save at first");

            Press(window, "New user");
            After<TextBox>(window, "Username").Text = "robin";
            After<TextBox>(window, "Password, at least 8 characters").Text = "secret-made-up";
            After<TextBox>(window, "The same password again").Text = "secret-made-up";
            int asked = server.Asked.Count;
            Press(window, "Add user");
            Is(Changes(server, asked).Count == 0 && Shows(window, "There is already a user called robin."), "a name in use is not sent");
            After<TextBox>(window, "Username").Text = "jo";
            After<TextBox>(window, "The same password again").Text = "different-one";
            Press(window, "Add user");
            Is(Changes(server, asked).Count == 0 && Shows(window, "The two passwords are not the same."), "passwords that differ are not sent");
            After<TextBox>(window, "The same password again").Text = "secret-made-up";
            Press(window, "Add user");
            List<string> sent = Changes(server, asked);
            Is(sent.Count == 1 && sent[0].StartsWith("POST /admin/users ") && sent[0].Contains("\"username\":\"jo\"") && sent[0].Contains("\"groups\":[2]"), "a new user is sent, in Users");
            Is(Shows(window, "Saved.") && Shows(window, "jo"), "the new user is shown");

            After<TextBox>(window, "Full name").Text = "Jo Example";
            Is(Enabled(window, "Save changes"), "typing makes it something to save");
            server.TouchUser("jo");
            Press(window, "Save changes");
            Is(Shows(window, "Not saved.") && After<TextBox>(window, "Full name").Text == "Jo Example", "what was typed stays when someone else was first");
            Is(Seen<ThemedButton>(window).Any(b => b.Text == "Load what the server has"), "the server's can be loaded");
            Answer(window, false);
            Pick(window, "alex");
            Is(After<TextBox>(window, "Username").Text == "jo" && window.HasUnsavedChanges, "leaving what was typed asks, and Cancel stays");
            Answer(window, true);
            Press(window, "Load what the server has");
            Is(After<TextBox>(window, "Full name").Text == "" && !window.HasUnsavedChanges, "loading drops what was typed");

            After<TextBox>(window, "Full name").Text = "Jo Example";
            Press(window, "Discard changes");
            Is(After<TextBox>(window, "Full name").Text == "" && !Enabled(window, "Save changes"), "discard puts back");

            Box(window, "Can sign in").Checked = false;
            server.Fail = (method, path) => method == "PUT" ? new AdminError("there has to be an enabled administrator who can sign in", 409) : null;
            Press(window, "Save changes");
            Is(Shows(window, "Not saved. There has to be an enabled administrator who can sign in.") && !Box(window, "Can sign in").Checked, "a refusal is said, and the tick stays");
            server.Fail = null;
            Press(window, "Save changes");
            Is(Seen<ListView>(window).First().Items.Cast<ListViewItem>().Any(i => i.Text == "jo (disabled)"), "a disabled user says so");

            Pick(window, "kim");
            asked = server.Asked.Count;
            Answer(window, true, form =>
            {
                List<TextBox> boxes = Seen<TextBox>(form).ToList();
                Is(boxes.Count == 2 && boxes.All(x => x.UseSystemPasswordChar), "passwords are typed into masked boxes");
                boxes[0].Text = "another-made-up";
                boxes[1].Text = "another-made-up";
            });
            Press(window, "Set a new password...");
            List<string> set = Changes(server, asked);
            Is(set.Count == 1 && set[0].StartsWith("POST /admin/users/") && set[0].EndsWith("/password {\"password\":\"another-made-up\"}"), "another's password is sent once: " + string.Join(" | ", set));
            Pick(window, "alex");
            asked = server.Asked.Count;
            Answer(window, true, form =>
            {
                List<TextBox> boxes = Seen<TextBox>(form).ToList();
                Is(boxes.Count == 3 && boxes.All(x => x.UseSystemPasswordChar), "one's own takes the old one too");
                boxes[0].Text = "old-made-up";
                boxes[1].Text = boxes[2].Text = "another-made-up";
            });
            Press(window, "Set a new password...");
            Is(Changes(server, asked).SequenceEqual(new[] { "POST /me/password {\"old\":\"old-made-up\",\"new\":\"another-made-up\"}" }), "one's own goes to one's own: " + string.Join(" | ", Changes(server, asked)));
            asked = server.Asked.Count;
            Answer(window, true, form => { foreach (TextBox box in Seen<TextBox>(form)) box.Text = "short"; });
            Press(window, "Set a new password...");
            Is(Changes(server, asked).Count == 0, "a short password is not sent");

            Answer(window, true);
            Press(window, "Sign out");
            Is(server.Asked.Contains("POST /admin/users/1/sign-out {\"computer\":\"WORKSHOP-PC\"}") && !Shows(window, "WORKSHOP-PC\r\n") && Shows(window, "LAPTOP"), "a computer is signed out");
            Close(window);
        }

        static void Groups()
        {
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, false, 1);
            window.Open("Groups");
            Pump();
            Pick(window, "Administrators");
            Is(Seen<ThemedCheckBox>(window).Take(6).All(b => b.Checked && !b.Enabled), "Administrators' rights are fixed");
            Pick(window, "Checkers");
            Is(!Enabled(window, "Delete this group"), "a group with members can't be deleted");
            Press(window, "New group");
            After<TextBox>(window, "Name").Text = "Helpers";
            Box(window, "Edit").Checked = true;
            int asked = server.Asked.Count;
            Press(window, "Add group");
            Is(Changes(server, asked).SequenceEqual(new[] { "POST /admin/groups {\"name\":\"Helpers\",\"rights\":[\"view\",\"edit\"],\"members\":[]}" }), "a new group is sent");
            asked = server.Asked.Count;
            Answer(window, true);
            Press(window, "Delete this group");
            Is(Changes(server, asked).SequenceEqual(new[] { "DELETE /admin/groups/6" }), "an empty group is deleted");
            Close(window);
        }

        static void Variables()
        {
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, true, 1);
            window.Open("Variables");
            Pump();
            Pick(window, "Part Name");
            const string name = "Name, as shown on the data card";
            After<TextBox>(window, name).Text = "Part title";
            int asked = server.Asked.Count;
            Press(window, "Move up");
            Is(Changes(server, asked).Count == 1 && server.Asked.Any(a => a.StartsWith("POST /admin/variables/order {\"ids\":[2,1,3,")), "the order is sent");
            Is(After<TextBox>(window, name).Text == "Part title", "moving keeps what was typed");
            Press(window, "Save changes");
            Is(server.Asked.Any(a => a.StartsWith("PUT /admin/variables/2 ") && a.Contains("\"name\":\"Part title\"")), "a variable is renamed");

            Press(window, "New variable");
            After<TextBox>(window, name).Text = "Finish";
            After<ComboBox>(window, "Type").SelectedIndex = 4;
            asked = server.Asked.Count;
            Press(window, "Add variable");
            Is(Changes(server, asked).Count == 0 && Shows(window, "A list needs at least one text."), "a list without texts is not sent");
            After<TextBox>(window, "Allowed texts, one on each line").Text = "Matt\r\nGloss\r\n";
            Press(window, "Add variable");
            Is(server.Asked.Any(a => a.StartsWith("POST /admin/variables ") && a.Contains("\"values\":[\"Matt\",\"Gloss\"]") && a.Contains("\"property\":\"Finish\"")), "a list is added");

            string folder = Path.Combine(Path.GetTempPath(), "pdmlite-admin-check-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(folder);
            try
            {
                string file = PropertyFile(folder, "Example.prtprp");
                window.PickFiles = () => new[] { file };
                asked = server.Asked.Count;
                Answer(window, false);
                Press(window, "Import from property file...");
                Is(Changes(server, asked).Count == 0, "a cancelled import changes nothing");
                Answer(window, true, form => { foreach (ThemedCheckBox tick in Seen<ThemedCheckBox>(form)) tick.Checked = false; });
                Press(window, "Import from property file...");
                Is(Changes(server, asked).Count == 0, "nothing ticked, nothing sent");
                Answer(window, true, form => Box(form, "New: Sheet Gauge").Checked = false);
                Press(window, "Import from property file...");
                List<string> sent = Changes(server, asked);
                Is(sent.Count == 2 && sent.Any(a => a.Contains("Supplier Type")) && !sent.Any(a => a.Contains("Sheet Gauge")) && !sent.Any(a => a.Contains("Drawing Office")),
                    "only what is ticked is imported, and a rename is not ticked at first: " + string.Join(" | ", sent));
                Is(sent.Any(a => a.Contains("\"values\":[\"Zinc plated\",\"Powder coat\",\"Paint\"]")), "a list keeps what was in it");

                string bad = Path.Combine(folder, "Broken.prtprp");
                File.WriteAllText(bad, "<CPTemplate><Control");
                window.PickFiles = () => new[] { bad };
                asked = server.Asked.Count;
                Press(window, "Import from property file...");
                Is(Changes(server, asked).Count == 0 && Shows(window, "Broken.prtprp can't be read as a property file."), "a broken file is said");
            }
            finally { Directory.Delete(folder, true); }
            Close(window);
        }

        /// <summary>The Jobs page, and the actions on a transition.</summary>
        static void Actions()
        {
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, false, 1);
            window.Open("Jobs");
            Pump();
            int from = server.Asked.Count;
            Is(Enabled(window, "Try again"), "a job that went wrong can be tried again");
            Press(window, "Try again");
            Is(Changes(server, from).Count == 1 && server.JobTried, "trying again is sent");

            window.Open("Workflow");
            Pump();
            WorkflowPage page = (WorkflowPage)window.Current;
            Pick(window, "1  Check");
            Press(window, "Add an action");
            Is(page.Dirty && Enabled(window, "Save the workflow"), "an added action can be saved");
            from = server.Asked.Count;
            Press(window, "Save the workflow");
            Is(Changes(server, from).Count == 1 && Changes(server, from)[0].Contains("\"kind\":\"pdf\""), "the action is sent with its transition");
            Press(window, "Remove this action");
            Is(page.Dirty, "removing it is a change too");
        }

        static void Workflows()
        {
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, false, 1);
            window.Open("Workflow");
            Pump();
            WorkflowPage page = (WorkflowPage)window.Current;
            Is(!page.Dirty && page.Problems().Count == 0 && !Enabled(window, "Save the workflow"), "as loaded: nothing to save, nothing wrong");

            Pick(window, "1  Check");
            After<ComboBox>(window, "To state").SelectedIndex = 3; // Released
            Pump();
            ComboBox effect = After<ComboBox>(window, "What it does to the revision");
            Is(effect.Items.Count == 2 && !effect.Items.Cast<string>().Any(i => i.StartsWith("No change")), "into a released state a transition has to release");
            After<ComboBox>(window, "To state").SelectedIndex = 1;
            Pump();
            Is(After<ComboBox>(window, "What it does to the revision").Items.Count == 1 && !page.Dirty, "back again is as before");

            Press(window, "New state");
            Is(page.Problems().Any(p => p.Contains("No transition leads to New state")) && !Enabled(window, "Save the workflow"), "a state nothing leads to can't be saved");
            Pick(window, "1  Check");
            Press(window, "New transition");
            Pick(window, "11  New transition");
            After<ComboBox>(window, "To state").SelectedIndex = 6;
            Pump();
            Box(window, "Checkers").Checked = true;
            Box(window, "A comment is needed").Checked = true;
            Is(page.Problems().Count == 0 && Enabled(window, "Save the workflow"), "now it can be saved: " + string.Join(" | ", page.Problems()));

            server.TouchWorkflow();
            Press(window, "Save the workflow");
            Is(page.Dirty && Shows(window, "Not saved.") && Seen<ThemedButton>(window).Any(b => b.Text == "Load what the server has"), "the workflow typed stays when someone else was first");
            Answer(window, true);
            Press(window, "Load what the server has");
            Is(!page.Dirty, "loaded again");

            Press(window, "New state");
            Pick(window, "1  Check");
            Press(window, "New transition");
            Pick(window, "11  New transition");
            After<ComboBox>(window, "To state").SelectedIndex = 6;
            Pump();
            int asked = server.Asked.Count;
            Press(window, "Save the workflow");
            string put = Changes(server, asked).Single();
            Is(put.StartsWith("PUT /admin/workflow {\"changed\":2,") && put.Contains("\"id\":-") && !put.Contains("variable_id") &&
                put.Contains("\"asks\":[{\"variable\":\"Checked By\",\"label\":\"Checked by\",\"required\":true,\"prefill\":\"initials\"}"), "the whole workflow is sent: " + put);
            Is(!page.Dirty && Shows(window, "Saved."), "saved");

            Pick(window, "New state");
            Answer(window, false);
            Press(window, "Retire this state");
            Is(!page.Dirty, "retiring a state with transitions asks first");
            Answer(window, true);
            Press(window, "Retire this state");
            Is(page.Dirty && page.Problems().Count == 0, "the state and its transitions are retired: " + string.Join(" | ", page.Problems()));

            Pick(window, "3  Release");
            Press(window, "Retire this transition");
            Is(page.Problems().Contains("There has to be a transition that releases."), "a workflow has to release");
            Press(window, "Discard changes");
            Is(!page.Dirty, "discarded");

            Pick(window, "In Work");
            Press(window, "Down");
            Is(page.Problems().Any(p => p.Contains("is where files start")), "the start has to be editable");
            Close(window);
        }

        static void Frame()
        {
            FakeServer server = new FakeServer { IsAdmin = false };
            AdminWindow window = Open(server, true, 1);
            Is(Shows(window, "You are not an administrator") && !Seen<ListView>(window).Any() && server.Asked.SequenceEqual(new[] { "GET /me" }), "others are shown nothing");
            server.IsAdmin = true;
            Press(window, "Try again");
            Is(Seen<ListView>(window).Any(), "and an administrator the pages");
            server.Fail = (method, path) => new AdminError("you are not signed in", 401, true);
            window.Open("Groups");
            Pump();
            Is(Shows(window, "Your sign-in has ended") && !Seen<ListView>(window).Any(), "a sign-in that ended is said");
            server.Fail = (method, path) => new AdminError("the vault server is older than this", 404, false, true);
            Press(window, "Try again");
            Is(Shows(window, "The server is older"), "an older server is said");
            server.Fail = (method, path) => new AdminError("the vault server can't be reached");
            Press(window, "Try again");
            Is(Shows(window, "The server can't be reached"), "a server that is away is said");
            server.Fail = null;
            Press(window, "Try again");
            window.Open("History");
            Pump();
            ListView log = Seen<ListView>(window).Single();
            Is(log.Items.Count == 100 && Enabled(window, "Show older"), "the newest hundred");
            Press(window, "Show older");
            Is(log.Items.Count == 130 && !Enabled(window, "Show older") && server.Asked.Contains("GET /admin/log?limit=100&before=31"), "then the rest");
            window.Open("Vault status");
            Pump();
            Is(Shows(window, "The last backup failed: the disk is full") && Shows(window, "http://vault.example:7300"), "status shows warnings and the server");
            Close(window);
        }

        /// <summary>The real client, against a program that answers as pdm-helper does.</summary>
        static void Helpers()
        {
            HelperAdminClient client = new HelperAdminClient(Path.Combine(Path.GetDirectoryName(Application.ExecutablePath), "fake-api.exe"));
            object answer = client.Send("GET", "/me", null).Result;
            Is(Json.Text(answer, "got") == "api {\"method\":\"GET\",\"path\":\"/me\"}", "the request goes over standard input: " + Json.Text(answer, "got"));
            answer = client.Send("POST", "/admin/users", Json.Object("password", "made up \"quoted\" \u00e6")).Result;
            Is(Json.Text(answer, "got").Contains("made up \\\"quoted\\\" \u00e6"), "a password arrives as typed: " + Json.Text(answer, "got"));
            foreach (string[] refusal in new[] { new[] { "/refused", "409", "False", "False" }, new[] { "/away", "0", "False", "False" }, new[] { "/signed-out", "401", "True", "False" }, new[] { "/older", "404", "False", "True" } })
            {
                try { client.Send("GET", refusal[0], null).Wait(); Is(false, refusal[0] + " should fail"); }
                catch (AggregateException e)
                {
                    AdminError error = (AdminError)e.InnerException;
                    Is(error.Status.ToString() == refusal[1] && error.SignedOut.ToString() == refusal[2] && error.Older.ToString() == refusal[3], refusal[0]);
                }
            }
            Is(Json.Text(client.Session().Result, "got") == "session ", "session asks with no input");
        }
    }
}
