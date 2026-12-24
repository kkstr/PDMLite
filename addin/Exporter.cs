using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>There is nothing to make from this file, which is not a failure.</summary>
    public class SkippedException : Exception
    {
        public SkippedException(string message) : base(message) { }
    }

    /// <summary>
    /// Does one job's action on the copy that the helper made for it. It puts every setting of SOLIDWORKS that it changes
    /// back, and brings the document that was in front to the front again.
    ///
    /// The copy is opened in sight, and must be: saving as STEP or STL from a document opened after DocumentVisible(false)
    /// crashes SOLIDWORKS itself (access violation in SldXltru.dll), and PDF of such a drawing fails.
    /// </summary>
    public class Exporter
    {
        readonly ISldWorks _sw;

        public Exporter(ISldWorks sw) { _sw = sw; }

        /// <param name="taken">What `pdm-helper take-job` answered.</param>
        /// <returns>The file that was made, in the job's folder.</returns>
        public string Make(Answer taken)
        {
            Answer job = taken.Part("job"), action = job.Part("action");
            string source = taken.Text("file"), folder = taken.Text("folder"), kind = action.Text("kind");
            string type = FileStatus.KindOf(source);
            int document = (int)(type == "part" ? swDocumentTypes_e.swDocPART : type == "assembly" ? swDocumentTypes_e.swDocASSEMBLY : swDocumentTypes_e.swDocDRAWING);
            IModelDoc2 front = _sw.ActiveDoc as IModelDoc2;
            string before = front == null ? null : front.GetTitle();
            // Kept from the start, because a document that died can no longer say what it was called.
            string opened = null;
            IModelDoc2 doc = null;
            try
            {
                int errors = 0, warnings = 0;
                doc = _sw.OpenDoc6(source, document, (int)(swOpenDocOptions_e.swOpenDocOptions_Silent | swOpenDocOptions_e.swOpenDocOptions_ReadOnly),
                    "", ref errors, ref warnings);
                if (doc == null) throw new VaultException("SOLIDWORKS could not open the copy, error " + errors + ".");
                if (!Same(doc.GetPathName(), source)) throw new VaultException("SOLIDWORKS opened another file of the same name instead of the copy.");
                opened = doc.GetTitle();
                IAssemblyDoc assembly = doc as IAssemblyDoc;
                if (assembly != null) assembly.ResolveAllLightWeightComponents(false);
                RequireCopies(source, folder);
                if (kind == "macro") return Macro(taken, folder);

                string target = Path.Combine(folder, NameFor(taken, doc) + "." + (kind.StartsWith("dxf") ? "dxf" : kind));
                switch (kind)
                {
                    case "pdf": Pdf(doc, target); break;
                    case "step": Step(doc, target); break;
                    case "stl": Stl(doc, target, action.Part("options").Has("quality") && action.Part("options").Text("quality") == "coarse"); break;
                    case "dxf_flat": Dxf(doc, target, 1); break;
                    case "dxf_bend": Dxf(doc, target, 1 | 4); break; // The flat pattern, and its bend lines.
                    default: throw new VaultException("This PDMLite doesn't know the action \"" + kind + "\". Update it.");
                }
                if (!File.Exists(target)) throw new VaultException("SOLIDWORKS made no file.");
                // SOLIDWORKS writes some endings in capitals.
                File.Move(target, target + ".named");
                File.Move(target + ".named", target);
                return target;
            }
            finally { Put(opened, before); }
        }

        /// <summary>Closes the copy and brings back what was in front. It never takes the place of the export's own error.</summary>
        void Put(string opened, string front)
        {
            try
            {
                if (opened != null) _sw.CloseDoc(opened);
                int errors = 0;
                if (front != null) _sw.ActivateDoc3(front, false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
            }
            catch (Exception) { }
        }

        static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        /// <summary>What it uses must come from the job's folder, or what is made shows something else than was released.</summary>
        void RequireCopies(string source, string folder)
        {
            List<string> elsewhere = CadFile.AllDependencies(_sw, source)
                .Where(used => !used.StartsWith(folder + "\\", StringComparison.OrdinalIgnoreCase))
                .Select(used => Path.GetFileName(used)).ToList();
            if (elsewhere.Count > 0)
                throw new VaultException("SOLIDWORKS took these from somewhere else than the vault's copies: " + string.Join(", ", elsewhere) + ".");
        }

        /// <summary>The action's name pattern, filled in.</summary>
        public static string NameFor(Answer taken, IModelDoc2 doc)
        {
            Answer job = taken.Part("job");
            string pattern = job.Part("action").Has("name_pattern") ? job.Part("action").Text("name_pattern") : "";
            if (pattern == "") pattern = "{name}_R{revision}";
            Configuration configuration = doc == null || doc.ConfigurationManager == null ? null : doc.ConfigurationManager.ActiveConfiguration;
            string name = pattern
                .Replace("{name}", Path.GetFileNameWithoutExtension(taken.Text("file")))
                .Replace("{revision}", job.Has("revision") ? job.Text("revision") : "")
                .Replace("{version}", job.Text("version"))
                .Replace("{part_number}", taken.Has("part_number") ? taken.Text("part_number") : "")
                .Replace("{config}", configuration == null ? "" : configuration.Name);
            return new string(name.Select(c => Array.IndexOf(Path.GetInvalidFileNameChars(), c) < 0 ? c : '-').ToArray()).Trim();
        }

        void SaveAs(IModelDoc2 doc, string target, object data)
        {
            int errors = 0, warnings = 0;
            if (!doc.Extension.SaveAs(target, (int)swSaveAsVersion_e.swSaveAsCurrentVersion, (int)swSaveAsOptions_e.swSaveAsOptions_Silent,
                    data, ref errors, ref warnings))
                throw new VaultException("SOLIDWORKS could not save " + Path.GetFileName(target) + ", error " + errors + ".");
        }

        void Pdf(IModelDoc2 doc, string target)
        {
            IExportPdfData data = (IExportPdfData)_sw.GetExportFileData((int)swExportDataFileType_e.swExportPdfData);
            data.SetSheets((int)swExportDataSheetsToExport_e.swExportData_ExportAllSheets, null);
            data.ViewPdfAfterSaving = false;
            SaveAs(doc, target, data);
        }

        void Step(IModelDoc2 doc, string target)
        {
            List<Action> back = new List<Action>();
            try
            {
                Set(back, swUserPreferenceIntegerValue_e.swStepAP, 214);
                SaveAs(doc, target, null);
            }
            finally { foreach (Action put in back) put(); }
        }

        /// <summary>Binary, in millimetres, and one file for an assembly. These are settings of the user, so they go back.</summary>
        void Stl(IModelDoc2 doc, string target, bool coarse)
        {
            List<Action> back = new List<Action>();
            try
            {
                Set(back, swUserPreferenceToggle_e.swSTLBinaryFormat, true);
                Set(back, swUserPreferenceToggle_e.swSTLShowInfoOnSave, false);
                Set(back, swUserPreferenceToggle_e.swSTLPreview, false);
                Set(back, swUserPreferenceToggle_e.swSTLComponentsIntoOneFile, true);
                Set(back, swUserPreferenceIntegerValue_e.swExportStlUnits, (int)swLengthUnit_e.swMM);
                Set(back, swUserPreferenceIntegerValue_e.swSTLQuality,
                    (int)(coarse ? swSTLQuality_e.swSTLQuality_Coarse : swSTLQuality_e.swSTLQuality_Fine));
                SaveAs(doc, target, null);
            }
            finally { foreach (Action put in back) put(); }
        }

        void Set(List<Action> back, swUserPreferenceToggle_e setting, bool value)
        {
            bool old = _sw.GetUserPreferenceToggle((int)setting);
            back.Add(delegate { _sw.SetUserPreferenceToggle((int)setting, old); });
            _sw.SetUserPreferenceToggle((int)setting, value);
        }

        void Set(List<Action> back, swUserPreferenceIntegerValue_e setting, int value)
        {
            int old = _sw.GetUserPreferenceIntegerValue((int)setting);
            back.Add(delegate { _sw.SetUserPreferenceIntegerValue((int)setting, old); });
            _sw.SetUserPreferenceIntegerValue((int)setting, value);
        }

        void Dxf(IModelDoc2 doc, string target, int what)
        {
            IPartDoc part = doc as IPartDoc;
            Array bodies = part == null ? null : part.GetBodies2((int)swBodyType_e.swSolidBody, false) as Array;
            if (bodies == null || !bodies.Cast<IBody2>().Any(body => body.IsSheetMetal()))
                throw new SkippedException("Not sheet metal.");
            // All flat patterns into one file, because a job stores one.
            if (!part.ExportToDWG2(target, doc.GetPathName(), (int)swExportToDWG_e.swExportToDWG_ExportSheetMetal, true, null, false, false, what, null))
                throw new VaultException("SOLIDWORKS could not export the flat pattern.");
        }

        /// <summary>
        /// Runs the macro's "main" with the copy open. What it saves in the job's folder is what the job made. A macro works on
        /// the active document, so the caller only asks for this when nothing else is open.
        /// </summary>
        string Macro(Answer taken, string folder)
        {
            string macro = taken.Text("macro"), model = taken.Text("file");
            int errors = 0;
            _sw.ActivateDoc3(Path.GetFileName(model), false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
            Array methods = _sw.GetMacroMethods(macro, 0) as Array;
            string method = methods == null ? null : methods.Cast<string>()
                .FirstOrDefault(m => m.EndsWith(".main", StringComparison.OrdinalIgnoreCase));
            if (method == null) throw new VaultException(Path.GetFileName(macro) + " has no main.");
            HashSet<string> before = new HashSet<string>(Directory.GetFiles(folder), StringComparer.OrdinalIgnoreCase);
            int dot = method.LastIndexOf('.'), error = 0;
            if (!_sw.RunMacro2(macro, method.Substring(0, dot), method.Substring(dot + 1),
                    (int)swRunMacroOption_e.swRunMacroUnloadAfterRun, out error))
                throw new VaultException("The macro could not be run, error " + error + ".");
            string made = Directory.GetFiles(folder).FirstOrDefault(f => !before.Contains(f) && !Path.GetFileName(f).StartsWith("~$"));
            if (made == null) throw new SkippedException("The macro saved nothing beside the file.");
            return made;
        }
    }
}
