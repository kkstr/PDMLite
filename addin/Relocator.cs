using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using SolidWorks.Interop.sldworks;

namespace PdmLite
{
    /// <summary>What the user is asked before a file is renamed or moved, and the answers.</summary>
    public class RelocationQuestion
    {
        readonly Answer _about;

        public RelocationQuestion(Answer about)
        {
            _about = about;
            NewName = FileName;
            Folder = OldFolder;
            WithDrawing = Drawing != "";
        }

        public string FileName { get { return _about.Part("file").Text("name"); } }
        public string OldFolder { get { return _about.Part("file").Text("folder"); } }
        /// <summary>The drawing with the same name, or an empty text.</summary>
        public string Drawing { get { return _about.Part("drawing").Text("name"); } }
        public string[] Folders { get { return _about.Texts("folders"); } }

        /// <summary>The answers. The name includes the file type.</summary>
        public string NewName, Folder;
        public bool WithDrawing;

        static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        /// <summary>The folder as the vault writes it.</summary>
        static string Clean(string folder)
        {
            return string.Join("/", folder.Split(new[] { '/', '\\' }, StringSplitOptions.RemoveEmptyEntries).Select(p => p.Trim()));
        }

        /// <summary>What to ask of the vault. Empty if nothing changes.</summary>
        public List<object> Moves()
        {
            List<object> moves = new List<object>();
            string folder = Clean(Folder);
            if (NewName != FileName || folder != OldFolder) moves.Add(new { name = FileName, new_name = NewName, folder = folder });
            if (moves.Count > 0 && WithDrawing && Drawing != "")
                moves.Add(new { name = Drawing, new_name = Path.GetFileNameWithoutExtension(NewName) + Path.GetExtension(Drawing), folder = folder });
            return moves;
        }

        /// <summary>The files whose content has to follow.</summary>
        public List<Answer> Users()
        {
            List<Answer> users = new List<Answer>();
            // To Windows, a change between upper and lower case is no change.
            if (Same(NewName, FileName) && Same(Clean(Folder), OldFolder)) return users;
            users.AddRange(_about.List("users"));
            if (WithDrawing)
                foreach (Answer user in _about.List("drawing_users"))
                    if (!users.Any(known => known.Text("name") == user.Text("name"))) users.Add(user);
            return users;
        }
    }

    /// <summary>
    /// Renames and moves files in the vault, together with the paths inside the assemblies and drawings that use them. Those
    /// are changed in fresh copies, so until the vault accepts everything at once, nothing has changed anywhere.
    /// </summary>
    class Relocator
    {
        internal class Window { public string Path; public bool WasActive; }
        internal class Step { public string From, To; }

        readonly ISldWorks _sw;
        readonly Helper _helper;
        readonly IUser _user;
        readonly Func<string, IModelDoc2> _open;
        /// <summary>What the user is told when files can't be closed.</summary>
        public string Nothing = "Nothing was renamed or moved.";

        /// <param name="sw">SOLIDWORKS, or null if it isn't running and no SOLIDWORKS file has to change.</param>
        /// <param name="open">Opens a file in SOLIDWORKS.</param>
        public Relocator(ISldWorks sw, Helper helper, IUser user, Func<string, IModelDoc2> open)
        {
            _sw = sw;
            _helper = helper;
            _user = user;
            _open = open;
        }

