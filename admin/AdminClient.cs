// How PDM Admin talks to the vault: always through pdm-helper, which alone holds the key.
using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

namespace PdmLite
{
    public interface IAdminClient
    {
        /// <summary>One request, such as GET /admin/users. Gives the server's JSON, or throws AdminError.</summary>
        /// <param name="path">Without /api/v1.</param>
        /// <param name="body">Sent as JSON, or null.</param>
        Task<object> Send(string method, string path, object body);

        /// <summary>Who is signed in and to which server.</summary>
        Task<object> Session();
    }

    /// <summary>A refusal or failure, in words meant for the user. It never holds what was sent.</summary>
    public class AdminError : Exception
    {
        /// <summary>The server's status, or 0 if it was never reached.</summary>
        public readonly int Status;
        public readonly bool SignedOut, Older;

        public AdminError(string message, int status = 0, bool signedOut = false, bool older = false) : base(message)
        {
            Status = status;
            SignedOut = signedOut;
            Older = older;
        }
    }

    /// <summary>Runs pdm-helper.exe for each request. What is sent goes over standard input, never as arguments.</summary>
    public class HelperAdminClient : IAdminClient
    {
        readonly string _program;

        public HelperAdminClient(string program) { _program = program; }

        public Task<object> Send(string method, string path, object body)
        {
            Dictionary<string, object> request = new Dictionary<string, object>();
            request["method"] = method;
            request["path"] = path;
            if (body != null) request["body"] = body;
            // Made into text here, before anything the user can still change is touched by another thread.
            string input = Json.Write(request);
            return Task.Run(delegate { return Ask("api", input); });
        }

        public Task<object> Session() { return Task.Run(delegate { return Ask("session", ""); }); }

        object Ask(string command, string input)
        {
            ProcessStartInfo start = new ProcessStartInfo(_program, command)
            {
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                StandardOutputEncoding = Encoding.UTF8,
            };
            string output;
            try
            {
                using (Process process = Process.Start(start))
                {
                    byte[] bytes = Encoding.UTF8.GetBytes(input);
                    // The helper may refuse before it has read everything, such as when nobody is signed in. Its answer says why.
                    try
                    {
                        process.StandardInput.BaseStream.Write(bytes, 0, bytes.Length);
                        process.StandardInput.Close();
                    }
                    catch (IOException) { }
                    output = process.StandardOutput.ReadToEnd();
                    process.WaitForExit();
                }
            }
            catch (Exception ex)
            {
                throw new AdminError("The PDMLite helper could not run: " + ex.Message);
            }

            IDictionary<string, object> answer = null;
            try { answer = Json.Read(output) as IDictionary<string, object>; }
            catch (ArgumentException) { }
            if (answer == null) throw new AdminError("The PDMLite helper stopped without an answer.");
            if (answer.ContainsKey("error"))
                throw new AdminError(Json.Text(answer, "error"), Json.Int(answer, "status"), Json.Is(answer, "signed_out"), Json.Is(answer, "older"));
            return Json.Get(answer, "ok");
        }
    }

    /// <summary>Reading what JSON turns into: dictionaries, arrays, texts and numbers.</summary>
    public static class Json
    {
        public static object Read(string text) { return new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.DeserializeObject(text); }

        public static string Write(object value) { return new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Serialize(value); }

        /// <summary>A copy that can be changed without changing the original.</summary>
        public static object Copy(object value) { return Read(Write(value)); }

        public static object Get(object from, string name)
        {
            IDictionary<string, object> values = from as IDictionary<string, object>;
            object value;
            return values != null && values.TryGetValue(name, out value) ? value : null;
        }

        public static bool Has(object from, string name)
        {
            IDictionary<string, object> values = from as IDictionary<string, object>;
            return values != null && values.ContainsKey(name);
        }

        public static string Text(object from, string name) { return Convert.ToString(Get(from, name), CultureInfo.InvariantCulture); }

        public static int Int(object from, string name)
        {
            object value = Get(from, name);
            return value == null ? 0 : Convert.ToInt32(value, CultureInfo.InvariantCulture);
        }

        public static bool Is(object from, string name) { return true.Equals(Get(from, name)); }

        public static List<object> Items(object value)
        {
            List<object> items = new List<object>();
            IEnumerable all = value as IEnumerable;
            if (all != null && !(value is string)) foreach (object item in all) items.Add(item);
            return items;
        }

        public static List<object> List(object from, string name) { return Items(Get(from, name)); }

        public static List<int> Ints(object from, string name)
        {
            return List(from, name).ConvertAll(v => Convert.ToInt32(v, CultureInfo.InvariantCulture));
        }

        public static List<string> Texts(object from, string name)
        {
            return List(from, name).ConvertAll(v => Convert.ToString(v, CultureInfo.InvariantCulture));
        }

        /// <summary>An object to send, from names and values by turns.</summary>
        public static Dictionary<string, object> Object(params object[] pairs)
        {
            Dictionary<string, object> made = new Dictionary<string, object>();
            for (int i = 0; i < pairs.Length; i += 2) made[(string)pairs[i]] = pairs[i + 1];
            return made;
        }

        /// <summary>A time from the server, in the user's own format and time zone.</summary>
        public static string When(string at, string none = "")
        {
            DateTime time;
            return DateTime.TryParse(at, CultureInfo.InvariantCulture, DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal, out time)
                ? time.ToLocalTime().ToString("g") : none;
        }
    }
}
