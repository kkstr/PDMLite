using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>The custom properties that title blocks read, by the names in k's drawing template. They are here and nowhere else.</summary>
    public static class Names
    {
        public const string PartNo = "PartNo", PartNumber = "Part Number", Revision = "Revision", Weight = "Weight", Material = "Material",
            DrawnBy = "DrawnBy", DateDrawn = "DateOfDrawing", ProjectPath = "ProjectPath", Watermark = "Watermark",
            CheckedBy = "CheckedBy", CheckedDate = "CheckedDate", ApprovedBy = "ApprovedBy", ApprovedDate = "ApprovedDate";
        public static readonly string[] Approval = { CheckedBy, CheckedDate, ApprovedBy, ApprovedDate };
        /// <summary>What a drawing takes from the model it shows.</summary>
        public static readonly string[] FromModel = { PartNo, "PartName", "CadNum", "Number" };
        /// <summary>Where a drawing records what was taken, so that a value typed over it is left alone.</summary>
        public const string Copied = "PDMLiteCopied";
        /// <summary>
        /// In a copy of a library part: the checksum of the file it was copied from, when that was first made, and Untouched until
        /// the copy is checked in again. Those from before that was noted have only the first two.
        /// </summary>
        public const string Library = "PDMLiteLibrary";
        public const string Untouched = "untouched";
        public const string NotReleased = "NOT RELEASED";
    }

    /// <summary>One file used by another, in one of its configurations.</summary>
    public class Use
    {
        public string Path, Configuration;
        public int Quantity;
    }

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

        public void WriteProperty(string name, string value) { Write(_doc.Extension.get_CustomPropertyManager(""), name, value); }

        void Write(ICustomPropertyManager properties, string name, string value)
        {
            // One made as a number, a date or yes or no refuses text, or takes it without a word and keeps what it had.
            int type = properties.GetType2(name);
            if (type != (int)swCustomInfoType_e.swCustomInfoText && type != (int)swCustomInfoType_e.swCustomInfoUnknown) properties.Delete2(name);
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

        public string ActiveConfiguration
        {
            get
            {
                Configuration active = _doc.ConfigurationManager == null ? null : _doc.ConfigurationManager.ActiveConfiguration;
                return active == null ? "" : active.Name;
            }
        }

        public List<string> Configurations { get { return Strings(_doc.GetConfigurationNames()); } }

        /// <summary>The values in the file, with those of the active configuration winning, as in SOLIDWORKS itself.</summary>
        public Dictionary<string, string> Effective() { return Effective(ActiveConfiguration); }

        Dictionary<string, string> Effective(string configuration)
        {
            Dictionary<string, string> found = ReadProperties("");
            if (configuration != "")
                foreach (KeyValuePair<string, string> property in ReadProperties(configuration))
                    if (property.Value != "") found[property.Key] = property.Value;
            return found;
        }

        static string First(Dictionary<string, string> found, IEnumerable<string> names)
        {
            foreach (string name in names)
            {
                string value;
                if (found.TryGetValue(name, out value) && value != "") return value;
            }
            return "";
        }

        /// <summary>The material applied to a part, which is not the same as its property. Empty for other files.</summary>
        public string AppliedMaterial(string configuration)
        {
            IPartDoc part = _doc as IPartDoc;
            string database;
            return part == null ? "" : part.GetMaterialPropertyName2(configuration, out database) ?? "";
        }

        /// <summary>
        /// The mass of the active configuration in kg with three decimals. Empty if it can't be trusted, because a part
        /// without a material has a density that SOLIDWORKS made up, and null if SOLIDWORKS gave no answer.
        /// </summary>
        public string Weight(List<string> notes)
        {
            IMassProperty2 mass = _doc.Extension.CreateMassProperty2() as IMassProperty2;
            if (mass == null) { notes.Add(Name + " has no weight: SOLIDWORKS could not work out its mass."); return null; }
            mass.UseSystemUnits = true;
            if (_doc is IPartDoc && AppliedMaterial(ActiveConfiguration) == "")
            {
                IMassPropertyOverrideOptions given = mass.GetOverrideOptions() as IMassPropertyOverrideOptions;
                if (given == null || !given.OverrideMass)
                {
                    notes.Add(Name + " has no weight, because it has no material. Apply one, or type the mass under Mass Properties > Override.");
                    return "";
                }
            }
            double value = mass.Mass;
            IAssemblyDoc assembly = _doc as IAssemblyDoc;
            List<string> missing = assembly == null ? new List<string>() : MissingFrom(assembly);
            if (missing.Count > 0)
            {
                notes.Add("The weight of " + Name + " was left as it was, because these aren't on this computer: " + string.Join(", ", missing) +
                    ". Get the latest version of " + Name + ", and check it in again.");
                return null;
            }
            if (assembly != null) NoteWithoutMaterial(assembly, notes);
            return value.ToString("0.000", CultureInfo.InvariantCulture);
        }

        /// <summary>
        /// The components, at any level, whose file isn't there. SOLIDWORKS then suppresses them, and leaves them out of the mass.
        /// </summary>
        static List<string> MissingFrom(IAssemblyDoc assembly)
        {
            Array components = assembly.GetComponents(false) as Array;
            if (components == null) return new List<string>();
            return components.Cast<IComponent2>().Where(c => c.IsSuppressed()).Select(c => c.GetPathName())
                .Where(path => !IsInside(path) && !File.Exists(path)).Select(path => Path.GetFileName(path))
                .Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        }

        void NoteWithoutMaterial(IAssemblyDoc assembly, List<string> notes)
        {
            SortedSet<string> bare = new SortedSet<string>(StringComparer.OrdinalIgnoreCase);
            Array components = assembly.GetComponents(false) as Array;
            if (components != null)
                foreach (object item in components)
                {
                    IComponent2 component = (IComponent2)item;
                    IPartDoc part = component.IsSuppressed() ? null : component.GetModelDoc2() as IPartDoc;
                    string database;
                    if (part != null && (part.GetMaterialPropertyName2(component.ReferencedConfiguration, out database) ?? "") == "")
                        bare.Add(Path.GetFileName(component.GetPathName()));
                }
            if (bare.Count > 0)
                notes.Add("The weight of " + Name + " may be wrong, because these parts have no material: " + string.Join(", ", bare) + ".");
        }

        /// <summary>The data card as the vault's variables describe it. A value that couldn't be read is left out, and so kept.</summary>
        public Dictionary<string, string> ReadCard(List<Answer> variables, string kind, string weight, List<string> notes)
        {
            string configuration = ActiveConfiguration;
            Dictionary<string, string> found = Effective(configuration), card = new Dictionary<string, string>();
            foreach (Answer variable in variables)
            {
                if (variable.Has("worked_out") || variable.Is("set_by_transition") || Array.IndexOf(variable.Texts("applies_to"), kind) < 0) continue;
                string value = Value(variable, found, configuration, weight);
                if (value == null) continue;
                if (variable.Text("type") == "date" && value != "")
                {
                    DateTime day;
                    if (!DateTime.TryParse(value, out day))
                    {
                        notes.Add(variable.Text("name") + " of " + Name + " is not a date, so the data card keeps what it had: " + value);
                        continue;
                    }
                    value = day.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
                }
                card[variable.Text("name")] = value;
            }
            return card;
        }

        string Value(Answer variable, Dictionary<string, string> found, string configuration, string weight)
        {
            if (variable.Text("source") == "mass") return weight;
            string value = First(found, variable.Texts("properties"));
            if (value == "" && variable.Text("source") == "material") value = AppliedMaterial(configuration);
            return value;
        }

        /// <summary>
        /// What each configuration holds, read without switching to it. The weight is only known of the active one,
        /// because reading another one's would change what is on the screen.
        /// </summary>
        public Dictionary<string, Dictionary<string, string>> ReadConfigurations(List<Answer> variables, string kind, string weight)
        {
            Dictionary<string, Dictionary<string, string>> all = new Dictionary<string, Dictionary<string, string>>();
            if (kind == "drawing") return all;
            string active = ActiveConfiguration;
            foreach (string configuration in Configurations)
            {
                Dictionary<string, string> own = ReadProperties(configuration), values = new Dictionary<string, string>();
                foreach (Answer variable in variables)
                {
                    if (variable.Has("worked_out") || variable.Is("set_by_transition") || variable.Text("type") == "date" ||
                        Array.IndexOf(variable.Texts("applies_to"), kind) < 0) continue;
                    string source = variable.Text("source");
                    string value = source == "mass" ? (configuration == active ? weight : null) : Value(variable, own, configuration, weight);
                    if (!string.IsNullOrEmpty(value)) values[variable.Text("name")] = value;
                }
                all[configuration] = values;
            }
            return all;
        }

        /// <summary>Whether the property is linked to the mass, so that SOLIDWORKS keeps it right by itself.</summary>
        public bool LinkedToMass(string name)
        {
            foreach (string configuration in new[] { "", ActiveConfiguration }.Distinct())
            {
                ICustomPropertyManager properties = _doc.Extension.get_CustomPropertyManager(configuration);
                if (properties == null) continue;
                string value, resolved;
                bool wasResolved, linked;
                properties.Get6(name, false, out value, out resolved, out wasResolved, out linked);
                if (value != null && value.IndexOf("SW-Mass", StringComparison.OrdinalIgnoreCase) >= 0) return true;
            }
            return false;
        }

        /// <summary>
        /// Writes what is true of the whole file, such as its number. A drawing shows a configuration's own property first,
        /// so every configuration that has one gets the value too.
        /// </summary>
        public void WriteForFile(string name, string value)
        {
            WriteProperty(name, value);
            foreach (string configuration in OwnValues(name).Where(own => own.Value != value).Select(own => own.Key))
                Write(_doc.Extension.get_CustomPropertyManager(configuration), name, value);
        }

        /// <summary>The configurations that have this property themselves, with what it says.</summary>
        public Dictionary<string, string> OwnValues(string name)
        {
            Dictionary<string, string> own = new Dictionary<string, string>();
            foreach (string configuration in Configurations)
            {
                string value;
                if (ReadProperties(configuration).TryGetValue(name, out value)) own[configuration] = value;
            }
            return own;
        }

        /// <summary>Writes what is true of the active configuration, such as its weight.</summary>
        public void WriteWhereRead(string name, string value)
        {
            WriteProperty(name, value);
            string configuration = ActiveConfiguration;
            if (configuration == "") return;
            // A drawing of one configuration reads that configuration's property first.
            if (Configurations.Count > 1 || ReadProperties(configuration).ContainsKey(name))
                Write(_doc.Extension.get_CustomPropertyManager(configuration), name, value);
        }

        /// <summary>
        /// Whether it may be written in while somebody works on it. The vault keeps a file that isn't checked out here read-only,
        /// so a released one is never written.
        /// </summary>
        public bool MayWrite
        {
            get
            {
                if (_doc.IsOpenedReadOnly()) return false;
                string path = FilePath;
                return path == "" || !File.Exists(path) || (File.GetAttributes(path) & FileAttributes.ReadOnly) == 0;
            }
        }

        /// <summary>
        /// Fills a drawing's title block from its models as you work, before it is checked in. Nothing is loaded for it, and
        /// nothing is written if nothing would change.
        /// </summary>
        public void FillTitleBlock()
        {
            if (_doc is IDrawingDoc && MayWrite) CopyFromModel(new List<string>(), true);
        }

        /// <summary>The number, name and so on of the model that a drawing shows, written into the drawing.</summary>
        public void CopyFromModel(List<string> notes) { CopyFromModel(notes, false); }

        /// <param name="whole">Whether to leave all as it is unless every model shown is loaded, so that they can all be asked.</param>
        void CopyFromModel(List<string> notes, bool whole)
        {
            IDrawingDoc drawing = _doc as IDrawingDoc;
            if (drawing == null) return;
            List<Dictionary<string, string>> models = new List<Dictionary<string, string>>();
            HashSet<string> seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (IView view in Views(drawing))
            {
                IModelDoc2 model = view.ReferencedDocument;
                if (model == null)
                {
                    if (whole && !string.IsNullOrEmpty(view.GetReferencedModelName())) return;
                    continue;
                }
                CadFile shown = new CadFile(_sw, model);
                string configuration = view.ReferencedConfiguration ?? "";
                if (seen.Add(model.GetPathName() + "|" + configuration)) models.Add(shown.Effective(configuration));
            }
            if (models.Count == 0) return;

            Dictionary<string, string> own = ReadProperties(""), before = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            string record;
            if (own.TryGetValue(Names.Copied, out record))
                foreach (string line in record.Split('\n'))
                {
                    int equals = line.IndexOf('=');
                    if (equals > 0) before[line.Substring(0, equals)] = line.Substring(equals + 1).TrimEnd('\r');
                }
            List<string> copied = new List<string>(), differ = new List<string>();
            foreach (string name in Names.FromModel)
            {
                string value = First(models[0], new[] { name });
                string present = First(own, new[] { name }), taken;
                // Several models: only what they agree on.
                if (value == "" || models.Exists(model => First(model, new[] { name }) != value))
                {
                    // What was taken before is still noted, so that it can follow the model again later.
                    if (before.TryGetValue(name, out taken) && present == taken) copied.Add(name + "=" + taken);
                    continue;
                }
                if (present == "" || present == value || (before.TryGetValue(name, out taken) && present == taken))
                {
                    if (present != value) WriteProperty(name, value);
                    copied.Add(name + "=" + value);
                }
                else differ.Add(name + " (" + present + " here, " + value + " in the model)");
            }
            bool noted = copied.All(line =>
            {
                int equals = line.IndexOf('=');
                string taken;
                return before.TryGetValue(line.Substring(0, equals), out taken) && taken == line.Substring(equals + 1);
            });
            if (copied.Count > 0 && !(noted && copied.Count == before.Count)) WriteProperty(Names.Copied, string.Join("\n", copied));
            if (differ.Count > 0) notes.Add(Name + " keeps what was typed, although it differs from the model: " + string.Join(", ", differ) + ".");
        }

        /// <summary>A drawing works out a linked weight in its own unit, which title blocks expect to be kg.</summary>
        public bool WeighsInKilograms
        {
            get
            {
                return _doc.Extension.GetUserPreferenceInteger((int)swUserPreferenceIntegerValue_e.swUnitsMassPropMass,
                    (int)swUserPreferenceOption_e.swDetailingNoOptionSpecified) == (int)swUnitsMassPropMass_e.swUnitsMassPropMass_Kilograms;
            }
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

            foreach (IComponent2 component in Placed(_doc))
            {
                string path = component.GetPathName();
                if (used.ContainsKey(path) && !component.IsSuppressed()) used[path]++;
            }
            // Drawings, derived parts and files that are only used suppressed still need their reference.
            foreach (string path in new List<string>(used.Keys)) used[path] = Math.Max(1, used[path]);
            return used;
        }

        /// <summary>The same, with the configuration of each that is used.</summary>
        public List<Use> ReadUses()
        {
            Dictionary<string, int> used = ReadReferences();
            List<Use> uses = new List<Use>();
            foreach (IComponent2 component in Placed(_doc))
            {
                string path = component.GetPathName(), configuration = component.ReferencedConfiguration;
                if (!used.ContainsKey(path) || component.IsSuppressed()) continue;
                Use same = uses.Find(u => u.Configuration == configuration && string.Equals(u.Path, path, StringComparison.OrdinalIgnoreCase));
                if (same != null) same.Quantity++;
                else uses.Add(new Use { Path = path, Configuration = configuration, Quantity = 1 });
            }
            foreach (KeyValuePair<string, int> file in used)
                if (!uses.Exists(u => string.Equals(u.Path, file.Key, StringComparison.OrdinalIgnoreCase)))
                    uses.Add(new Use { Path = file.Key, Quantity = file.Value });
            return uses;
        }

        /// <summary>
        /// The components that this assembly itself places. A virtual one is no file, and what is in it is placed by this
        /// assembly too, because it is stored nowhere else.
        /// </summary>
        static List<IComponent2> Placed(IModelDoc2 doc)
        {
            List<IComponent2> placed = new List<IComponent2>();
            IAssemblyDoc assembly = doc as IAssemblyDoc;
            if (assembly != null) Place(assembly.GetComponents(true) as Array, placed);
            return placed;
        }

        static void Place(Array components, List<IComponent2> placed)
        {
            if (components == null) return;
            foreach (object item in components)
            {
                IComponent2 component = (IComponent2)item;
                if (component.IsVirtual) Place(component.GetChildren() as Array, placed);
                else placed.Add(component);
            }
        }

        /// <summary>
        /// Makes a copy of a library part a part like any other. SOLIDWORKS looks for one that is marked as Toolbox's in the Toolbox
        /// folder, so on another computer the assembly could end up with that one.
        /// </summary>
        public void MarkCopied(string record)
        {
            if (_doc is IPartDoc && _doc.Extension.ToolboxPartType != (int)swToolBoxPartType_e.swNotAToolboxPart)
            {
                _doc.Extension.ToolboxPartType = (int)swToolBoxPartType_e.swNotAToolboxPart;
                if (_doc.Extension.ToolboxPartType != (int)swToolBoxPartType_e.swNotAToolboxPart)
                    throw new VaultException("SOLIDWORKS could not make the copy of " + Name + " an ordinary part instead of a Toolbox part.");
            }
            WriteProperty(Names.Library, record + "|" + Names.Untouched);
        }

        /// <summary>From now on a copy of a library part may have something of its own, which the library's file doesn't.</summary>
        public void MarkTouched()
        {
            string record;
            if (ReadProperties("").TryGetValue(Names.Library, out record) && record.EndsWith("|" + Names.Untouched, StringComparison.Ordinal))
                WriteProperty(Names.Library, record.Substring(0, record.Length - Names.Untouched.Length - 1));
        }

        /// <summary>
        /// The configurations of one part that an open assembly or drawing uses, in any configuration of its own. Null if that
        /// can't be told. What is inside a virtual assembly isn't looked at: one that uses a part from outside the vault folder
        /// is refused before this matters (Library.Plan).
        /// </summary>
        public static HashSet<string> ConfigurationsUsed(IModelDoc2 doc, string part)
        {
            Func<string, bool> same = path => string.Equals(path, part, StringComparison.OrdinalIgnoreCase);
            HashSet<string> used = new HashSet<string>();
            if (doc is IDrawingDoc)
            {
                foreach (IView view in Views((IDrawingDoc)doc)) if (same(view.GetReferencedModelName())) used.Add(view.ReferencedConfiguration ?? "");
                return used;
            }
            if (!(doc is IAssemblyDoc)) return null;
            foreach (string name in Strings(doc.GetConfigurationNames()))
            {
                IConfiguration configuration = doc.GetConfigurationByName(name) as IConfiguration;
                IComponent2 root = configuration == null ? null : configuration.GetRootComponent3(false) as IComponent2;
                Array components = root == null ? null : root.GetChildren() as Array;
                if (components == null) return null;
                foreach (IComponent2 component in components) if (same(component.GetPathName())) used.Add(component.ReferencedConfiguration);
            }
            return used;
        }

        /// <summary>What an open file uses as it is in SOLIDWORKS now, which can be more than was saved.</summary>
        public static List<string> InMemory(IModelDoc2 doc)
        {
            IDrawingDoc drawing = doc as IDrawingDoc;
            IEnumerable<string> used = drawing == null ? Placed(doc).Select(c => c.GetPathName()) : Views(drawing).Select(v => v.GetReferencedModelName());
            return used.Where(path => !string.IsNullOrEmpty(path) && !IsInside(path)).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        }

        static List<IView> Views(IDrawingDoc drawing)
        {
            List<IView> all = new List<IView>();
            Array sheets = drawing.GetViews() as Array;
            if (sheets != null)
                foreach (object sheet in sheets)
                {
                    Array views = sheet as Array;
                    // The first is the sheet itself.
                    if (views != null) all.AddRange(views.Cast<IView>().Skip(1));
                }
            return all;
        }

        /// <summary>The files that a saved file uses directly. It need not be open, but only then is it known what a virtual assembly in it uses.</summary>
        public static List<string> Dependencies(ISldWorks sw, string file)
        {
            List<string> used = Used(sw, file, false, true);
            foreach (string path in InVirtual(sw, file))
                if (!used.Contains(path, StringComparer.OrdinalIgnoreCase)) used.Add(path);
            return used;
        }

        /// <summary>The files used by the virtual assemblies in an open assembly.</summary>
        public static List<string> InVirtual(ISldWorks sw, string file)
        {
            List<IComponent2> inside = new List<IComponent2>();
            IAssemblyDoc assembly = HasVirtualAssembly(sw, file) ? sw.GetOpenDocumentByName(file) as IAssemblyDoc : null;
            Array components = assembly == null ? null : assembly.GetComponents(true) as Array;
            if (components == null) return new List<string>();
            List<IComponent2> holders = components.Cast<IComponent2>().Where(c => c.IsVirtual).ToList();
            Place(holders.ToArray(), inside);
            // A suppressed one shows nothing of what is in it, but SOLIDWORKS has unpacked it.
            IEnumerable<string> hidden = holders.Where(c => c.IsSuppressed()).SelectMany(c => Unpacked(sw, c.GetPathName()));
            return inside.Select(c => c.GetPathName()).Union(hidden, StringComparer.OrdinalIgnoreCase).ToList();
        }

        /// <summary>What a virtual assembly uses, by the file that SOLIDWORKS unpacked it to, and those in it by theirs.</summary>
        static IEnumerable<string> Unpacked(ISldWorks sw, string file)
        {
            foreach (string path in Listed(sw, file, false, true))
                if (!IsInside(path)) yield return path;
                else if (FileStatus.KindOf(path) == "assembly")
                    foreach (string deeper in Unpacked(sw, path)) yield return deeper;
        }

        public static bool HasVirtualAssembly(ISldWorks sw, string file)
        {
            return FileStatus.KindOf(file) == "assembly" && Listed(sw, file, false, false).Any(path => IsInside(path) && FileStatus.KindOf(path) == "assembly");
        }

        /// <summary>The same, at every level.</summary>
        public static List<string> AllDependencies(ISldWorks sw, string file) { return Used(sw, file, true, true); }

        /// <summary>The paths written in the file itself, whether or not there is anything at them.</summary>
        public static List<string> StoredPaths(ISldWorks sw, string file) { return Used(sw, file, false, false); }

        /// <summary>The same, with the assembly that a part was made in, if it follows that.</summary>
        public static List<string> StoredPathsAndContext(ISldWorks sw, string file)
        {
            return Listed(sw, file, false, false).Where(path => !IsInside(path)).ToList();
        }

        static List<string> Used(ISldWorks sw, string file, bool allLevels, bool search)
        {
            // A part that was made in an assembly, or mirrored there, points back at that assembly. It is a part of it and
            // doesn't use it, and neither could be in the vault first.
            bool part = FileStatus.KindOf(file) == "part";
            return Listed(sw, file, allLevels, search).Where(path => !IsInside(path) && !(part && FileStatus.KindOf(path) == "assembly")).ToList();
        }

        static List<string> Listed(ISldWorks sw, string file, bool allLevels, bool search)
        {
            // SOLIDWORKS returns name, path, name, path, and so on.
            return Strings(sw.GetDocumentDependencies2(file, allLevels, search, false)).Where((text, i) => i % 2 == 1).ToList();
        }

        /// <summary>
        /// Whether this is a virtual component, which is stored inside the assembly itself. It is called Name^Assembly, and
        /// SOLIDWORKS unpacks it in a temporary folder VC~~. The name alone says little, because any file may have a caret in it.
        /// </summary>
        internal static bool IsInside(string path)
        {
            return Path.GetFileName(path).Contains("^") && path.IndexOf("\\VC~~\\", StringComparison.OrdinalIgnoreCase) >= 0;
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
