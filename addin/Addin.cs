// PDMLite add-in. Written in C# 5 so that the compiler built into Windows can build it.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;
using SolidWorks.Interop.swpublished;

namespace PdmLite
{
    /// <summary>Loads into SOLIDWORKS and adds the PDMLite menu, toolbar tab and side panel.</summary>
    [ComVisible(true)]
    [Guid(AddinGuid)]
    [ProgId("PdmLite.Addin")]
    [ClassInterface(ClassInterfaceType.AutoDispatch)]
    public class Addin : ISwAddin
    {
        // setup.ps1 registers the same GUID with SOLIDWORKS.
        public const string AddinGuid = "3E1D6F0B-94C7-4E0A-8B52-7F6A2C9D1E58";
        const int CommandGroupId = 7302;

        SldWorks _sw;
        ICommandManager _commands;
        ITaskpaneView _pane;
        SidePanel _panel;
        Helper _helper;
        Dialogs _dialogs;
        VaultActions _actions;
        ExportRunner _exports;
        /// <summary>The drawings listened to, which also keeps the delegates alive.</summary>
        readonly Dictionary<object, DrawingWatch> _drawings = new Dictionary<object, DrawingWatch>();
        /// <summary>For what has to wait until SOLIDWORKS is done.</summary>
        Control _poster;
        /// <summary>Whether a command of ours is at work, which writes into files itself.</summary>
        bool _busy, _filling;

        public bool ConnectToSW(object ThisSW, int Cookie)
        {
            try
            {
                _sw = (SldWorks)ThisSW;
                _sw.SetAddinCallbackInfo2(0, this, Cookie);
                string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
                _helper = new Helper(Path.Combine(folder, "pdm-helper.exe"));
                _dialogs = new Dialogs(IsDark, MainWindow);
                _actions = new VaultActions(_sw, _helper, _dialogs);
                _commands = _sw.GetCommandManager(Cookie);
                AddMenu();
                AddPanel();
                _sw.ActiveModelDocChangeNotify += Refresh;
                _sw.FileCloseNotify += FileClosed;
                _poster = new Control();
                IntPtr made = _poster.Handle; // So that it can be posted to.
                _sw.ActiveModelDocChangeNotify += Activated;
                Activated();
                _exports = new ExportRunner(_sw, _helper);
                Refresh();
                return true;
            }
            catch (Exception ex)
            {
                MessageBox.Show("PDMLite could not start.\n\n" + ex, "PDMLite");
                return false;
            }
        }

        public bool DisconnectFromSW()
        {
            if (_sw != null)
            {
                _sw.ActiveModelDocChangeNotify -= Refresh;
                _sw.FileCloseNotify -= FileClosed;
                _sw.ActiveModelDocChangeNotify -= Activated;
            }
            foreach (DrawingWatch watch in new List<DrawingWatch>(_drawings.Values)) watch.Stop();
            _drawings.Clear();
            if (_poster != null) _poster.Dispose();
            _poster = null;
            if (_exports != null) _exports.Dispose();
            _exports = null;
            if (_pane != null) _pane.DeleteView();
            if (_panel != null) _panel.Dispose();
            if (_commands != null) _commands.RemoveCommandGroup2(CommandGroupId, true);
            _pane = null;
            _panel = null;
            _commands = null;
            _sw = null;
            return true;
        }

        /// <summary>The menu and the toolbar tab. An icon's number is its place in Icons.Commands.</summary>
        static readonly string[] Items =
        {
            "Check out", "CheckOut", "check-out", "Check in", "CheckIn", "check-in",
            "Undo check-out", "UndoCheckOut", "undo-check-out", "Get latest version", "GetLatest", "get-latest",
            "Change state", "ChangeState", "change-state",
            "Rename or move", "RenameOrMove", "rename",
            "Open from vault", "OpenFromVault", "open", "Show in File Explorer", "ShowInExplorer", "show",
            "Refresh", "RefreshPanel", "refresh", "Settings", "Settings", "settings"
        };

