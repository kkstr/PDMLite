using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Web.Script.Serialization;

namespace PdmLite
{
    /// <summary>A refusal or failure, in words meant for the user.</summary>
    public class VaultException : Exception
    {
        public VaultException(string message) : base(message) { }
        /// <summary>Nothing was done because nobody is signed in.</summary>
        public bool SignedOut;
        /// <summary>The server is from before what was asked of it.</summary>
        public bool Older;
    }

    /// <summary>One JSON object from the helper.</summary>
    public class Answer
    {
        readonly IDictionary<string, object> _values;

        public Answer(object value)
        {
            _values = value as IDictionary<string, object> ?? new Dictionary<string, object>();
        }

        object Get(string name)
        {
            object value;
            return _values.TryGetValue(name, out value) ? value : null;
        }

        public bool Has(string name) { return Get(name) != null; }
        public string Text(string name) { return Convert.ToString(Get(name)); }
        public int Number(string name) { return Convert.ToInt32(Get(name)); }
        public bool Is(string name) { return true.Equals(Get(name)); }
        public IEnumerable<string> Names() { return _values.Keys; }

        public List<Answer> List(string name)
        {
            List<Answer> items = new List<Answer>();
            IEnumerable values = Get(name) as IEnumerable;
            if (values != null) foreach (object value in values) items.Add(new Answer(value));
            return items;
        }

        public string[] Texts(string name)
        {
            List<string> texts = new List<string>();
            IEnumerable values = Get(name) as IEnumerable;
            if (values != null) foreach (object value in values) texts.Add(Convert.ToString(value));
            return texts.ToArray();
        }

        public Answer Part(string name) { return new Answer(Get(name)); }
    }

    /// <summary>Runs pdm-helper.exe, which does all the work with the vault and local copies.</summary>
    public class Helper
    {
        readonly string _program;

        public Helper(string program) { _program = program; }

        /// <summary>Where the helper keeps the server, the folder and the sign-in. It changes when they do.</summary>
        public static string SettingsFile
        {
            get
            {
                return Environment.GetEnvironmentVariable("PDM_HELPER_SETTINGS") ??
                    Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"PDMLite\helper.json");
            }
        }

        /// <summary>Opens the one sign-in window, which belongs to the program by the clock.</summary>
        public void OpenSignIn()
        {
            string program = Path.Combine(Path.GetDirectoryName(_program), "PdmLite.Admin.exe");
            try { Process.Start(program, "--sign-in"); }
            catch (Exception ex) { throw new VaultException("The sign-in window could not be opened: " + ex.Message); }
        }

        public const string SignInOffer = "You are signed out of the vault.\n\nSign in now?";

        public Answer Run(string command, params string[] arguments) { return new Answer(Ask(null, command, arguments)); }

        /// <summary>For a command that answers a list.</summary>
        public List<Answer> RunList(string command, params string[] arguments)
        {
            List<Answer> items = new List<Answer>();
            IEnumerable values = Ask(null, command, arguments) as IEnumerable;
            if (values != null) foreach (object value in values) items.Add(new Answer(value));
            return items;
        }

        public Answer Send(object request, string command)
        {
            return new Answer(Ask(new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Serialize(request), command));
        }

        /// <summary>What a command that takes a list of files says about each, in the order given.</summary>
        public List<Answer> About(IEnumerable<string> paths, string command)
        {
            List<Answer> rows = new List<Answer>();
            foreach (object row in (IEnumerable)Ask(new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Serialize(paths), command)) rows.Add(new Answer(row));
            return rows;
        }

        /// <summary>Where each file stands, in the order given.</summary>
        public List<FileStatus> Overview(IEnumerable<string> paths)
        {
            List<string> asked = new List<string>(paths);
            List<FileStatus> rows = new List<FileStatus>();
            string input = new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Serialize(asked);
            foreach (object row in (IEnumerable)Ask(input, "overview")) rows.Add(new FileStatus(asked[rows.Count], new Answer(row)));
            return rows;
        }

        /// <summary>A list from the server, such as its variables. Null from a server without it.</summary>
        public List<Answer> ServerList(string path)
        {
            string request = new JavaScriptSerializer().Serialize(new Dictionary<string, object> { { "method", "GET" }, { "path", path } });
            try
            {
                List<Answer> items = new List<Answer>();
                IEnumerable values = Ask(request, "api") as IEnumerable;
                if (values != null) foreach (object value in values) items.Add(new Answer(value));
                return items;
            }
            catch (VaultException ex) { if (ex.Older) return null; throw; }
        }

        public List<Answer> Search(string text)
        {
            List<Answer> files = new List<Answer>();
            foreach (object file in (IEnumerable)Ask(text, "search")) files.Add(new Answer(file));
            return files;
        }

        /// <summary>Every folder of the vault, also the empty ones. None from a server that can't say: the files name theirs.</summary>
        public List<string> Folders()
        {
            List<string> folders = new List<string>();
            string request = new JavaScriptSerializer().Serialize(new Dictionary<string, object> { { "method", "GET" }, { "path", "/folders" } });
            try
            {
                IEnumerable values = Ask(request, "api") as IEnumerable;
                if (values != null) foreach (object value in values) folders.Add(Convert.ToString(value));
            }
            catch (VaultException ex) { if (ex.SignedOut) throw; }
            return folders;
        }

        object Ask(string input, string command, params string[] arguments)
        {
            StringBuilder line = new StringBuilder(command);
            // Windows file names can't contain quotes, so quoting is all they need. They can start with a dash, so what follows
            // the "--" is never taken for an option.
            foreach (string option in arguments.Where(a => a.StartsWith("--"))) line.Append(' ').Append(option);
            if (arguments.Length > 0) line.Append(" --");
            foreach (string argument in arguments.Where(a => !a.StartsWith("--"))) line.Append(" \"").Append(argument).Append('"');

            ProcessStartInfo start = new ProcessStartInfo(_program, line.ToString())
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
                    byte[] bytes = Encoding.UTF8.GetBytes(input ?? "");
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
                throw new VaultException("The PDMLite helper could not run: " + ex.Message);
            }

            IDictionary<string, object> answer = null;
            try
            {
                answer = new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.DeserializeObject(output)
                    as IDictionary<string, object>;
            }
            catch (ArgumentException) { }
            if (answer == null) throw new VaultException("The PDMLite helper stopped without an answer.");
            if (answer.ContainsKey("error"))
                throw new VaultException(Convert.ToString(answer["error"])) { SignedOut = answer.ContainsKey("signed_out"), Older = answer.ContainsKey("older") };
            return answer["ok"];
        }
    }
}
