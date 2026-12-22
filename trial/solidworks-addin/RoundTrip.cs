using System;
using System.Collections.Generic;
using System.IO;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Trial
{
    /// <summary>
    /// Creates a new part, assembly and drawing, writes properties, saves, closes and reopens each file,
    /// and checks that everything is still there. It only ever touches the files it creates.
    /// </summary>
    public class RoundTrip
    {
        const string Finish = "Surface Treatment";
        const string Doomed = "Trial Delete Me";

        readonly ISldWorks _sw;
        readonly Report _report;
        readonly string _folder;
        readonly List<string> _open = new List<string>();

        class Property
        {
            public string Name;
            public swCustomInfoType_e Type;
            public string Value;
            public Property(string name, swCustomInfoType_e type, string value) { Name = name; Type = type; Value = value; }
        }

        public RoundTrip(ISldWorks sw, Report report, string folder)
        {
            _sw = sw;
            _report = report;
            _folder = folder;
        }

        public void Run()
        {
            string part = Path.Combine(_folder, "Trial part.SLDPRT");
            string assembly = Path.Combine(_folder, "Trial assembly.SLDASM");
            string drawing = Path.Combine(_folder, "Trial drawing.SLDDRW");
            try
            {
                // The assembly and drawing need the part, so there is no point going on without it.
                if (!Trip("Part", part, swDocumentTypes_e.swDocPART, AddBlock, null)) return;
                Trip("Assembly", assembly, swDocumentTypes_e.swDocASSEMBLY,
                    delegate(IModelDoc2 doc) { return AddPart(doc, part); }, part);
                Trip("Drawing", drawing, swDocumentTypes_e.swDocDRAWING,
                    delegate(IModelDoc2 doc) { return AddView(doc, part); }, part);
            }
            finally
            {
                // Newest first, so nothing is closed while another trial file is using it.
                for (int i = _open.Count - 1; i >= 0; i--) _sw.CloseDoc(_open[i]);
            }
        }

        /// <summary>Returns false if the file could not be created and saved.</summary>
        bool Trip(string kind, string path, swDocumentTypes_e type, Func<IModelDoc2, bool> addContent, string expectedReference)
        {
            _report.Heading(kind);

            IModelDoc2 doc = Create(type);
            if (!_report.Check("Create a new file", doc != null, doc == null ? "check the default templates in Tools > Options" : "")) return false;
            string title = doc.GetTitle();
            _open.Add(title);
            if (!_report.Check("Add test content", addContent(doc), "")) return false;

            int errors = 0, warnings = 0;
            bool saved = doc.Extension.SaveAs(path, (int)swSaveAsVersion_e.swSaveAsCurrentVersion,
                (int)swSaveAsOptions_e.swSaveAsOptions_Silent, null, ref errors, ref warnings);
            if (!_report.Check("Save the new file", saved && File.Exists(path), Codes(errors, warnings))) return false;
            _open.Remove(title);
            _open.Add(doc.GetTitle());

            // 1. Write, then check after closing and reopening.
            List<Property> expected = TestProperties(kind);
            foreach (Property p in expected) Write(doc, "", p);
            Write(doc, "", new Property(Doomed, swCustomInfoType_e.swCustomInfoText, "delete this"));

            bool isDrawing = type == swDocumentTypes_e.swDocDRAWING;
            Property finish = new Property(Finish, swCustomInfoType_e.swCustomInfoText, "Zinc plated");
            string configuration = isDrawing ? "" : doc.ConfigurationManager.ActiveConfiguration.Name;
            if (!isDrawing) Write(doc, configuration, finish);

            bool isPart = type == swDocumentTypes_e.swDocPART;
            if (isPart)
                Write(doc, "", new Property("Mass", swCustomInfoType_e.swCustomInfoText,
                    "\"SW-Mass@" + Path.GetFileName(path) + "\""));

            string contentBefore = Content(doc, type);
            doc = SaveCloseReopen(doc, path, type, "Save, close and reopen");
            if (doc == null) return true;

            foreach (Property p in expected) Verify(doc, "", p, "Kept");
            if (!isDrawing) Verify(doc, configuration, finish, "Kept in configuration " + configuration);
            if (isPart) VerifyMass(doc);

            // 2. Change one and delete one, then check again.
            ICustomPropertyManager properties = doc.Extension.get_CustomPropertyManager("");
            Property description = expected.Find(delegate(Property p) { return p.Name == "Description"; });
            description.Value = "Changed by the trial";
            int set = properties.Set2(description.Name, description.Value);
            _report.Check("Change Description", set == (int)swCustomInfoSetResult_e.swCustomInfoSetResult_OK, "code " + set);
            int deleted = properties.Delete2(Doomed);
            _report.Check("Delete a property", deleted == (int)swCustomInfoDeleteResult_e.swCustomInfoDeleteResult_OK, "code " + deleted);

            doc = SaveCloseReopen(doc, path, type, "Save, close and reopen again");
            if (doc == null) return true;

            foreach (Property p in expected) Verify(doc, "", p, "Correct after the change");
            List<string> names = FileReader.Strings(doc.Extension.get_CustomPropertyManager("").GetNames());
            _report.Check("Deleted property is gone", !names.Contains(Doomed), "");

            // 3. Editing properties must not disturb the model or its references.
            string contentAfter = Content(doc, type);
            _report.Check("Model content is unchanged", contentAfter == contentBefore, contentBefore + " before, " + contentAfter + " after");
            if (expectedReference != null)
            {
                List<string> references = FileReader.References(_sw, path);
                bool found = references.Exists(delegate(string r)
                {
                    return string.Equals(r, expectedReference, StringComparison.OrdinalIgnoreCase);
                });
                _report.Check("Lists the part it uses", found,
                    references.Count == 0 ? "no references returned" : string.Join("; ", references.ToArray()));
            }
            return true;
        }

        static List<Property> TestProperties(string kind)
        {
            return new List<Property>
            {
                new Property("Document Number", swCustomInfoType_e.swCustomInfoText, "TRIAL-0001"),
                new Property("Part Name", swCustomInfoType_e.swCustomInfoText, "Trial " + kind.ToLowerInvariant()),
                // Symbols used on real drawings, written as codes so the compiler cannot misread them.
                new Property("Description", swCustomInfoType_e.swCustomInfoText, "Bracket \u00D810 \u00B10.05, 90\u00B0"),
                new Property("Trial Number", swCustomInfoType_e.swCustomInfoNumber, "42"),
                new Property("Trial Date", swCustomInfoType_e.swCustomInfoDate, DateTime.Today.ToString("d")),
                new Property("Trial Yes No", swCustomInfoType_e.swCustomInfoYesOrNo, "Yes")
            };
        }

        void Write(IModelDoc2 doc, string configuration, Property p)
        {
            int result = doc.Extension.get_CustomPropertyManager(configuration).Add3(
                p.Name, (int)p.Type, p.Value, (int)swCustomPropertyAddOption_e.swCustomPropertyReplaceValue);
            _report.Check("Write " + p.Name, result == (int)swCustomInfoAddResult_e.swCustomInfoAddResult_AddedOrChanged, "code " + result);
        }

        void Verify(IModelDoc2 doc, string configuration, Property p, string label)
        {
            string value, resolved;
            bool present = Read(doc, configuration, p.Name, out value, out resolved);
            _report.Check(label + ", " + p.Name, present && value == p.Value,
                !present ? "missing" : value == p.Value ? value : "wrote '" + p.Value + "', read '" + value + "'");
        }

        void VerifyMass(IModelDoc2 doc)
        {
            string value, resolved;
            bool present = Read(doc, "", "Mass", out value, out resolved);
            _report.Check("Mass follows the model", present && !string.IsNullOrEmpty(resolved) && resolved != value,
                present ? value + " shows as " + resolved : "missing");
        }

        static bool Read(IModelDoc2 doc, string configuration, string name, out string value, out string resolved)
        {
            bool wasResolved, linked;
            int result = doc.Extension.get_CustomPropertyManager(configuration).Get6(
                name, false, out value, out resolved, out wasResolved, out linked);
            return result != (int)swCustomInfoGetResult_e.swCustomInfoGetResult_NotPresent;
        }

        IModelDoc2 SaveCloseReopen(IModelDoc2 doc, string path, swDocumentTypes_e type, string label)
        {
            int errors = 0, warnings = 0;
            bool saved = doc.Save3((int)swSaveAsOptions_e.swSaveAsOptions_Silent, ref errors, ref warnings);
            string detail = "save " + Codes(errors, warnings);
            string title = doc.GetTitle();
            _sw.CloseDoc(title);
            _open.Remove(title);

            errors = 0;
            warnings = 0;
            IModelDoc2 reopened = _sw.OpenDoc6(path, (int)type, (int)swOpenDocOptions_e.swOpenDocOptions_Silent, "", ref errors, ref warnings);
            if (reopened != null) _open.Add(reopened.GetTitle());
            _report.Check(label, saved && reopened != null && errors == 0, detail + ", open " + Codes(errors, warnings));
            return reopened;
        }

        static string Codes(int errors, int warnings)
        {
            return "errors " + errors + ", warnings " + warnings;
        }

        IModelDoc2 Create(swDocumentTypes_e type)
        {
            swUserPreferenceStringValue_e setting =
                type == swDocumentTypes_e.swDocPART ? swUserPreferenceStringValue_e.swDefaultTemplatePart :
                type == swDocumentTypes_e.swDocASSEMBLY ? swUserPreferenceStringValue_e.swDefaultTemplateAssembly :
                swUserPreferenceStringValue_e.swDefaultTemplateDrawing;
            string template = _sw.GetUserPreferenceStringValue((int)setting);
            int paper = (int)swDwgPaperSizes_e.swDwgPaperA3size;
            if (string.IsNullOrEmpty(template) || !File.Exists(template))
                template = _sw.GetDocumentTemplate((int)type, "", paper, 0, 0);
            _report.Info("Template: " + template);
            return _sw.NewDocument(template, paper, 0, 0) as IModelDoc2;
        }

        /// <summary>Models a 60 x 40 x 10 mm block.</summary>
        static bool AddBlock(IModelDoc2 doc)
        {
            // Find the first plane by type, because its name depends on the SOLIDWORKS language.
            IFeature plane = doc.FirstFeature() as IFeature;
            while (plane != null && plane.GetTypeName2() != "RefPlane") plane = plane.GetNextFeature() as IFeature;
            if (plane == null || !plane.Select2(false, 0)) return false;

            doc.SketchManager.InsertSketch(true);
            doc.SketchManager.CreateCornerRectangle(0, 0, 0, 0.06, 0.04, 0);
            int blind = (int)swEndConditions_e.swEndCondBlind;
            IFeature block = doc.FeatureManager.FeatureExtrusion3(true, false, false, blind, blind, 0.01, 0,
                false, false, false, false, 0, 0, false, false, false, false, true, true, true,
                (int)swStartConditions_e.swStartSketchPlane, 0, false);
            doc.ClearSelection2(true);
            return block != null;
        }

        static bool AddPart(IModelDoc2 doc, string part)
        {
            return ((IAssemblyDoc)doc).AddComponent5(part, 0, "", false, "", 0, 0, 0) != null;
        }

        static bool AddView(IModelDoc2 doc, string part)
        {
            // The view name is translated in some languages, so fall back to the current view.
            IDrawingDoc drawing = (IDrawingDoc)doc;
            return drawing.CreateDrawViewFromModelView3(part, "*Front", 0.15, 0.15, 0) != null
                || drawing.CreateDrawViewFromModelView3(part, "*Current", 0.15, 0.15, 0) != null;
        }

        /// <summary>A short description of the model, compared before and after.</summary>
        static string Content(IModelDoc2 doc, swDocumentTypes_e type)
        {
            if (type == swDocumentTypes_e.swDocASSEMBLY)
                return ((IAssemblyDoc)doc).GetComponentCount(false) + " component(s)";
            if (type == swDocumentTypes_e.swDocDRAWING)
                return ((IDrawingDoc)doc).GetViewCount() + " view(s)";

            double volume = 0;
            Array bodies = ((IPartDoc)doc).GetBodies2((int)swBodyType_e.swSolidBody, false) as Array;
            if (bodies != null)
                foreach (object body in bodies)
                    volume += ((double[])((IBody2)body).GetMassProperties(1))[3];
            return (volume * 1e9).ToString("F1") + " mm3";
        }
    }
}
