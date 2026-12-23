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
            }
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
            "Release", "Release", "release", "New revision", "NewRevision", "new-revision",
            "Minor edit", "MinorEdit", "minor-edit", "Finish minor edit", "FinishMinorEdit", "finish-minor-edit",
            "Retire", "Retire", "retire", "Reinstate", "Reinstate", "reinstate",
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
                AddButtons(group, places, tab, true, "release", "new-revision", "minor-edit", "finish-minor-edit");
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

        /// <summary>An exception must never escape into SOLIDWORKS.</summary>
        void Run(Action action)
        {
            Cursor.Current = Cursors.WaitCursor;
            try { action(); }
            catch (VaultException ex) { Failed(ex); }
            catch (Exception ex) { _dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
            Cursor.Current = Cursors.Default;
            Refresh();
        }

        void Failed(VaultException failure)
        {
            if (!failure.SignedOut) { _dialogs.Tell(failure.Message); return; }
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
        public void Release() { Command("release"); }
        public void NewRevision() { Command("new-revision"); }
        public void MinorEdit() { Command("minor-edit"); }
        public void FinishMinorEdit() { Command("finish-minor-edit"); }
        public void Retire() { Command("retire"); }
        public void Reinstate() { Command("reinstate"); }
        public void RenameOrMove() { Command("rename"); }
        public void OpenFromVault() { Command("open"); }
        public void ShowInExplorer() { Command("show"); }
        public void RefreshPanel() { Command("refresh"); }
        public void Settings() { Command("settings"); }
        public int CanCheckOut() { return Can("check-out"); }
        public int CanCheckIn() { return Can("check-in"); }
        public int CanUndoCheckOut() { return Can("undo-check-out"); }
        public int CanGetLatest() { return Can("get-latest"); }
        public int CanRelease() { return Can("release"); }
        public int CanNewRevision() { return Can("new-revision"); }
        public int CanMinorEdit() { return Can("minor-edit"); }
        public int CanFinishMinorEdit() { return Can("finish-minor-edit"); }
        public int CanRetire() { return Can("retire"); }
        public int CanReinstate() { return Can("reinstate"); }
        public int CanRenameOrMove() { return Can("rename"); }
        public int CanShowInExplorer() { return _panel == null || _panel.Selected().Count > 0 ? 1 : 0; }
    }
}
