// Reads the property files of SOLIDWORKS' Property Tab Builder, and works out what would change in the vault.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Xml;
using System.Xml.Linq;

namespace PdmLite
{
    public class ImportError : Exception
    {
        public ImportError(string message) : base(message) { }
    }

    /// <summary>One thing that could be done, with a tick box of its own.</summary>
    public class ImportChange
    {
        public string Title, Details;
        public bool Ticked = true;
        internal ImportJob Job;
        internal Action<Dictionary<string, object>> Apply;
    }

    /// <summary>A variable to make or change.</summary>
    public class ImportJob
    {
        public string Name;
        /// <summary>0 for a new one.</summary>
        public int Id;
        public Dictionary<string, object> Body;
    }

    public class ImportPlan
    {
        public readonly List<ImportChange> Changes = new List<ImportChange>();
        public readonly List<string> Skipped = new List<string>();

        /// <summary>A field as the property files have it, gathered from all of them.</summary>
        class Field
        {
            public string Label, Type = "text";
            public readonly List<string> Properties = new List<string>(), Values = new List<string>(), Kinds = new List<string>();
        }

        static readonly string[] VaultOwn = { "Part No", "PartNo", "Part Number", "Revision", "State", "Release Date" };

        static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        static void AddNew(List<string> to, string value)
        {
            if (value != "" && !to.Any(had => Same(had, value))) to.Add(value);
        }

        static string Plain(string text) { return (text ?? "").Trim().TrimEnd(':').Trim(); }

        static void Read(string file, List<Field> fields)
        {
            string name = Path.GetFileName(file);
            string end = Path.GetExtension(file).ToLowerInvariant();
            string kind = end == ".prtprp" ? "part" : end == ".asmprp" ? "assembly" : end == ".drwprp" ? "drawing" : null;
            if (kind == null) throw new ImportError(name + " is not a property file (.prtprp, .asmprp or .drwprp).");
            XDocument document;
            try
            {
                if (new FileInfo(file).Length > 4000000) throw new ImportError(name + " is too large to be a property file.");
                XmlReaderSettings settings = new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null };
                using (XmlReader reader = XmlReader.Create(file, settings)) document = XDocument.Load(reader);
            }
            catch (XmlException) { throw new ImportError(name + " can't be read as a property file."); }
            catch (IOException e) { throw new ImportError(name + " can't be opened: " + e.Message); }
            catch (UnauthorizedAccessException e) { throw new ImportError(name + " can't be opened: " + e.Message); }

            foreach (XElement control in document.Descendants().Where(e => e.Name.LocalName == "Control"))
            {
                string property = Plain((string)control.Attribute("PropName"));
                string label = Plain((string)control.Attribute("Label"));
                if (label == "") label = property;
                if (property == "") property = label;
                if (label == "") continue;
                string type = (string)control.Attribute("Type") ?? "";
                Field field = fields.FirstOrDefault(f => Same(f.Label, label) || f.Properties.Any(p => Same(p, property)));
                if (field == null) fields.Add(field = new Field { Label = label, Type = Same(type, "Number") ? "number" : Same(type, "CheckBox") ? "yes_no" : "text" });
                AddNew(field.Properties, property);
                AddNew(field.Kinds, kind);
                foreach (XElement item in control.Descendants().Where(e => e.Name.LocalName == "Item")) AddNew(field.Values, item.Value.Trim());
            }
        }

        static string Listed(IEnumerable<string> texts)
        {
            List<string> all = texts.ToList();
            return all.Count <= 6 ? string.Join(", ", all) : string.Join(", ", all.Take(6)) + " and " + (all.Count - 6) + " more";
        }

        static string Files(IEnumerable<string> kinds)
        {
            return string.Join(", ", VariablesPage.Kinds.Where(kinds.Contains).Select(k => VariablesPage.KindNames[Array.IndexOf(VariablesPage.Kinds, k)].ToLowerInvariant()));
        }

        static bool Fits(string text) { return text.Length <= 200 && !text.Any(char.IsControl); }

        public static ImportPlan Make(IEnumerable<string> files, List<object> variables)
        {
            List<Field> fields = new List<Field>();
            foreach (string file in files) Read(file, fields);
            if (fields.Count == 0) throw new ImportError("There are no fields in what was chosen.");

            ImportPlan plan = new ImportPlan();
            Dictionary<int, ImportJob> jobs = new Dictionary<int, ImportJob>();
            foreach (Field field in fields)
            {
                if (VaultOwn.Any(own => Same(own, field.Label) || field.Properties.Any(p => Same(p, own))))
                {
                    plan.Skipped.Add(field.Label + ": the vault fills this in itself.");
                    continue;
                }
                if (field.Label.Length > 64 || !field.Properties.All(Fits) || !field.Values.All(Fits) || field.Label.Any(char.IsControl))
                {
                    plan.Skipped.Add((field.Label.Length > 64 ? field.Label.Substring(0, 64) + "..." : field.Label) + ": a name or text in it is too long.");
                    continue;
                }
                // By its label first, then by any of its properties.
                object had = variables.FirstOrDefault(v => Same(Json.Text(v, "name"), field.Label))
                    ?? variables.FirstOrDefault(v => VariablesPage.PropertiesOf(v).Any(p => field.Properties.Any(q => Same(p, q))))
                    ?? variables.FirstOrDefault(v => field.Properties.Any(p => Same(Json.Text(v, "name"), p)));
                if (had == null) plan.New(field);
                else plan.Change(field, had, jobs);
            }
            return plan;
        }

