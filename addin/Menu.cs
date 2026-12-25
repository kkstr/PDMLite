// PdmLite.Menu.exe: what the PDMLite menu in File Explorer runs, once for each file. Other programs can check a file in with
// it too: see Quiet.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;

namespace PdmLite
{
    /// <summary>The add-in's actions for a file that need not be open in SOLIDWORKS.</summary>
    public class MenuActions
    {
        readonly Helper _helper;
        readonly IUser _user;
        readonly ISldWorks _running;
        readonly Func<BegunSolidWorks> _start;

        /// <summary>As VaultActions has it.</summary>
        public bool NoAuthor;

        /// <param name="running">SOLIDWORKS, or null if it isn't running.</param>
        /// <param name="start">Starts a hidden SOLIDWORKS, which is closed again afterwards.</param>
        public MenuActions(Helper helper, IUser user, ISldWorks running, Func<BegunSolidWorks> start)
        {
            _helper = helper;
            _user = user;
            _running = running;
            _start = start;
        }

        public void Run(string action, string path)
        {
            if (action == "status")
            {
                FileStatus status = _helper.Overview(new[] { path })[0];
                string text = status.State + (status.Revision == "" ? "" : ", revision " + status.Revision);
                if (status.InVault) text += "\nVersion " + status.Version + " (yours/latest)";
                if (status.PartNumber != "") text += "\nPart number " + status.PartNumber;
                if (status.HeldHere) text += "\nChecked out to you here";
                _user.Tell(status.Name + "\n\n" + text + (status.Warning == "" ? "" : "\n" + status.Warning));
                return;
            }
            using (VaultActions actions = new VaultActions(_running, _helper, _user, _start) { NoAuthor = NoAuthor }) actions.Do(action, new[] { path });
        }
    }

    /// <summary>
    /// For a program that makes files, such as a parts generator: "PdmLite.Menu.exe --quiet check-in FILE" with {comment, no_author} as
    /// JSON on standard input. With no_author true, a new file's DrawnBy stays as the program left it. It does what the Explorer menu does, without a window, and answers with one line of JSON like
    /// pdm-helper's. Only the file itself is checked in, and whatever a person would have to decide is refused.
    /// </summary>
    public class Quiet : IUser
    {
        readonly string _path, _comment;
        readonly List<string> _notes = new List<string>();

        Quiet(string path, string comment) { _path = path; _comment = comment; }

        public void Tell(string message) { _notes.Add(message); }
        public bool Confirm(string question) { throw new VaultException("Not done, because it needs an answer. Use PDMLite's own menu.\n\n" + question); }
        public bool Discard(string question, string action) { return Confirm(question); }
        public bool AskName(RelocationQuestion question) { return Confirm("A new name"); }
        public string PickStep(string about, IList<string> names) { Confirm(about); return null; }
        public string PickFile(Helper helper) { Confirm("Which file"); return null; }

        public bool Ask(FileQuestion question)
        {
            // What it uses from outside the vault folder comes along, because otherwise it can't be checked in.
            foreach (FileChoice file in question.Files) file.Ticked = file.Outside != null || string.Equals(file.Path, _path, StringComparison.OrdinalIgnoreCase);
            if (!question.Files.Exists(file => file.Ticked)) throw new VaultException(Path.GetFileName(_path) + " can't be checked in now.");
            question.Comment = _comment;
            question.KeepCheckedOut = false;
            if (question.Library != null)
                foreach (Outsider outside in question.Library.Needed(new[] { _path })) Tell(outside.Name + ": " + outside.Note + ".");
            return true;
        }

        /// <param name="running">SOLIDWORKS, or null. It is never started for this.</param>
        public static object CheckIn(Helper helper, ISldWorks running, string path, string comment, bool noAuthor)
        {
            if (VaultActions.IsCadFile(path) && running == null)
                throw new VaultException("SOLIDWORKS isn't running, and only it can read the properties of " + Path.GetFileName(path) + ".");
            Quiet user = new Quiet(path, comment);
            new MenuActions(helper, user, running, null) { NoAuthor = noAuthor }.Run("check-in", path);
            FileStatus now = helper.Overview(new[] { path })[0];
            return new { part_number = now.PartNumber, notes = user._notes };
        }

