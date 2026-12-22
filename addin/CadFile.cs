using System;
using System.Collections.Generic;
using System.IO;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>Reads and writes one open SOLIDWORKS file.</summary>
    public class CadFile
    {
        /// <summary>The data card fields kept as properties in the file. The vault refuses any others.</summary>
        static readonly string[] CardFields =
        {
            "Document Number", "CAD Number", "Part Name", "Description", "Drawn By", "Project Name",
            "Project Number", "Material", "Heat Treatment", "Surface Treatment"
        };

        readonly ISldWorks _sw;
        readonly IModelDoc2 _doc;

        public CadFile(ISldWorks sw, IModelDoc2 doc) { _sw = sw; _doc = doc; }

        public string FilePath { get { return _doc.GetPathName(); } }
        public string Name { get { return Path.GetFileName(FilePath); } }

        public void SetReadOnly(bool readOnly)
        {
            _doc.SetReadOnlyState(readOnly);
            if (_doc.IsOpenedReadOnly() != readOnly)
                throw new VaultException("The vault is up to date, but SOLIDWORKS still has " + Name + " open as " +
                    (readOnly ? "editable" : "read-only") + ". Close it and open it again.");
        }

        public void Save()
        {
            int errors = 0, warnings = 0;
            if (!_doc.Save3((int)swSaveAsOptions_e.swSaveAsOptions_Silent, ref errors, ref warnings))
                throw new VaultException("SOLIDWORKS could not save " + Name + ", error " + errors +
                    ". Nothing was sent to the vault.");
        }

        public void WriteProperty(string name, string value)
        {
            ICustomPropertyManager properties = _doc.Extension.get_CustomPropertyManager("");
            int code = properties.Add3(name, (int)swCustomInfoType_e.swCustomInfoText, value,
                (int)swCustomPropertyAddOption_e.swCustomPropertyReplaceValue);
            if (code != (int)swCustomInfoAddResult_e.swCustomInfoAddResult_AddedOrChanged)
                throw new VaultException("SOLIDWORKS could not write the property " + name + ", code " + code + ".");
        }

        /// <summary>Every card field, with an empty value for those the file doesn't fill in.</summary>
        public Dictionary<string, string> ReadCard()
        {
            Configuration active = _doc.ConfigurationManager == null ? null : _doc.ConfigurationManager.ActiveConfiguration;
            string configuration = active == null ? "" : active.Name;
            // Like SOLIDWORKS itself, let the configuration's own value win over the file's.
            Dictionary<string, string> found = ReadProperties("");
            if (configuration != "")
                foreach (KeyValuePair<string, string> property in ReadProperties(configuration))
                    if (property.Value != "") found[property.Key] = property.Value;

            Dictionary<string, string> card = new Dictionary<string, string>();
            foreach (string field in CardFields)
            {
                string value;
                card[field] = found.TryGetValue(field, out value) ? value : "";
            }
            IPartDoc part = _doc as IPartDoc;
            if (card["Material"] == "" && part != null)
            {
                string database;
                card["Material"] = part.GetMaterialPropertyName2(configuration, out database) ?? "";
            }
            return card;
        }

        Dictionary<string, string> ReadProperties(string configuration)
        {
            Dictionary<string, string> found = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            ICustomPropertyManager properties = _doc.Extension.get_CustomPropertyManager(configuration);
            if (properties == null) return found;
            foreach (string name in Strings(properties.GetNames()))
            {
                string value, resolved;
                bool wasResolved, linked;
                properties.Get6(name, false, out value, out resolved, out wasResolved, out linked);
                found[name] = (resolved ?? "").Trim();
            }
            return found;
        }

        /// <summary>The files this one uses directly, with how many times an assembly uses each.</summary>
        public Dictionary<string, int> ReadReferences()
        {
            Dictionary<string, int> used = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            foreach (string path in Dependencies(_sw, FilePath)) used[path] = 0;

            IAssemblyDoc assembly = _doc as IAssemblyDoc;
            Array components = assembly == null ? null : assembly.GetComponents(true) as Array;
            if (components != null)
                foreach (object item in components)
                {
                    IComponent2 component = (IComponent2)item;
                    string path = component.GetPathName();
                    if (used.ContainsKey(path) && !component.IsSuppressed()) used[path]++;
                }
            // Drawings, derived parts and files that are only used suppressed still need their reference.
            foreach (string path in new List<string>(used.Keys)) used[path] = Math.Max(1, used[path]);
            return used;
        }

        /// <summary>The files that a saved file uses directly. It need not be open.</summary>
        public static List<string> Dependencies(ISldWorks sw, string file) { return Used(sw, file, false, true); }

        /// <summary>The same, at every level.</summary>
        public static List<string> AllDependencies(ISldWorks sw, string file) { return Used(sw, file, true, true); }

        /// <summary>The paths written in the file itself, whether or not there is anything at them.</summary>
        public static List<string> StoredPaths(ISldWorks sw, string file) { return Used(sw, file, false, false); }

        static List<string> Used(ISldWorks sw, string file, bool allLevels, bool search)
        {
            List<string> used = new List<string>();
            // SOLIDWORKS returns name, path, name, path, and so on.
            List<string> pairs = Strings(sw.GetDocumentDependencies2(file, allLevels, search, false));
            for (int i = 1; i < pairs.Count; i += 2)
                // A caret marks a virtual component, which is stored inside the assembly itself.
                if (!Path.GetFileName(pairs[i]).Contains("^")) used.Add(pairs[i]);
            return used;
        }

        /// <summary>SOLIDWORKS returns lists as string[], object[] or null, depending on the call.</summary>
        static List<string> Strings(object list)
        {
            List<string> result = new List<string>();
            Array items = list as Array;
            if (items != null)
                foreach (object item in items) result.Add(Convert.ToString(item));
            return result;
        }
    }
}
