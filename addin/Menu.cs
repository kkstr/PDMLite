// PdmLite.Menu.exe: what the PDMLite menu in File Explorer runs, once for each file.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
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
            using (VaultActions actions = new VaultActions(_running, _helper, _user, _start)) actions.Do(action, new[] { path });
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
            Dialogs dialogs = new Dialogs();
            if (args.Length != 2) { dialogs.Tell("Right-click a file in the vault folder and choose PDMLite."); return 2; }
            string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
            Helper helper = new Helper(Path.Combine(folder, "pdm-helper.exe"));
            try { new MenuActions(helper, dialogs, Running(), Start).Run(args[0], args[1]); return 0; }
            catch (VaultException ex)
            {
                if (!ex.SignedOut) dialogs.Tell(ex.Message);
                else if (dialogs.Confirm(Helper.SignInOffer)) helper.OpenSignIn();
            }
            catch (Exception ex) { dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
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
