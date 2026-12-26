// Stands in for pdm-helper.exe while the windows are drawn: it answers with made-up files.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;

static class FakeHelper
{
    static object File(string name, string state, int latest, string folder, string number, object checkout)
    {
        string names = state == "in_work" ? "In Work" : state == "released" ? "Released" : "Minor Edit";
        return new { name = name, state = state, state_name = names, latest_version = latest, folder = folder, part_number = number,
            revision = state == "released" ? (int?)1 : null, checkout = checkout, former_names = new string[0] };
    }

    static int Main(string[] args)
    {
        Console.OutputEncoding = new UTF8Encoding(false);
        string input = new StreamReader(Console.OpenStandardInput(), Encoding.UTF8).ReadToEnd();
        JavaScriptSerializer json = new JavaScriptSerializer();
        object mine = new { user = "tester", computer = "TEST-PC" }, other = new { user = "second", computer = "LAPTOP" };
        object answer = null;
        switch (args[0])
        {
            case "overview":
                List<object> rows = new List<object>();
                foreach (string path in json.Deserialize<string[]>(input))
                {
                    string name = Path.GetFileName(path);
                    // By name, so that the same file always looks the same.
                    int kind = name.StartsWith("Bracket left") || name.StartsWith("Workbench") ? 0 : name.StartsWith("Bracket right") ? 1
                        : name.StartsWith("Leg") ? 2 : name.StartsWith("New") ? 4 : 3;
                    int i = kind;
                    rows.Add(kind == 4 ? (object)new { in_vault = false } : new
                    {
                        in_vault = true, workflow = true, missing = false, held_here = kind == 0, local_version = kind == 2 ? 1 : 3,
                        file = File(name, kind == 3 ? "released" : "in_work", 3, "Projects/Bracket", "P-0000" + (i + 1),
                            kind == 0 ? mine : kind == 1 ? other : null),
                    });
                }
                answer = rows;
                break;
            case "overwritable":
                List<object> about = new List<object>();
                foreach (string path in json.Deserialize<string[]>(input))
                    about.Add(new { version = 3, reason = Path.GetFileName(path).StartsWith("Workbench") ? null : "version 2 of \"Workbench frame.SLDASM\" uses it" });
                answer = about;
                break;
            case "session":
                answer = new { signed_in = true, initials = "tt" };
                break;
            case "details":
                answer = new
                {
                    card = new
                    {
                        part_number = "P-00001",
                        fields = new Dictionary<string, string> { { "Description", "Mounting bracket, left hand, laser cut" }, { "Material", "Plain Carbon Steel" },
                            { "Drawn By", "A Tester" }, { "Project Name", "Workbench" }, { "Surface Treatment", "Zinc plated" } },
                    },
                    versions = new object[]
                    {
                        new { number = 3, at = "2026-01-05T09:12:00Z", user = "tester", comment = "Moved the two holes 4 mm outwards",
                            overwritten = new object[] { new { at = "2026-01-05T08:30:00Z", user = "tester" } } },
                        new { number = 2, at = "2026-01-04T17:40:00Z", user = "tester", comment = "Part number added" },
                        new { number = 1, at = "2026-01-04T17:39:00Z", user = "tester", comment = "First version" },
                    },
                    where_used = new object[] { new { name = "Workbench frame.SLDASM", version = 2, quantity = 4 } },
                    exports = new object[] { new { id = 1, file = "Bracket left.SLDPRT", name = "Bracket left_R0.step", action_name = "STEP", revision = 0, at = "2026-01-05T09:00:00Z" } },
                };
                break;
            case "search":
                answer = input.Trim() == "bracket" ? new object[] { File("Bracket left.SLDPRT", "in_work", 3, "Projects/Bracket", "P-00001", null) } : new object[]
                {
                    File("Plan.pdf", "in_work", 1, "", null, null),
                    File("Bracket left.SLDPRT", "in_work", 3, "Projects/Bracket", "P-00001", null),
                    File("Bracket right.SLDPRT", "released", 2, "Projects/Bracket", "P-00002", null),
                    File("Workbench frame.SLDASM", "minor_edit", 5, "Projects/Workbench", "P-00003", null),
                    File("Workbench frame.SLDDRW", "released", 4, "Projects/Workbench", null, null),
                };
                break;
            case "api":
                if (input.Contains("/folders")) answer = new[] { "Projects", "Projects/Bracket", "Projects/Workbench", "Projects/Empty", "Templates" };
                break;
            case "sign-in":
                if (!input.Contains("wrong")) break;
                Console.Write(json.Serialize(new { error = "the password is wrong" }));
                return 0;
            case "sign-out":
                answer = new { signed_out = false, held = new[] { "Bracket left.SLDPRT", "Workbench frame.SLDASM" } };
                break;
            case "settings":
                answer = new { server = "http://vault.example:7300", folder = @"C:\PDMLite vault", add_new_files = true };
                break;
        }
        Console.Write(json.Serialize(new { ok = answer }));
        return 0;
    }
}