        public static int Run(Helper helper, Func<ISldWorks> running, string[] args)
        {
            object answer;
            int code = 1;
            try
            {
                if (args.Length != 3 || args[1] != "check-in") throw new VaultException("Use: --quiet check-in FILE");
                string input = new StreamReader(Console.OpenStandardInput(), Encoding.UTF8).ReadToEnd();
                Answer request;
                try { request = new Answer(new JavaScriptSerializer().DeserializeObject(input)); }
                catch (ArgumentException) { throw new VaultException("The request made no sense."); }
                string path = Path.GetFullPath(args[2]);
                // Other kinds of files don't need it, so it is left alone.
                answer = new { ok = CheckIn(helper, VaultActions.IsCadFile(path) ? running() : null, path, request.Text("comment"), request.Is("no_author")) };
                code = 0;
            }
            catch (VaultException ex)
            {
                answer = ex.SignedOut ? (object)new { error = ex.Message, signed_out = true } : new { error = ex.Message };
            }
            catch (Exception ex) { answer = new { error = "Something went wrong inside PDMLite. " + ex.Message }; }
            byte[] line = Encoding.UTF8.GetBytes(new JavaScriptSerializer().Serialize(answer) + "\n");
            using (Stream output = Console.OpenStandardOutput()) output.Write(line, 0, line.Length);
            return code;
        }
    }

    static class Menu
    {
        [STAThread]
        static int Main(string[] args)
        {
            Ui.PerMonitorProgram();
            Application.EnableVisualStyles();
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
            Application.ThreadException += delegate(object sender, System.Threading.ThreadExceptionEventArgs e) { Ui.Report(e.Exception); };
            Patient.Register();
            string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
            Helper helper = new Helper(Path.Combine(folder, "pdm-helper.exe"));
            if (args.Length > 0 && args[0] == "--quiet") return Quiet.Run(helper, Running, args);
            Dialogs dialogs = new Dialogs();
            if (args.Length != 2) { dialogs.Tell("Right-click a file in the vault folder and choose PDMLite."); return 2; }
            try { new MenuActions(helper, dialogs, Running(), Start).Run(args[0], args[1]); return 0; }
            catch (VaultException ex)
            {
                if (!ex.SignedOut) { Ui.Log("Refused or failed: " + ex); dialogs.Tell(ex.Message); }
                else if (dialogs.Confirm(Helper.SignInOffer)) helper.OpenSignIn();
            }
            catch (Exception ex) { Ui.Log(ex.ToString()); dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
            return 1;
        }

        static ISldWorks Running()
        {
            try { return (ISldWorks)Marshal.GetActiveObject("SldWorks.Application"); }
            catch (COMException) { return null; }
        }

        static BegunSolidWorks Start()
        {
            // The user may have opened it while being asked.
            ISldWorks already = Running();
            if (already != null) return new BegunSolidWorks { App = already };
            if (Process.GetProcessesByName("SLDWORKS").Length > 0)
                throw new VaultException("SOLIDWORKS is just starting. Try again once it is open.");
            ISldWorks sw = (ISldWorks)Activator.CreateInstance(Type.GetTypeFromProgID("SldWorks.Application"));
            // One that a person started is theirs, whatever it was that answered.
            bool ours = !sw.UserControl && !sw.Visible && sw.GetDocumentCount() == 0;
            if (ours)
            {
                sw.Visible = false;
                sw.UserControl = false;
            }
            for (int i = 0; i < 1200 && !sw.StartupProcessCompleted; i++) Thread.Sleep(100);
            return new BegunSolidWorks { App = sw, Ours = ours };
        }
    }

    /// <summary>
    /// SOLIDWORKS turns calls from other programs away while it is busy or shows a question. Without this they fail at once,
    /// also halfway through an action. They are made again for a minute instead.
    /// </summary>
    [ComImport, Guid("00000016-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMessageFilter
    {
        [PreserveSig] int HandleInComingCall(int type, IntPtr caller, int ticks, IntPtr info);
        [PreserveSig] int RetryRejectedCall(IntPtr callee, int ticks, int reason);
        [PreserveSig] int MessagePending(IntPtr callee, int ticks, int type);
    }

    class Patient : IMessageFilter
    {
        [DllImport("ole32.dll")]
        static extern int CoRegisterMessageFilter(IMessageFilter filter, out IMessageFilter before);

        public static void Register()
        {
            IMessageFilter before;
            CoRegisterMessageFilter(new Patient(), out before);
        }

        public int HandleInComingCall(int type, IntPtr caller, int ticks, IntPtr info) { return 0; /* Handled. */ }

        public int RetryRejectedCall(IntPtr callee, int ticks, int reason)
        {
            const int RetryLater = 2;
            return reason == RetryLater && ticks < 60000 ? 250 : -1;
        }

        public int MessagePending(IntPtr callee, int ticks, int type) { return 2; /* Go on waiting. */ }
    }
}
