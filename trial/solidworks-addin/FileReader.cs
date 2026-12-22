using System;
using System.Collections.Generic;
using Environment = System.Environment;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite.Trial
{
    /// <summary>Reads from SOLIDWORKS. Nothing in this class changes or saves a file.</summary>
    public static class FileReader
    {
        public static void DescribeSolidWorks(ISldWorks sw, Report report)
        {
            report.Heading("This computer");
            report.Info("SOLIDWORKS revision: " + sw.RevisionNumber() + " (34 means 2026)");
            int licence = sw.GetCurrentLicenseType();
            report.Info("Licence type: " + (swLicenseType_e)licence + " (" + licence + ")");
            report.Info("Program: " + sw.GetExecutablePath());
            report.Info("Windows: " + Environment.OSVersion.VersionString);
        }

        public static void Describe(ISldWorks sw, IModelDoc2 doc, Report report)
        {
            string path = doc.GetPathName();
            report.Heading("Open file");
            report.Info("Title: " + doc.GetTitle());
            report.Info("Type: " + (swDocumentTypes_e)doc.GetType());
            report.Info("Path: " + (path == "" ? "(not saved yet)" : path));

            DescribeProperties(doc, "", report);
            foreach (string configuration in Strings(doc.GetConfigurationNames()))
                DescribeProperties(doc, configuration, report);

            report.Heading("References");
            if (path == "")
            {
                report.Info("Save the file first to list its references.");
                return;
            }
            List<string> references = References(sw, path);
            if (references.Count == 0) report.Info("(none)");
            foreach (string reference in references) report.Info(reference);
        }

        static void DescribeProperties(IModelDoc2 doc, string configuration, Report report)
        {
            report.Heading(configuration == "" ? "Custom properties" : "Properties of configuration " + configuration);
            ICustomPropertyManager properties = doc.Extension.get_CustomPropertyManager(configuration);
            List<string> names = Strings(properties.GetNames());
            if (names.Count == 0) report.Info("(none)");
            foreach (string name in names)
            {
                string value, resolved;
                bool wasResolved, linked;
                properties.Get6(name, false, out value, out resolved, out wasResolved, out linked);
                report.Info(name + " = " + value + (resolved == value ? "" : "  [shows as: " + resolved + "]"));
            }
        }

        /// <summary>Full paths of the files that this file uses directly.</summary>
        public static List<string> References(ISldWorks sw, string path)
        {
            // SOLIDWORKS returns name, path, name, path, and so on.
            List<string> pairs = Strings(sw.GetDocumentDependencies2(path, false, true, false));
            List<string> paths = new List<string>();
            for (int i = 1; i < pairs.Count; i += 2) paths.Add(pairs[i]);
            return paths;
        }

        /// <summary>SOLIDWORKS returns lists as string[], object[] or null, depending on the call.</summary>
        public static List<string> Strings(object list)
        {
            List<string> result = new List<string>();
            Array items = list as Array;
            if (items != null)
                foreach (object item in items) result.Add(Convert.ToString(item));
            return result;
        }
    }
}
