// PDMLite trial add-in. Written in C# 5 so that the compiler built into Windows can build it,
// with no Visual Studio needed.
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;
using SolidWorks.Interop.swpublished;

namespace PdmLite.Trial
{
    /// <summary>Loads into SOLIDWORKS and adds the "PDMLite trial" menu.</summary>
    [ComVisible(true)]
    [Guid(AddinGuid)]
    [ProgId("PdmLite.TrialAddin")]
    [ClassInterface(ClassInterfaceType.AutoDispatch)]
    public class TrialAddin : ISwAddin
    {
        // setup.ps1 registers the same GUID with SOLIDWORKS.
        public const string AddinGuid = "8B0C7A52-5E0B-4C0E-9B7A-6D3B1F6E2A41";
        const int CommandGroupId = 7301;

        ISldWorks _sw;
        ICommandManager _commands;

        public bool ConnectToSW(object ThisSW, int Cookie)
        {
            try
            {
                _sw = (ISldWorks)ThisSW;
                _sw.SetAddinCallbackInfo2(0, this, Cookie);
                _commands = _sw.GetCommandManager(Cookie);
                AddMenu();
                return true;
            }
            catch (Exception ex)
            {
                System.Windows.Forms.MessageBox.Show(
                    "The PDMLite trial add-in could not start.\n\n" + ex, "PDMLite trial");
                return false;
            }
        }

        public bool DisconnectFromSW()
        {
            if (_commands != null) _commands.RemoveCommandGroup2(CommandGroupId, true);
            _commands = null;
            _sw = null;
            return true;
        }

        void AddMenu()
        {
            int errors = 0;
            ICommandGroup group = _commands.CreateCommandGroup2(
                CommandGroupId, "PDMLite trial", "PDMLite trial", "PDMLite trial", -1, true, ref errors);
            if (group == null) throw new InvalidOperationException("SOLIDWORKS refused the menu, code " + errors + ".");

            group.HasMenu = true;
            group.HasToolbar = false;
            group.ShowInDocumentType =
                (int)swDocTemplateTypes_e.swDocTemplateTypeNONE |
                (int)swDocTemplateTypes_e.swDocTemplateTypePART |
                (int)swDocTemplateTypes_e.swDocTemplateTypeASSEMBLY |
                (int)swDocTemplateTypes_e.swDocTemplateTypeDRAWING;

            int menu = (int)swCommandItemType_e.swMenuItem;
            group.AddCommandItem2("Run the round trip", -1, "Creates new test files and checks their properties",
                "Run the round trip", -1, "RunRoundTrip", "", 1, menu);
            group.AddCommandItem2("Read the open file (changes nothing)", -1, "Lists properties and references",
                "Read the open file", -1, "ReadOpenFile", "", 2, menu);
            if (!group.Activate()) throw new InvalidOperationException("SOLIDWORKS did not show the menu.");
        }

        // SOLIDWORKS calls the two methods below by name when a menu item is clicked.

        public void RunRoundTrip()
        {
            Run("round-trip", delegate(Report report, string folder)
            {
                // Requiring an empty session means the trial can never touch other work.
                if (_sw.GetDocumentCount() != 0)
                {
                    report.Check("No other files are open", false, "Close every file in SOLIDWORKS, then run this again");
                    return;
                }
                new RoundTrip(_sw, report, folder).Run();
            });
        }

        public void ReadOpenFile()
        {
            Run("open-file", delegate(Report report, string folder)
            {
                IModelDoc2 doc = _sw.ActiveDoc as IModelDoc2;
                if (doc == null)
                {
                    report.Check("A file is open", false, "Open a part, assembly or drawing first");
                    return;
                }
                FileReader.Describe(_sw, doc, report);
            });
        }

        void Run(string name, Action<Report, string> work)
        {
            // An exception must not escape into SOLIDWORKS, so every failure ends up in the report.
            Report report = new Report();
            try
            {
                string folder = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments), "PDMLite trial",
                    DateTime.Now.ToString("yyyy-MM-dd HHmmss") + " " + name);
                Directory.CreateDirectory(folder);
                try
                {
                    FileReader.DescribeSolidWorks(_sw, report);
                    work(report, folder);
                }
                catch (Exception ex)
                {
                    report.Check("Finished without an error", false, ex.ToString());
                }

                string path = Path.Combine(folder, "report.txt");
                File.WriteAllText(path, report.ToString(), Encoding.UTF8);
                Process.Start("notepad.exe", "\"" + path + "\"");
            }
            catch (Exception ex)
            {
                System.Windows.Forms.MessageBox.Show(
                    "The trial could not write its report.\n\n" + ex + "\n\n" + report, "PDMLite trial");
            }
        }
    }
}