        /// <param name="held">Files checked out here. They aren't in the vault as they are now, so they are changed in place.</param>
        public void Run(List<object> moves, IEnumerable<string> held)
        {
            Answer prepared = _helper.Send(new { moves = moves }, "prepare-relocation");
            string staging = prepared.Text("staging");
            List<string> notes = new List<string>();
            try
            {
                List<Step> steps = prepared.List("moves").ConvertAll(m => new Step { From = m.Text("from"), To = m.Text("to") });
                List<Answer> users = prepared.List("users");
                HashSet<string> affected = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                foreach (Step step in steps) affected.Add(step.From);
                foreach (Answer user in users) affected.Add(user.Text("path"));

                List<Window> closed = new List<Window>();
                bool done = false;
                try
                {
                    if (_sw != null) Close(affected, closed);
                    List<object> changed = new List<object>();
                    foreach (Answer user in users)
                    {
                        string copy = user.Text("copy");
                        if (VaultActions.IsCadFile(copy)) Repoint(copy, steps);
                        changed.Add(new { name = user.Text("name"), version = user.Number("version"), copy = copy });
                    }
                    Answer answer = _helper.Send(new { moves = moves, users = changed }, "relocate");
                    done = true;
                    notes.AddRange(answer.Texts("problems"));
                    foreach (string path in held)
                    {
                        try { Repoint(path, steps); }
                        catch (VaultException ex) { notes.Add(ex.Message); }
                    }
                }
                finally { Reopen(closed, done ? steps : new List<Step>(), notes); }
            }
            finally
            {
                // Only holds copies of what is in the vault.
                try { Directory.Delete(staging, true); }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
            if (notes.Count > 0)
                _user.Tell("The vault is up to date, but not everything on this computer is:\n\n" + string.Join("\n", notes));
        }

        /// <summary>Changes the paths stored in a closed file, and reads them back to be sure.</summary>
        internal void Repoint(string file, List<Step> steps)
        {
            string name = Path.GetFileName(file);
            RequireOutside(file, steps);
            foreach (string used in CadFile.StoredPathsAndContext(_sw, file))
            {
                Step step = StepFor(used, steps);
                if (step != null && !Same(used, step.To)) _sw.ReplaceReferencedDocument(file, used, step.To);
            }
            foreach (string used in CadFile.StoredPathsAndContext(_sw, file))
            {
                Step step = StepFor(used, steps);
                if (step != null && !Same(used, step.To))
                    throw new VaultException("SOLIDWORKS could not change the path of " + Path.GetFileName(used) + " in " + name + ".");
            }
        }

        /// <summary>
        /// SOLIDWORKS can't change the paths in a virtual assembly while the assembly that holds it is closed, and doesn't
        /// list them either. So it is opened to look.
        /// </summary>
        void RequireOutside(string file, List<Step> steps)
        {
            if (!CadFile.HasVirtualAssembly(_sw, file)) return;
            // One that is open is the user's, and stays open.
            List<string> inside = _sw.GetOpenDocumentByName(file) != null ? CadFile.InVirtual(_sw, file)
                : VaultActions.WithHidden(_sw, _open, file, delegate { return CadFile.InVirtual(_sw, file); });
            string used = inside.Find(path => StepFor(path, steps) != null && !Same(path, StepFor(path, steps).To));
            if (used != null)
                throw new VaultException(Path.GetFileName(used) + " is used by a virtual component of " + Path.GetFileName(file) +
                    ", and SOLIDWORKS can't change its path in there. Check out " + Path.GetFileName(file) +
                    ", save that component as a file of its own (right-click it), check it in, and try again.");
        }

        /// <summary>By name alone, because names are unique in the vault and the file may have been stored elsewhere once.</summary>
        static Step StepFor(string used, List<Step> steps)
        {
            return steps.Find(step => Same(Path.GetFileName(step.From), Path.GetFileName(used)));
        }

        static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        List<IModelDoc2> Loaded()
        {
            Array docs = _sw.GetDocuments() as Array;
            return docs == null ? new List<IModelDoc2>() : docs.Cast<IModelDoc2>().ToList();
        }

        /// <summary>
        /// Closes the affected files and everything open that uses them, because SOLIDWORKS holds on to files by their path.
        /// </summary>
        internal void Close(HashSet<string> affected, List<Window> closed) { Close(affected, closed, new List<string>()); }

        /// <param name="copied">Files whose changes are taken care of, so that they can be closed without asking.</param>
        internal void Close(HashSet<string> affected, List<Window> closed, List<string> copied)
        {
            // Every open file that is affected or uses something that is, with the number of files it uses. The affected files
            // themselves may be missing from SOLIDWORKS' list, if an assembly loaded them as lightweight.
            Dictionary<IModelDoc2, int> uses = new Dictionary<IModelDoc2, int>();
            foreach (IModelDoc2 doc in Loaded())
            {
                string path = doc.GetPathName();
                List<string> used = path == "" ? new List<string>() : CadFile.AllDependencies(_sw, path);
                if (affected.Contains(path) || used.Any(affected.Contains)) uses[doc] = used.Distinct(StringComparer.OrdinalIgnoreCase).Count();
            }
            List<IModelDoc2> involved = uses.Keys.ToList();

            List<IModelDoc2> changed = involved.Concat(GoingToo(involved)).Where(doc => doc.GetSaveFlag() && !copied.Contains(doc.GetPathName(), StringComparer.OrdinalIgnoreCase)).ToList();
            List<string> unsaved = Names(changed.Where(doc => !doc.IsOpenedReadOnly()));
            if (unsaved.Count > 0) throw new VaultException("Save or close these first: " + string.Join(", ", unsaved) + ". " + Nothing);
            List<string> lost = Names(changed);
            // SOLIDWORKS also says this of files it only rebuilt.
            if (lost.Count > 0 && !_user.Discard("These have to be closed and opened again: " + string.Join(", ", lost) + ".\n\nSOLIDWORKS " +
                "has changes in them that can't be saved, because they aren't checked out. If you made changes that matter, cancel.", "Discard changes"))
                throw new VaultException(Nothing);

            IModelDoc2 active = _sw.ActiveDoc as IModelDoc2;
            string front = active == null ? "" : active.GetPathName();
            // Noted first, because closing a drawing can take the window of its assembly along, which still has to come back.
            HashSet<string> windows = new HashSet<string>(involved.Where(VaultActions.HasWindow).Select(doc => doc.GetPathName()), StringComparer.OrdinalIgnoreCase);
            // What uses a file always uses more files than it, so this closes assemblies before their parts.
            foreach (string path in involved.OrderByDescending(doc => uses[doc]).Select(doc => doc.GetPathName()).ToList())
            {
                IModelDoc2 doc = _sw.GetOpenDocumentByName(path) as IModelDoc2;
                // Whatever is still loaded when its turn comes has a window of its own.
                if (doc != null || windows.Contains(path)) closed.Add(new Window { Path = path, WasActive = Same(path, front) });
                if (doc != null) _sw.CloseDoc(doc.GetTitle());
            }
            List<string> left = Names(Loaded().Where(doc => affected.Contains(doc.GetPathName())));
            if (left.Count > 0)
                throw new VaultException("Something open in SOLIDWORKS still uses " + string.Join(", ", left) + ". Close it first. " + Nothing);
        }

        /// <summary>
        /// The other files that go when these are closed, and their changes with them: open only as part of another file, and not
        /// used by one that stays open. A virtual component is saved with its assembly, which counts as changed itself.
        /// </summary>
        List<IModelDoc2> GoingToo(List<IModelDoc2> closing)
        {
            HashSet<string> gone = new HashSet<string>(closing.Select(doc => doc.GetPathName()), StringComparer.OrdinalIgnoreCase),
                kept = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            List<IModelDoc2> others = Loaded().Where(doc => !gone.Contains(doc.GetPathName())).ToList();
            foreach (IModelDoc2 doc in others.Where(VaultActions.HasWindow))
            {
                // One that was never saved is only known by what is in it now.
                List<string> used = CadFile.InMemory(doc);
                foreach (string path in used.Concat(doc.GetPathName() == "" ? used : new List<string> { doc.GetPathName() }).Distinct().ToList())
                {
                    kept.Add(path);
                    kept.UnionWith(CadFile.AllDependencies(_sw, path));
                }
            }
            return others.Where(doc => !VaultActions.HasWindow(doc) && doc.GetPathName() != "" && !CadFile.IsInside(doc.GetPathName()) && !kept.Contains(doc.GetPathName())).ToList();
        }

        static List<string> Names(IEnumerable<IModelDoc2> docs)
        {
            return docs.Select(doc => Path.GetFileName(doc.GetPathName())).ToList();
        }

        /// <summary>Opens again what was closed, where it was.</summary>
        internal void Reopen(List<Window> closed, List<string> notes) { Reopen(closed, new List<Step>(), notes); }

        internal void Reopen(List<Window> closed, List<Step> steps, List<string> notes)
        {
            // The one that was in front goes last, so that it ends up there again.
            foreach (Window window in closed.OrderBy(w => w.WasActive))
            {
                Step step = steps.Find(s => Same(s.From, window.Path));
                string path = step == null ? window.Path : step.To;
                try
                {
                    int errors = 0;
                    IModelDoc2 doc = _sw.GetOpenDocumentByName(path) as IModelDoc2 ?? _open(path);
                    _sw.ActivateDoc3(doc.GetTitle(), false, 1, ref errors);
                }
                catch (VaultException ex) { notes.Add(ex.Message); }
            }
        }
    }
}
