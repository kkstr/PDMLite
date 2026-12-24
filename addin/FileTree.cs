using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using SolidWorks.Interop.sldworks;

namespace PdmLite
{
    /// <summary>A file and, below it, the files it uses.</summary>
    public class FileNode
    {
        public readonly string Path;
        public readonly List<FileNode> Children = new List<FileNode>();

        public FileNode(string path) { Path = path; }

        public string Name { get { return System.IO.Path.GetFileName(Path); } }

        /// <summary>Every file once, each after the files it uses. Check-ins and releases need that order.</summary>
        public List<FileNode> PartsFirst()
        {
            List<FileNode> files = new List<FileNode>();
            Collect(files, new HashSet<string>(StringComparer.OrdinalIgnoreCase));
            return files;
        }

        void Collect(List<FileNode> files, HashSet<string> seen)
        {
            if (!seen.Add(Path)) return;
            foreach (FileNode child in Children) child.Collect(files, seen);
            files.Add(this);
        }
    }

    /// <summary>Reads what files use. Must run on the SOLIDWORKS thread.</summary>
    public class FileTree
    {
        readonly ISldWorks _sw;
        /// <summary>What a file uses only changes when it is saved, and asking is slow for large assemblies.</summary>
        readonly Dictionary<string, KeyValuePair<DateTime, List<string>>> _known =
            new Dictionary<string, KeyValuePair<DateTime, List<string>>>(StringComparer.OrdinalIgnoreCase);

        public FileTree(ISldWorks sw) { _sw = sw; }

        public FileNode Read(string path)
        {
            return Read(path, new Dictionary<string, FileNode>(StringComparer.OrdinalIgnoreCase),
                new HashSet<string>(StringComparer.OrdinalIgnoreCase));
        }

        FileNode Read(string path, Dictionary<string, FileNode> done, HashSet<string> above)
        {
            FileNode node;
            if (done.TryGetValue(path, out node)) return node;
            node = new FileNode(path);
            above.Add(path);
            foreach (string used in Uses(path))
                // A part made inside an assembly can point back at that assembly.
                if (!above.Contains(used)) node.Children.Add(Read(used, done, above));
            above.Remove(path);
            done[path] = node;
            return node;
        }

        List<string> Uses(string path)
        {
            if (_sw == null || !VaultActions.IsCadFile(path) || !File.Exists(path)) return new List<string>();
            // A component that was just put in, or a view, isn't in the saved file yet.
            IModelDoc2 doc = _sw.GetOpenDocumentByName(path) as IModelDoc2;
            if (doc is IAssemblyDoc && doc.GetSaveFlag()) return CadFile.InMemory(doc);
            if (doc is IDrawingDoc && doc.GetSaveFlag()) return Saved(path).Union(CadFile.InMemory(doc), StringComparer.OrdinalIgnoreCase).ToList();
            return Saved(path);
        }

        List<string> Saved(string path)
        {
            DateTime saved = File.GetLastWriteTimeUtc(path);
            KeyValuePair<DateTime, List<string>> known;
            if (_known.TryGetValue(path, out known) && known.Key == saved) return known.Value;
            List<string> used = CadFile.Dependencies(_sw, path);
            // What is in a virtual assembly is only known while it is open.
            if (!CadFile.HasVirtualAssembly(_sw, path)) _known[path] = new KeyValuePair<DateTime, List<string>>(saved, used);
            return used;
        }
    }
}