        void AddMenu()
        {
            int errors = 0;
            ICommandGroup group = _commands.CreateCommandGroup2(CommandGroupId, "PDMLite", "PDMLite", "PDMLite", -1, true, ref errors);
            if (group == null) throw new InvalidOperationException("SOLIDWORKS refused the menu, code " + errors + ".");
            string folder = Path.Combine(Path.GetTempPath(), "PDMLite icons");
            int[] sizes = { 20, 32, 40, 64, 96, 128 };
            group.IconList = Icons.Save(folder, "commands", Icons.Commands, sizes);
            group.MainIconList = Icons.Save(folder, "main", new[] { "vault" }, sizes);
            group.HasMenu = true;
            group.HasToolbar = true;
            group.ShowInDocumentType =
                (int)swDocTemplateTypes_e.swDocTemplateTypeNONE | (int)swDocTemplateTypes_e.swDocTemplateTypePART |
                (int)swDocTemplateTypes_e.swDocTemplateTypeASSEMBLY | (int)swDocTemplateTypes_e.swDocTemplateTypeDRAWING;
            Dictionary<string, int> places = new Dictionary<string, int>();
            for (int i = 0; i < Items.Length; i += 3)
            {
                int icon = Array.IndexOf(Icons.Commands, Items[i + 2]);
                // SOLIDWORKS asks CanX whether to grey out the button for X.
                string enable = Items[i + 2] == "open" || Items[i + 2] == "refresh" || Items[i + 2] == "settings" ? "" : "Can" + Items[i + 1];
                places[Items[i + 2]] = group.AddCommandItem2(Items[i], -1, Items[i], Items[i], icon < 0 ? Array.IndexOf(Icons.Commands, "release") : icon,
                    Items[i + 1], enable, i / 3 + 1, (int)(swCommandItemType_e.swMenuItem | swCommandItemType_e.swToolbarItem));
            }
            if (!group.Activate()) throw new InvalidOperationException("SOLIDWORKS did not show the menu.");

            foreach (int type in new[] { (int)swDocumentTypes_e.swDocPART, (int)swDocumentTypes_e.swDocASSEMBLY, (int)swDocumentTypes_e.swDocDRAWING })
            {
                // Made again each time, because one kept from an older PDMLite would hold the wrong buttons.
                CommandTab tab = _commands.GetCommandTab(type, "PDMLite");
                if (tab != null) _commands.RemoveCommandTab(tab);
                tab = _commands.AddCommandTab(type, "PDMLite");
                if (tab == null) continue; // The menu has everything too.
                AddButtons(group, places, tab, true, "check-out", "check-in", "undo-check-out", "get-latest");
                // One button, because the workflow says what the changes are called and which are possible.
                AddButtons(group, places, tab, true, "change-state");
                AddButtons(group, places, tab, false, "open", "rename", "show");
            }
        }

        static void AddButtons(ICommandGroup group, Dictionary<string, int> places, CommandTab tab, bool large, params string[] commands)
        {
            int[] ids = new int[commands.Length], styles = new int[commands.Length];
            for (int i = 0; i < commands.Length; i++)
            {
                ids[i] = group.get_CommandID(places[commands[i]]);
                styles[i] = (int)(large ? swCommandTabButtonTextDisplay_e.swCommandTabButton_TextBelow
                    : swCommandTabButtonTextDisplay_e.swCommandTabButton_TextHorizontal);
            }
            tab.AddCommandTabBox().AddCommands(ids, styles);
        }

        bool IsDark()
        {
            object colours;
            return _sw != null &&
                _sw.GetInterfaceBrightnessThemeColors(out colours) == (int)swInterfaceBrightnessTheme_e.swInterfaceBrightnessTheme_Dark;
        }

        /// <summary>SOLIDWORKS' own window, so that dialogs open over it.</summary>
        IntPtr MainWindow()
        {
            IFrame frame = _sw == null ? null : _sw.Frame() as IFrame;
            return frame == null ? IntPtr.Zero : new IntPtr(frame.GetHWndx64());
        }

        void AddPanel()
        {
            try
            {
                int[] sizes = { 20, 32, 40, 64, 96, 128 };
                _pane = _sw.CreateTaskpaneView3(Icons.Save(Path.Combine(Path.GetTempPath(), "PDMLite icons"), "panel", new[] { "vault" }, sizes), "PDMLite");
                _panel = new SidePanel(_helper, IsDark(), Command);
                _pane.DisplayWindowFromHandlex64(_panel.Handle.ToInt64());
            }
            catch (Exception ex)
            {
                // Everything is in the menu too, so the add-in is still usable without the panel.
                _panel = null;
                MessageBox.Show("The PDMLite panel could not be shown. Use Tools > PDMLite instead.\n\n" + ex.Message, "PDMLite");
            }
        }

        int Refresh()
        {
            if (_panel == null) return 0;
            try
            {
                FileNode tree = _actions.ActiveTree();
                _panel.ShowFiles(tree, tree == null ? new HashSet<string>() : _actions.Unsaved(PathsOf(tree)));
            }
            catch (Exception) { } // Called by SOLIDWORKS, and only the panel's content is at stake.
            return 0;
        }

        static List<string> PathsOf(FileNode tree)
        {
            List<string> paths = new List<string>();
            foreach (FileNode file in tree.PartsFirst()) paths.Add(file.Path);
            return paths;
        }

        /// <summary>Waits until SOLIDWORKS is done with what it is telling us about.</summary>
        void Later() { if (_panel != null) _panel.BeginInvoke((Action)delegate { Ui.Guard(delegate { Refresh(); }); }); }

        int FileClosed(string name, int reason) { Later(); return 0; } // The last file closing isn't a change of active file.

        int Activated() { FillLater(); return 0; }

        /// <summary>Fills the title block of the drawing in front, once SOLIDWORKS is done with what it is telling us about.</summary>
        void FillLater()
        {
            try { if (_poster != null) _poster.BeginInvoke((Action)FillActive); }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
        }

