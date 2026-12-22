// PDMLite add-in. Written in C# 5 so that the compiler built into Windows can build it.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;
using SolidWorks.Interop.swpublished;

namespace PdmLite
{
    /// <summary>Loads into SOLIDWORKS and adds the PDMLite menu and side panel.</summary>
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
                _dialogs = new Dialogs();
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

        void AddMenu()
        {
            int errors = 0;
            ICommandGroup group = _commands.CreateCommandGroup2(CommandGroupId, "PDMLite", "PDMLite", "PDMLite", -1, true, ref errors);
            if (group == null) throw new InvalidOperationException("SOLIDWORKS refused the menu, code " + errors + ".");
            group.HasMenu = true;
            group.HasToolbar = false;
            group.ShowInDocumentType =
                (int)swDocTemplateTypes_e.swDocTemplateTypeNONE | (int)swDocTemplateTypes_e.swDocTemplateTypePART |
                (int)swDocTemplateTypes_e.swDocTemplateTypeASSEMBLY | (int)swDocTemplateTypes_e.swDocTemplateTypeDRAWING;
            string[] items =
            {
                "Open from vault...", "OpenFromVault", "Check out", "CheckOut", "Check in...", "CheckIn",
                "Undo check-out", "UndoCheckOut", "Release", "Release", "New revision", "NewRevision",
                "Minor edit", "MinorEdit", "Finish minor edit", "FinishMinorEdit", "Retire", "Retire",
                "Reinstate", "Reinstate", "Settings...", "Settings"
            };
            for (int i = 0; i < items.Length; i += 2)
                group.AddCommandItem2(items[i], -1, items[i], items[i], -1, items[i + 1], "", i / 2 + 1,
                    (int)swCommandItemType_e.swMenuItem);
            if (!group.Activate()) throw new InvalidOperationException("SOLIDWORKS did not show the menu.");
        }

        void AddPanel()
        {
            try
            {
                _pane = _sw.CreateTaskpaneView2(DrawIcon(), "PDMLite");
                _panel = new SidePanel(_helper);
                _panel.AddButton("Open from vault...", OpenFromVault);
                _panel.AddButton("Check out", CheckOut);
                _panel.AddButton("Check in...", CheckIn);
                _panel.AddButton("Undo check-out", UndoCheckOut);
                _panel.AddButton("Release", Release);
                _panel.AddButton("New revision", NewRevision);
                _panel.AddButton("Minor edit", MinorEdit);
                _panel.AddButton("Finish minor edit", FinishMinorEdit);
                _panel.AddButton("Refresh", delegate { Refresh(); });
                _pane.DisplayWindowFromHandlex64(_panel.Handle.ToInt64());
            }
            catch (Exception ex)
            {
                // Everything is in the menu too, so the add-in is still usable without the panel.
                _panel = null;
                MessageBox.Show("The PDMLite panel could not be shown. Use Tools > PDMLite instead.\n\n" + ex.Message, "PDMLite");
            }
        }

        static string DrawIcon()
        {
            string path = Path.Combine(Path.GetTempPath(), "pdmlite-panel.bmp");
            using (Bitmap icon = new Bitmap(16, 18))
            using (Graphics drawing = Graphics.FromImage(icon))
            using (Font font = new Font("Segoe UI", 11, FontStyle.Bold, GraphicsUnit.Pixel))
            {
                drawing.Clear(Color.FromArgb(11, 95, 131));
                drawing.DrawString("P", font, Brushes.White, 2, 1);
                icon.Save(path, System.Drawing.Imaging.ImageFormat.Bmp);
            }
            return path;
        }

        int Refresh()
        {
            if (_panel != null) _panel.ShowFile(_actions.ActivePath());
            return 0;
        }

        int FileClosed(string name, int reason)
        {
            // The last file closing doesn't count as a change of active file.
            if (_panel != null) _panel.BeginInvoke((Action)delegate { Refresh(); });
            return 0;
        }

        /// <summary>An exception must never escape into SOLIDWORKS.</summary>
        void Run(Action action)
        {
            Cursor.Current = Cursors.WaitCursor;
            try { action(); }
            catch (VaultException ex) { _dialogs.Tell(ex.Message); }
            catch (Exception ex) { _dialogs.Tell("Something went wrong inside PDMLite.\n\n" + ex); }
            Cursor.Current = Cursors.Default;
            try { Refresh(); } catch (Exception) { } // Only the panel's text is at stake here.
        }

        // SOLIDWORKS calls the methods below by name when a menu item is clicked.
        public void OpenFromVault() { Run(_actions.OpenFromVault); }
        public void CheckOut() { Run(_actions.CheckOut); }
        public void CheckIn() { Run(_actions.CheckIn); }
        public void UndoCheckOut() { Run(_actions.UndoCheckOut); }
        public void Release() { Run(delegate { _actions.ChangeState("release"); }); }
        public void NewRevision() { Run(delegate { _actions.ChangeState("new-revision"); }); }
        public void MinorEdit() { Run(delegate { _actions.ChangeState("minor-edit"); }); }
        public void FinishMinorEdit() { Run(delegate { _actions.ChangeState("finish-minor-edit"); }); }
        public void Retire() { Run(delegate { _actions.ChangeState("retire"); }); }
        public void Reinstate() { Run(delegate { _actions.ChangeState("reinstate"); }); }
        public void Settings() { Run(delegate { _dialogs.EditSettings(_helper); }); }
    }
}