        void New(Field field)
        {
            Dictionary<string, object> body = Json.Object("name", field.Label, "type", field.Type, "unit", "",
                "values", field.Type == "text" ? field.Values : new List<string>(), "applies_to", field.Kinds,
                "required_for_release", false, "property", field.Properties[0], "properties", field.Properties, "source", "property");
            string details = VariablesPage.TypeName(field.Type) + ", read from " + Listed(field.Properties) + ", for " + Files(field.Kinds) + ".";
            if (field.Type == "text" && field.Values.Count > 0) details += " Suggests: " + Listed(field.Values) + ".";
            Changes.Add(new ImportChange
            {
                Title = "New: " + field.Label, Details = details,
                Job = new ImportJob { Name = field.Label, Body = body }, Apply = delegate { },
            });
        }

        void Change(Field field, object had, Dictionary<int, ImportJob> jobs)
        {
            int id = Json.Int(had, "id");
            string name = Json.Text(had, "name"), type = Json.Text(had, "type");
            if (Json.Is(had, "retired"))
            {
                Skipped.Add(name + ": it is retired.");
                return;
            }
            ImportJob job;
            if (!jobs.TryGetValue(id, out job)) jobs[id] = job = new ImportJob { Id = id, Name = name, Body = (Dictionary<string, object>)Json.Copy(had) };

            List<string> said = new List<string>();
            List<string> properties = VariablesPage.PropertiesOf(had);
            // The file's come first, and those of before are tried after them.
            List<string> wanted = new List<string>(field.Properties);
            foreach (string property in properties) AddNew(wanted, property);
            if (!wanted.SequenceEqual(properties)) said.Add("Read from " + Listed(wanted) + " (now " + Listed(properties) + ").");

            // File types are only added: one file alone doesn't say which others have the field.
            List<string> kinds = Json.Texts(had, "applies_to");
            List<string> added = field.Kinds.Where(k => !kinds.Contains(k)).ToList();
            if (added.Count > 0) said.Add("Also for " + Files(added) + ".");

            List<string> values = Json.Texts(had, "values");
            List<string> offered = new List<string>(field.Values);
            foreach (string value in values) AddNew(offered, value);
            bool lists = (type == "text" || type == "list") && !Json.Is(had, "set_by_transition") && Json.Text(had, "worked_out") == "";
            if (lists && field.Values.Count > 0 && !offered.SequenceEqual(values))
                said.Add((type == "list" ? "Allows: " : "Suggests: ") + Listed(offered) + ".");
            else offered = values;

            if (field.Type != "text" && field.Type != type)
                Skipped.Add(name + ": the file has it as " + VariablesPage.TypeName(field.Type).ToLowerInvariant() + ", and its type stays " +
                    VariablesPage.TypeName(type).ToLowerInvariant() + ".");

            if (said.Count > 0)
                Changes.Add(new ImportChange
                {
                    Title = "Change: " + name, Details = string.Join(" ", said), Job = job,
                    Apply = delegate(Dictionary<string, object> body)
                    {
                        body["property"] = wanted[0];
                        body["properties"] = wanted;
                        body["applies_to"] = kinds.Concat(added).ToList();
                        body["values"] = offered;
                    },
                });
            if (!Same(name, field.Label))
                Changes.Add(new ImportChange
                {
                    Title = "Rename " + name + " to " + field.Label, Ticked = false, Job = job,
                    Details = "The file labels it so. The old name keeps meaning the same variable.",
                    Apply = delegate(Dictionary<string, object> body) { body["name"] = field.Label; },
                });
            else if (said.Count == 0) Skipped.Add(name + ": already as in the file.");
        }

        /// <summary>What to send for the changes that are ticked.</summary>
        public List<ImportJob> Jobs(List<bool> ticked)
        {
            List<ImportJob> jobs = new List<ImportJob>();
            for (int i = 0; i < Changes.Count; i++)
            {
                if (!ticked[i]) continue;
                Changes[i].Apply(Changes[i].Job.Body);
                if (!jobs.Contains(Changes[i].Job)) jobs.Add(Changes[i].Job);
            }
            return jobs;
        }
    }
}