        void FillActive()
        {
            try
            {
                IModelDoc2 doc = _sw == null ? null : _sw.ActiveDoc as IModelDoc2;
                // One that isn't shown is a copy that is being worked on, not a drawing of the user's.
                if (!(doc is IDrawingDoc) || !doc.Visible) return;
                if (!_drawings.ContainsKey(doc)) _drawings[doc] = new DrawingWatch(this, doc);
                Fill(doc);
            }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
        }

        /// <summary>Called by SOLIDWORKS, also while it saves, so it shows nothing and lets no exception out.</summary>
        void Fill(IModelDoc2 doc)
        {
            if (_busy || _filling || _sw == null) return;
            _filling = true;
            try { new CadFile(_sw, doc).FillTitleBlock(); }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
            finally { _filling = false; }
        }

        /// <summary>Listens to one drawing until it is closed, so that its title block follows its models.</summary>
        class DrawingWatch
        {
            readonly Addin _addin;
            readonly IModelDoc2 _doc;
            readonly DrawingDoc _events;

            public DrawingWatch(Addin addin, IModelDoc2 doc)
            {
                _addin = addin;
                _doc = doc;
                _events = (DrawingDoc)doc;
                _events.FileSaveNotify += Saving;
                _events.FileSaveAsNotify2 += Saving;
                _events.ViewNewNotify2 += ViewAdded;
                _events.DestroyNotify2 += Closing;
            }

            public void Stop()
            {
                try
                {
                    _events.FileSaveNotify -= Saving;
                    _events.FileSaveAsNotify2 -= Saving;
                    _events.ViewNewNotify2 -= ViewAdded;
                    _events.DestroyNotify2 -= Closing;
                }
                catch (Exception ex) { Ui.Log(ex.ToString()); }
            }

            // Before the file is written, so that the values are in it.
            int Saving(string name) { _addin.Fill(_doc); return 0; }

            int ViewAdded(object view) { _addin.FillLater(); return 0; }

            int Closing(int how)
            {
                Stop();
                _addin._drawings.Remove(_doc);
                return 0;
            }
        }

        /// <summary>An exception must never escape into SOLIDWORKS.</summary>
        void Run(Action action)
        {
            Cursor.Current = Cursors.WaitCursor;
            bool busy = _busy;
            _busy = true;
            try { action(); }
            catch (VaultException ex) { Failed(ex); }
            catch (Exception ex) { Ui.Log(ex.ToString()); _dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
            finally { _busy = busy; }
            Cursor.Current = Cursors.Default;
            Refresh();
        }

        void Failed(VaultException failure)
        {
            if (!failure.SignedOut) { Ui.Log("Refused or failed: " + failure); _dialogs.Tell(failure.Message); return; }
            try { if (_dialogs.Confirm(Helper.SignInOffer)) _helper.OpenSignIn(); }
            catch (VaultException ex) { _dialogs.Tell(ex.Message); }
        }

        /// <summary>A command from the panel or the toolbar, for the given files.</summary>
        void Command(string command, IList<string> files)
        {
            Run(delegate
            {
                switch (command)
                {
                    case "refresh": break; // Every command ends with one.
                    case "settings": _dialogs.EditSettings(_helper); break;
                    case "open": _actions.OpenFromVault(); break;
                    case "open-local": foreach (string file in files) _actions.Open(file); break;
                    case "show": if (files.Count > 0) System.Diagnostics.Process.Start("explorer.exe", "/select,\"" + files[0] + "\""); break;
                    default: _actions.Do(command, files); break;
                }
            });
        }

        /// <summary>From the menu or toolbar. It works on what is selected in the panel, or else on the open file.</summary>
        void Command(string command) { Command(command, _panel == null ? new string[0] : _panel.Selected()); }

        int Can(string command) { return _panel == null || _panel.Possible(command) ? 1 : 0; }

        // SOLIDWORKS calls the methods below by name: X when its button is clicked, and CanX to see if it should be greyed out.
        public void CheckOut() { Command("check-out"); }
        public void CheckIn() { Command("check-in"); }
        public void UndoCheckOut() { Command("undo-check-out"); }
        public void GetLatest() { Command("get-latest"); }
        public void ChangeState() { Command("change-state"); }
        public void RenameOrMove() { Command("rename"); }
        public void OpenFromVault() { Command("open"); }
        public void ShowInExplorer() { Command("show"); }
        public void RefreshPanel() { Command("refresh"); }
        public void Settings() { Command("settings"); }
        public int CanCheckOut() { return Can("check-out"); }
        public int CanCheckIn() { return Can("check-in"); }
        public int CanUndoCheckOut() { return Can("undo-check-out"); }
        public int CanGetLatest() { return Can("get-latest"); }
        public int CanChangeState() { return Can("change-state"); }
        public int CanRenameOrMove() { return Can("rename"); }
        public int CanShowInExplorer() { return _panel == null || _panel.Selected().Count > 0 ? 1 : 0; }
    }
}
