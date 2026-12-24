// A vault server that lives in memory, for the tests and the pictures. Everything in it is made up.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading.Tasks;

namespace PdmLite.Test
{
    public partial class FakeServer : IAdminClient
    {
        /// <summary>Every request, as "METHOD path body".</summary>
        public readonly List<string> Asked = new List<string>();
        /// <summary>Set to make a request fail. Gets the method and path.</summary>
        public Func<string, string, AdminError> Fail;
        public bool IsAdmin = true;
        public int Api = 2;

        readonly List<Dictionary<string, object>> _users = new List<Dictionary<string, object>>();
        readonly List<Dictionary<string, object>> _groups = new List<Dictionary<string, object>>();
        readonly Dictionary<int, List<Dictionary<string, object>>> _computers = new Dictionary<int, List<Dictionary<string, object>>>();
        int _nextUser = 1, _nextGroup = 1;

        public FakeServer()
        {
            string[] all = { "view", "edit", "rename", "delete", "folders", "admin" };
            Group("Administrators", all, true);
            Group("Users", new[] { "view", "edit", "rename", "folders" }, true);
            Group("Checkers", new[] { "view", "edit" }, false);
            Group("Approvers", new[] { "view" }, false);
            Group("Viewers", new[] { "view" }, false);
            User("alex", "Alex Example", "AE", true, "2026-03-02T09:15:00Z", 1, 2);
            User("robin", "Robin Sample", "RS", true, "2026-03-01T16:40:00Z", 2, 3);
            User("kim", "Kim Longname-Placeholder", "KLP", true, null, 2, 4);
            User("sam", "Sam Test", "", false, "2025-11-20T08:00:00Z", 5);
            _computers[1] = new List<Dictionary<string, object>>
            {
                Json.Object("computer", "WORKSHOP-PC", "signed_in_at", "2026-02-10T08:00:00Z", "last_used", "2026-03-02T09:15:00Z"),
                Json.Object("computer", "LAPTOP", "signed_in_at", "2026-02-20T18:30:00Z", "last_used", null),
            };
            MoreData();
        }

        partial void MoreData();

        void Group(string name, string[] rights, bool builtIn)
        {
            _groups.Add(Json.Object("id", _nextGroup++, "name", name, "rights", rights.ToList(), "built_in", builtIn, "members", new List<int>(), "changed", 1));
        }

        void User(string name, string full, string initials, bool enabled, string signedIn, params int[] groups)
        {
            int id = _nextUser++;
            _users.Add(Json.Object("id", id, "username", name, "full_name", full, "initials", initials, "enabled", enabled,
                "groups", groups.ToList(), "last_sign_in", signedIn, "changed", 1));
            foreach (int group in groups) ((List<int>)_groups.Single(g => (int)g["id"] == group)["members"]).Add(id);
        }

        public Task<object> Session()
        {
            return Task.FromResult(Json.Copy(Json.Object("signed_in", true, "user", "alex", "full_name", "Alex Example", "admin", IsAdmin,
                "server", "http://vault.example:7300", "folder", @"C:\Example vault", "reachable", true, "api", Api)));
        }

        public Task<object> Send(string method, string path, object body)
        {
            TaskCompletionSource<object> done = new TaskCompletionSource<object>();
            Asked.Add(method + " " + path + (body == null ? "" : " " + Json.Write(body)));
            try
            {
                AdminError failure = Fail == null ? null : Fail(method, path);
                if (failure != null) throw failure;
                // Through JSON and back, as from the real one.
                done.SetResult(Json.Copy(Answer(method, path, body == null ? null : Json.Copy(body))));
            }
            catch (AdminError e) { done.SetException(e); }
            return done.Task;
        }

        static int IdIn(string path) { return int.Parse(Regex.Match(path, @"\d+").Value); }

        static AdminError Refuse(int status, string message) { return new AdminError(message, status); }

        static void Unchanged(Dictionary<string, object> had, object body)
        {
            if (Json.Int(body, "changed") != (int)had["changed"]) throw Refuse(409, "someone else changed it since it was read");
        }

        object Answer(string method, string path, object body)
        {
            string route = method + " " + Regex.Replace(path.Split('?')[0], @"\d+", "#");
            switch (route)
            {
                case "GET /me":
                    return Json.Object("user", "alex", "full_name", "Alex Example", "admin", IsAdmin, "api", Api);
                case "GET /admin/users": return _users;
                case "GET /admin/groups": return _groups;
                case "POST /admin/users":
                {
                    if (Json.Text(body, "password").Length < 8) throw Refuse(400, "a password needs at least 8 characters");
                    User(Json.Text(body, "username"), Json.Text(body, "full_name"), Json.Text(body, "initials"), true, null, Json.Ints(body, "groups").ToArray());
                    return _users[_users.Count - 1];
                }
                case "PUT /admin/users/#":
                {
                    Dictionary<string, object> user = _users.Single(u => (int)u["id"] == IdIn(path));
                    Unchanged(user, body);
                    foreach (string field in new[] { "username", "full_name", "initials", "enabled" })
                        if (Json.Has(body, field)) user[field] = Json.Get(body, field);
                    List<int> groups = Json.Ints(body, "groups");
                    user["groups"] = groups;
                    user["changed"] = (int)user["changed"] + 1;
                    foreach (Dictionary<string, object> group in _groups)
                    {
                        List<int> members = (List<int>)group["members"];
                        members.Remove((int)user["id"]);
                        if (groups.Contains((int)group["id"])) members.Add((int)user["id"]);
                    }
                    return user;
                }
                case "POST /admin/users/#/password": return Json.Object();
                case "POST /me/password": return Json.Object();
                case "GET /admin/users/#/computers":
                {
                    List<Dictionary<string, object>> found;
                    return _computers.TryGetValue(IdIn(path), out found) ? found : new List<Dictionary<string, object>>();
                }
                case "POST /admin/users/#/sign-out":
                    _computers[IdIn(path)].RemoveAll(c => (string)c["computer"] == Json.Text(body, "computer"));
                    return Json.Object();
                case "POST /admin/groups":
                {
                    Group(Json.Text(body, "name"), Json.Texts(body, "rights").ToArray(), false);
                    _groups[_groups.Count - 1]["members"] = Json.Ints(body, "members");
                    return _groups[_groups.Count - 1];
                }
                case "PUT /admin/groups/#":
                {
                    Dictionary<string, object> group = _groups.Single(g => (int)g["id"] == IdIn(path));
                    Unchanged(group, body);
                    group["name"] = Json.Text(body, "name");
                    group["rights"] = Json.Texts(body, "rights");
                    group["members"] = Json.Ints(body, "members");
                    group["changed"] = (int)group["changed"] + 1;
                    return group;
                }
                case "DELETE /admin/groups/#":
                    _groups.RemoveAll(g => (int)g["id"] == IdIn(path));
                    return Json.Object();
            }
            object more = null;
            More(route, path, body, ref more);
            if (more == null) throw Refuse(404, "there is no such request: " + route);
            return more;
        }

        partial void More(string route, string path, object body, ref object answer);
    }
}
