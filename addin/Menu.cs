// PdmLite.Menu.exe: what the PDMLite menu in File Explorer runs, once for each file.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>The add-in's actions for a file that need not be open in SOLIDWORKS.</summary>
    public class MenuActions
    {
        readonly Helper _helper;
        readonly IUser _user;
        readonly ISldWorks _running;
        readonly Func<ISldWorks> _start;

        /// <param name="running">SOLIDWORKS, or null if it isn't running.</param>
        /// <param name="start">Starts a hidden SOLIDWORKS, which is closed again afterwards.</param>
        public MenuActions(Helper helper, IUser user, ISldWorks running, Func<ISldWorks> start)
        {
            _helper = helper;
            _user = user;
            _running = running;
            _start = start;
        }

        public void Run(string action, string path)
        {
            if (action == "status") { _user.Tell(Path.GetFileName(path) + "\n\n" + VaultActions.Describe(_helper, path)); return; }
            // SOLIDWORKS has to know about changes to a file that it has open.
            bool open = _running != null && _running.GetOpenDocumentByName(path) != null;
            VaultActions inside = open ? new VaultActions(_running, _helper, _user) : null;
            if (open) inside.Open(path);
            switch (action)
            {
                case "get-latest": _helper.Run("open", Path.GetFileName(path)); break;
                case "check-out":
                    if (open) inside.CheckOut(); else _helper.Run("check-out", path);
                    break;
                case "check-in":
                    if (open) inside.CheckIn(); else CheckIn(path);
                    break;
                case "undo-check-out":
                    if (open) inside.UndoCheckOut(); else UndoCheckOut(path);
                    break;
                default:
                    if (open) inside.ChangeState(action);
                    else if (_user.Confirm(VaultActions.Sentence(action) + ": " + Path.GetFileName(path) + "?"))
                        _helper.Run("change-state", path, action);
                    break;
            }
        }

        void CheckIn(string path)
        {
            string name = Path.GetFileName(path);
            // Asked before anything slow happens.
            Answer status = _helper.Run("status", path);
            bool isNew = !status.Is("in_vault");
            if (!isNew && !status.Is("held_here")) throw new VaultException(name + " is not checked out on this computer.");

            if (!VaultActions.IsCadFile(path))
            {
                string comment = _user.AskComment((isNew ? "Add " : "Check in ") + name);
                if (comment == null) return;
                Answer stored = _helper.Send(new { file = path, comment = comment, card = new Dictionary<string, string>(),
                    references = new object[0] }, "check-in");
                if (stored.Has("warning")) _user.Tell("Stored, but: " + stored.Text("warning"));
                return;
            }

            // Only SOLIDWORKS can read the properties and the list of parts.
            if (_running == null && !_user.Confirm("SOLIDWORKS has to read the properties of " + name +
                " first. It will start in the background, which can take a minute.")) return;
            ISldWorks sw = _running ?? _start();
            try
            {
                IModelDoc2 before = sw.ActiveDoc as IModelDoc2;
                VaultActions inside = new VaultActions(sw, _helper, _user);
                inside.Open(path);
                try { inside.CheckIn(); }
                finally
                {
                    sw.CloseDoc(((IModelDoc2)sw.GetOpenDocumentByName(path)).GetTitle());
                    int errors = 0;
                    if (before != null)
                        sw.ActivateDoc3(before.GetTitle(), false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
                }
            }
            finally
            {
                if (_running == null) { sw.CloseAllDocuments(true); sw.ExitApp(); }
            }
        }

        void UndoCheckOut(string path)
        {
            string name = Path.GetFileName(path);
            if (!_user.Confirm("Let go of " + name + " without storing a new version?")) return;
            if (_helper.Run("undo-check-out", path).Is("has_changes"))
                _user.Tell("Your changed copy of " + name + " is still here, but not in the vault. To go back to the vault's " +
                    "version, move or delete your copy. The vault's version then appears in its place.");
        }
    }

    static class Menu
    {
        [STAThread]
        static int Main(string[] args)
        {
            Application.EnableVisualStyles();
            Dialogs dialogs = new Dialogs();
            if (args.Length != 2) { dialogs.Tell("Right-click a file in the vault folder and choose PDMLite."); return 2; }
            string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
            Helper helper = new Helper(Path.Combine(folder, "pdm-helper.exe"));
            try { new MenuActions(helper, dialogs, Running(), Start).Run(args[0], args[1]); return 0; }
            catch (VaultException ex) { dialogs.Tell(ex.Message); }
            catch (Exception ex) { dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
            return 1;
        }

        static ISldWorks Running()
        {
            try { return (ISldWorks)Marshal.GetActiveObject("SldWorks.Application"); }
            catch (COMException) { return null; }
        }

        static ISldWorks Start()
        {
            ISldWorks sw = (ISldWorks)Activator.CreateInstance(Type.GetTypeFromProgID("SldWorks.Application"));
            sw.Visible = false;
            sw.UserControl = false;
            for (int i = 0; i < 1200 && !sw.StartupProcessCompleted; i++) Thread.Sleep(100);
            return sw;
        }
    }
}
