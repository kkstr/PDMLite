using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>What happens at check-in to a file outside the vault folder that an assembly or drawing uses.</summary>
    public enum Taking
    {
        /// <summary>Only files that aren't checked in now use it, so it stays as it is.</summary>
        Leave,
        /// <summary>A copy goes into the vault folder and the vault.</summary>
        Copy,
        /// <summary>The vault has it already, and that one is used.</summary>
        Use,
        /// <summary>The vault has it already, without a size that is used here. It gets a new version from the library.</summary>
        Update,
    }

    /// <summary>One file outside the vault folder, with what becomes of it.</summary>
    public class Outsider
    {
        public string Path;
        public Taking How;
        /// <summary>Where the vault's copy is, or will be.</summary>
        public string Target = "";
        /// <summary>What the check-in window says about it, and why it can't be done, or an empty text.</summary>
        public string Note = "", Problem = "";
        /// <summary>The files that use it directly and can be changed.</summary>
        public readonly List<string> Users = new List<string>();
        /// <summary>Those that use it too, and can't be changed because they aren't checked out here.</summary>
        public readonly List<string> Others = new List<string>();

        internal bool Toolbox, Unsaved;
        internal string Record = "";
        public string Name { get { return System.IO.Path.GetFileName(Path); } }
    }

    /// <summary>
    /// Takes parts from outside the vault folder, such as Toolbox parts, into it. They are copied, and what uses them is
    /// pointed at the copy. The files outside are never written to, and neither is their read-only setting.
    /// </summary>
    public class Library
    {
        const string Hardware = "Hardware", Misc = "Misc Hardware";

        /// <summary>
        /// Where Toolbox parts go under Hardware, by the name of the Toolbox folder they are in. The deepest folder with a name in
        /// this list decides, and Misc Hardware takes what has none: pins, keys, rings, seals, sprockets, standoffs and so on.
        /// The folders on the right are the ribbons of k's parts generator, which saves there too.
        /// </summary>
        static readonly string[][] Categories =
        {
            new[] { "Bolts & Screws", "bolts and screws", "bolts and studs", "screws", "studs" },
            new[] { "Nuts & Washers", "nuts", "washers", "washers and rings" },
            new[] { "Bearings", "bearings", "bearing" },
            new[] { "Weldments", "structural members" },
            new[] { "Gears", "gears" },
            // Retaining rings, in a folder that is mostly washers.
            new[] { Misc, "rings" },
        };

        readonly VaultActions _actions;
        readonly ISldWorks _sw;
        readonly Helper _helper;
        readonly IUser _user;
        readonly Func<string, IModelDoc2> _open;
        /// <summary>From the top down: what uses a file comes before it.</summary>
        readonly List<Outsider> _found = new List<Outsider>();
        /// <summary>The files that can be changed, with whether they are new to the vault.</summary>
        readonly Dictionary<string, bool> _editable = new Dictionary<string, bool>(StringComparer.OrdinalIgnoreCase);
        /// <summary>Why a file that uses something from outside can't be changed.</summary>
        readonly Dictionary<string, string> _stuck = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        string _root;

        internal Library(VaultActions actions, ISldWorks sw, Helper helper, IUser user, Func<string, IModelDoc2> open)
        {
            _actions = actions;
            _sw = sw;
            _helper = helper;
            _user = user;
            _open = open;
        }

        public Outsider Find(string path)
        {
            return _found.Find(outsider => Same(outsider.Path, path));
        }

        static bool Same(string a, string b) { return string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        IModelDoc2 Loaded(string path) { return _sw.GetOpenDocumentByName(path) as IModelDoc2; }

        // ---- What is outside, and what to do with it ----

        /// <summary>Looks at everything below the chosen files. Changes nothing, except that it may fetch the vault's copy of a part.</summary>
        internal void Plan(List<FileNode> trees, Dictionary<string, FileStatus> statuses)
        {
            _root = _helper.Run("settings").Text("folder").TrimEnd('\\');
            string root = Real(_root);
            FileNode all = new FileNode("");
            all.Children.AddRange(trees);
            List<FileNode> files = all.PartsFirst().Where(f => f.Path != "").ToList();
            Dictionary<string, List<string>> users = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
            foreach (FileNode file in files)
                foreach (FileNode used in file.Children)
                {
                    if (!users.ContainsKey(used.Path)) users[used.Path] = new List<string>();
                    users[used.Path].Add(file.Path);
                }

            // From the top down, so that what is to be done with a file is known before the files it uses.
            foreach (FileNode file in Enumerable.Reverse(files))
            {
                FileStatus status = statuses[file.Path];
                bool inside = Inside(root, file.Path) || status.InVault && status.Expected == "";
                if (inside || !users.ContainsKey(file.Path))
                {
                    if (!status.Missing && !inside && IsToolbox(file.Path))
                        throw new VaultException(file.Name + " is a Toolbox part, at " + file.Path + ", and the files of the Toolbox are never changed. " +
                            "Check in the assembly or drawing that uses it instead: a copy then goes into the vault with it. Nothing was changed.");
                    if (!status.Missing && status.Refusal("check-in") == null) _editable[file.Path] = !status.InVault;
                    continue;
                }
                // Nothing can be said about one that isn't there. Checking in what uses it is refused with its name.
                if (status.Missing) continue;
                Outsider outsider = new Outsider { Path = file.Path };
                _found.Add(outsider);
                foreach (string user in users[file.Path])
                {
                    Outsider above = Find(user);
                    if (above != null ? above.How == Taking.Copy || above.How == Taking.Use : _editable.ContainsKey(user)) outsider.Users.Add(user);
                    else if (above == null) outsider.Others.Add(user);
                }
                if (outsider.Users.Count == 0) continue;
                try { Decide(outsider, status, files, statuses); }
                catch (VaultException ex)
                {
                    if (ex.SignedOut) throw;
                    if (outsider.How == Taking.Leave) outsider.How = Taking.Copy;
                    outsider.Problem = ex.Message;
                }
                if (outsider.Problem != "") outsider.Note = outsider.Problem;
                // The vault's copy of an assembly has parts of its own already. These were only compared with them.
                else if (outsider.Users.All(user => Find(user) != null && Find(user).How == Taking.Use) && outsider.How != Taking.Use) outsider.How = Taking.Leave;
            }
            foreach (string user in _editable.Keys.Where(path => FileStatus.KindOf(path) == "assembly"))
            {
                if (!CadFile.HasVirtualAssembly(_sw, user)) continue;
                string used = InVirtual(user).Find(path => File.Exists(path) && !Inside(root, path));
                if (used != null)
                    _stuck[user] = Path.GetFileName(used) + " lies outside the vault folder and is used by a virtual component of " + Path.GetFileName(user) +
                        ". SOLIDWORKS can't make that use a copy in the vault. Save the virtual component as a file of its own first (right-click it in the tree).";
            }
        }

        List<string> InVirtual(string user)
        {
            if (Loaded(user) != null) return CadFile.InVirtual(_sw, user);
            return VaultActions.WithHidden(_sw, _open, user, delegate { return CadFile.InVirtual(_sw, user); });
        }

        void Decide(Outsider outsider, FileStatus status, List<FileNode> files, Dictionary<string, FileStatus> statuses)
        {
            string name = outsider.Name;
            IModelDoc2 doc = Loaded(outsider.Path);
            // SOLIDWORKS says this of a part it only rebuilt, too. There is no telling, so what it has goes into the copy.
            outsider.Unsaved = doc != null && doc.GetSaveFlag();
            Look about = LookAt(outsider.Path);
            outsider.Toolbox = IsToolbox(outsider.Path, about);
            outsider.Record = Checksum(outsider.Path) + "|" + about.Created;

            // Not counting the vault's own copy, which is what will be used.
            FileNode twin = files.Find(f => !Same(f.Path, outsider.Path) && Same(f.Name, name) && !(statuses[f.Path].InVault && statuses[f.Path].Expected == ""));
            if (twin != null)
                throw new VaultException("Two files called " + name + " are used here: " + outsider.Path + " and " + twin.Path +
                    ". The vault can only have one of that name, so use one of them everywhere, or give one another name. Nothing was changed.");

            if (!status.InVault)
            {
                outsider.How = Taking.Copy;
                string folder = outsider.Toolbox ? Path.Combine(_root, Hardware, Category(outsider.Path)) : BesideItsUser(outsider);
                outsider.Target = Path.Combine(folder, name);
                if (File.Exists(outsider.Target) && Checksum(outsider.Target) != Checksum(outsider.Path))
                    throw new VaultException("There is already another file at " + outsider.Target + ", which isn't in the vault, so " + outsider.Path +
                        " can't be copied there. Rename one of them, or delete that one if it isn't needed.");
                string place = Shown(folder);
                outsider.Note = "Will be copied to " + place + " and added to the vault" +
                    (outsider.Unsaved ? ". Changes that SOLIDWORKS hasn't saved go into the copy only" : "");
                return;
            }

            outsider.How = Taking.Use;
            // Empty for a file that was deleted from the vault, which keeps its name.
            if (status.Expected == "")
                throw new VaultException("The vault has a deleted file called " + name + ". Recover that one, or give " + outsider.Path + " another name.");
            outsider.Target = status.Expected;
            FileStatus vault = _helper.Overview(new[] { outsider.Target })[0];
            if (vault.Changed)
                throw new VaultException(outsider.Target + (vault.HeldHere ? " has changes that aren't in the vault. Check it in first." :
                    " was changed without being checked out, so it is not known to be " + name + ". Get the latest version of it first."));
            if ((vault.Missing || vault.Old) && Loaded(outsider.Target) == null) _helper.Run("open", Path.GetFileName(outsider.Target));

            string where = Shown(Path.GetDirectoryName(outsider.Target));
            outsider.Note = "The vault has it in " + where + ", and that one will be used" +
                (outsider.Unsaved ? ". If you changed the one outside without saving it, save it first" : "");
            Look own = LookAt(outsider.Target);
            string[] origin = own.Record.Split('|');
            // The very same file, or the one that the vault's was copied from. What was added in SOLIDWORKS is only seen in the sizes.
            bool identical = status.HasLocalVersion || origin[0] == Checksum(outsider.Path);
            // Toolbox adds sizes to its own file. That is still the same part.
            bool grown = outsider.Toolbox && origin.Length >= 2 && about.Created != "" && origin[1] == about.Created;
            if (!identical && !grown)
                throw new VaultException("The vault already has another part called " + name + ", at " + outsider.Target + ". It is not the one at " +
                    outsider.Path + ", or that one was changed since it was copied. Use the vault's one, or save the other one under another name. Nothing was changed.");

            List<string> lacking = about.Sizes.Except(own.Sizes).ToList();
            if (lacking.Count == 0) return;
            List<string> wanted = lacking;
            foreach (string user in outsider.Users)
            {
                HashSet<string> used = SizesUsed(user, outsider.Path);
                if (used == null) { wanted = lacking; break; }
                if (ReferenceEquals(wanted, lacking)) wanted = new List<string>();
                wanted.AddRange(lacking.Where(used.Contains).Except(wanted));
            }
            if (wanted.Count == 0) return;
            string sizes = Listed(wanted);
            string lacks = "The vault's " + Path.GetFileName(outsider.Target) + " doesn't have " + sizes + ", which is used here";
            if (!outsider.Toolbox) throw new VaultException(lacks + ". Check it out and add that configuration, or save the other file under another name.");
            List<string> gone = own.Sizes.Except(about.Sizes).ToList();
            if (gone.Count > 0)
                throw new VaultException(lacks + ", and the library's file doesn't have " + Listed(gone) + ", which the vault's has. Add " + sizes +
                    " to the vault's file, or save the library's under another name.");
            // The library's file would take the place of what was changed since.
            if (origin.Length < 3 || origin[2] != Names.Untouched)
                throw new VaultException(lacks + ". It isn't taken from the library, because the vault's one was changed since it was copied, or that isn't known, and those " +
                    "changes would be lost. Check out " + outsider.Target + ", add " + sizes + " to it in SOLIDWORKS, and check it in. Nothing was changed.");
            string refusal = vault.Refusal("check-out");
            if (refusal != null) throw new VaultException(lacks + ". It can't be added now: " + refusal);
            outsider.How = Taking.Update;
            outsider.Note = "The vault's copy in " + where + " gets " + sizes + " from the library, as a new version";
        }

        static string Listed(List<string> names)
        {
            return string.Join(", ", names.Take(3)) + (names.Count > 3 ? " and " + (names.Count - 3) + " more" : "");
        }

        /// <summary>A folder as the vault shows it, without the way to the vault folder.</summary>
        string Shown(string folder)
        {
            return folder.Length <= _root.Length ? "the top of the vault folder" : folder.Substring(_root.Length).TrimStart('\\');
        }

        /// <summary>Next to the first file in the vault folder that uses it, or that uses what uses it.</summary>
        string BesideItsUser(Outsider outsider)
        {
            string user = outsider.Users[0];
            string place = Path.GetDirectoryName(Find(user) == null ? user : Find(user).Target);
            return Inside(Real(_root), Path.Combine(place, "x")) ? place : _root;
        }

        /// <summary>The way to a file in the Toolbox folder that SOLIDWORKS is set to, or null.</summary>
        string InToolbox(string path)
        {
            string folder = _sw.GetUserPreferenceStringValue((int)swUserPreferenceStringValue_e.swHoleWizardToolBoxFolder) ?? "";
            // SOLIDWORKS answers with the folder of its language, which lies in it.
            int language = folder.IndexOf("\\lang\\", StringComparison.OrdinalIgnoreCase);
            folder = (language < 0 ? folder : folder.Substring(0, language)).TrimEnd('\\') + "\\browser\\";
            return folder.Length > 10 && path.StartsWith(folder, StringComparison.OrdinalIgnoreCase) ? path.Substring(folder.Length) : null;
        }

        bool IsToolbox(string path) { return FileStatus.KindOf(path) == "part" && IsToolbox(path, LookAt(path)); }

        bool IsToolbox(string path, Look about) { return about.Toolbox || InToolbox(path) != null; }

        string Category(string path)
        {
            foreach (string folder in Path.GetDirectoryName(InToolbox(path) ?? path).Split('\\').Reverse())
            {
                string[] category = Array.Find(Categories, c => c.Skip(1).Contains(folder, StringComparer.OrdinalIgnoreCase));
                if (category != null) return category[0];
            }
            return Misc;
        }

        class Look
        {
            public bool Toolbox;
            public string Created = "", Record = "";
            public List<string> Sizes = new List<string>();
        }

        /// <summary>
        /// Reads a file without opening it itself, because SOLIDWORKS can't have two files of one name open: as it is open, or
        /// from a copy with a name of its own.
        /// </summary>
        Look LookAt(string path)
        {
            IModelDoc2 doc = Loaded(path);
            if (doc != null) return LookAt(doc);
            // SOLIDWORKS holds on to a folder that it opened something from until it ends, so one is used for every look.
            if (_looks == null || !Directory.Exists(_looks))
            {
                Sweep(Path.GetTempPath());
                _looks = NewFolder("look");
            }
            string folder = Directory.CreateDirectory(_looks).FullName;
            try
            {
                string copy = Path.Combine(folder, "PDMLite look-" + Guid.NewGuid().ToString("N").Substring(0, 8) + Path.GetExtension(path));
                CopyTo(path, copy);
                return VaultActions.WithHidden(_sw, _open, copy, delegate(IModelDoc2 opened) { return LookAt(opened); });
            }
            finally { Remove(folder); }
        }

        Look LookAt(IModelDoc2 doc)
        {
            CadFile file = new CadFile(_sw, doc);
            string record;
            return new Look
            {
                Toolbox = doc is IPartDoc && doc.Extension.ToolboxPartType != (int)swToolBoxPartType_e.swNotAToolboxPart,
                Created = doc.get_SummaryInfo((int)swSummInfoField_e.swSumInfoCreateDate2) ?? "",
                Record = file.Effective().TryGetValue(Names.Library, out record) ? record : "",
                Sizes = file.Configurations,
            };
        }

        /// <summary>The configurations of a part that a file uses, in any of its own. Null if that can't be told.</summary>
        HashSet<string> SizesUsed(string user, string part)
        {
            IModelDoc2 doc = Loaded(user);
            if (doc != null) return CadFile.ConfigurationsUsed(doc, part);
            // Another file of that name may be open if it lies outside too.
            if (Find(user) != null) return null;
            return VaultActions.WithHidden(_sw, _open, user, delegate(IModelDoc2 opened) { return CadFile.ConfigurationsUsed(opened, part); });
        }

        // ---- What goes with the answers ----

        /// <summary>
        /// What has to be taken in to check these files in, each after what it uses itself. Refused with the reason if it can't
        /// be, which is before anything has changed.
        /// </summary>
        public List<Outsider> Needed(ICollection<string> files) { return Needed(files, true); }

        List<Outsider> Needed(ICollection<string> files, bool all)
        {
            HashSet<string> going = new HashSet<string>(files.Where(f => Find(f) == null), StringComparer.OrdinalIgnoreCase);
            foreach (string file in going) if (_stuck.ContainsKey(file)) throw new VaultException(_stuck[file]);
            List<Outsider> needed = new List<Outsider>();
            foreach (Outsider outsider in _found)
            {
                if (outsider.How == Taking.Leave || !outsider.Users.Any(user => going.Contains(user) || needed.Contains(Find(user)))) continue;
                if (outsider.Problem != "") throw new VaultException(outsider.Problem);
                needed.Insert(0, outsider);
            }
            foreach (Outsider outsider in all ? needed : new List<Outsider>())
            {
                List<string> others = outsider.Others.Concat(outsider.Users.Where(user => Find(user) == null && !going.Contains(user))).Select(f => Path.GetFileName(f)).ToList();
                // SOLIDWORKS can't have both open, so one of the two would end up with the other's.
                if (others.Count > 0)
                    throw new VaultException(outsider.Name + " lies outside the vault folder, at " + outsider.Path + ". It has to be replaced by the vault's copy in all " +
                        "files that use it, also in " + string.Join(", ", others) + ". Check out what isn't, and check them in together. Nothing was changed.");
            }
            return needed;
        }

        /// <summary>Refuses what can't be done whatever else is ticked.</summary>
        internal void Problems(ICollection<string> chosen) { Needed(chosen, false); }

        /// <summary>The files that use something from outside and stay as they are, for the check-in window.</summary>
        public string Left()
        {
            List<string> left = _found.Where(o => o.How == Taking.Leave && o.Others.Count > 0).Select(o => o.Name + " (used by " + Path.GetFileName(o.Others[0]) + ")").ToList();
            return left.Count == 0 ? "" : "These stay outside the vault folder, because what uses them isn't checked out: " + Listed(left) + ".";
        }

        // ---- Doing it ----

        /// <summary>
        /// Takes the files in, and has <paramref name="work"/> check in what uses them. That calls what it is given before each file,
        /// which points the file at the vault's copies. Until the first of those is stored, a failure puts all of them back.
        /// </summary>
        internal void Run(List<Outsider> needed, List<string> files, string comment, Action<Action<string>> work, List<string> notes)
        {
            List<string> users = files.Where(f => needed.Exists(o => o.Users.Contains(f, StringComparer.OrdinalIgnoreCase))).ToList();
            string staging = NewFolder("library");
            Relocator windows = new Relocator(_sw, _helper, _user, _open) { Nothing = "Nothing was checked in." };
            List<Relocator.Window> closed = new List<Relocator.Window>();
            Dictionary<string, FileStream> kept = new Dictionary<string, FileStream>(StringComparer.OrdinalIgnoreCase);
            List<Relocator.Step> steps = new List<Relocator.Step>();
            bool keepStaging = false, stored = false;
            List<string> stayed = new List<string>();
            try
            {
                // Checking them in saves them anyway, and they may have to be closed first.
                foreach (string file in files)
                {
                    IModelDoc2 doc = Loaded(file);
                    if (doc != null && doc.GetSaveFlag() && !doc.IsOpenedReadOnly()) new CadFile(_sw, doc).Save();
                }
                // While they are open, because a size can be there and not on the disk.
                foreach (Outsider outsider in needed) if (outsider.How != Taking.Use) Stage(outsider, Staged(staging, needed, outsider));
                HashSet<string> affected = new HashSet<string>(needed.Select(o => o.Path).Concat(needed.Select(o => o.Target)).Concat(users), StringComparer.OrdinalIgnoreCase);
                windows.Close(affected, closed, needed.Select(o => o.Path).ToList());
                // pdm-explorer adds new files that nothing has open by itself. Their turn comes later.
                foreach (string file in files.Where(f => closed.Exists(w => Same(w.Path, f)) || users.Contains(f)))
                    if (_editable.ContainsKey(file) && _editable[file]) kept[file] = new FileStream(file, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite);

                steps = needed.ConvertAll(o => new Relocator.Step { From = o.Path, To = o.Target });
                List<string> added = new List<string>();
                Dictionary<string, string> changed = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase),
                    before = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                try
                {
                    // Prepared in copies first, so that what SOLIDWORKS can't do is found out before anything has changed.
                    foreach (string user in users)
                    {
                        string copy = changed[user] = Path.Combine(Directory.CreateDirectory(Path.Combine(staging, "u" + changed.Count)).FullName, Path.GetFileName(user));
                        CopyTo(user, copy);
                        windows.Repoint(copy, steps);
                    }
                    foreach (Outsider outsider in needed.Where(o => o.How != Taking.Use))
                    {
                        string copy = Staged(staging, needed, outsider);
                        if (needed.Exists(o => o.Users.Contains(outsider.Path, StringComparer.OrdinalIgnoreCase))) windows.Repoint(copy, steps);
                        string note = outsider.How == Taking.Copy ? Add(outsider, copy, comment) : Renew(outsider, copy, comment, staging);
                        if (note != null) notes.Add(note);
                        added.Add(outsider.Name);
                    }
                    Action<string> swap = delegate(string user)
                    {
                        if (kept.ContainsKey(user)) { kept[user].Dispose(); kept.Remove(user); }
                        if (!changed.ContainsKey(user) || before.ContainsKey(user)) return;
                        string saved = Path.Combine(Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(changed[user]), "before")).FullName, Path.GetFileName(user));
                        CopyTo(user, saved);
                        before[user] = saved;
                        CopyTo(changed[user], user);
                    };
                    try { work(swap); }
                    catch (Exception)
                    {
                        // One that is stored uses the vault's copy, so then the others have to as well.
                        stored = users.Any(user => before.ContainsKey(user) && _actions.MayBeStored(user, _editable[user]));
                        if (!stored) foreach (KeyValuePair<string, string> file in before) PutBack(file.Value, file.Key);
                        else
                            foreach (string user in users)
                            {
                                try { swap(user); }
                                catch (IOException) { stayed.Add(user); }
                                catch (UnauthorizedAccessException) { stayed.Add(user); }
                            }
                        throw;
                    }
                }
                catch (Exception ex)
                {
                    if (!(ex is VaultException)) Ui.Log(ex.ToString());
                    if (!stored) steps = new List<Relocator.Step>();
                    List<string> good = users.Where(user => !_notBack.ContainsKey(user) && !stayed.Contains(user)).Select(u => Path.GetFileName(u)).ToList();
                    string about = stored ? "These use the vault's copies now: " + string.Join(", ", good) + "." : good.Count == 0 ? "The files outside the vault folder are as before."
                        : string.Join(", ", good) + (good.Count == 1 ? " is" : " are") + " as before, and so are the files outside the vault folder.";
                    if (stayed.Count > 0)
                        about += " These could not be changed, and may be damaged: " + string.Join(", ", stayed.Select(u => Path.GetFileName(u))) + ". Copies of them are in " + staging + ".";
                    if (_notBack.Count > 0)
                    {
                        about += " These could not be put back as they were: " + string.Join(", ", _notBack.Keys) + ". Close what uses them, and copy them from here: " +
                            string.Join(", ", _notBack.Values) + ".";
                    }
                    if (_left.Count > 0) about += " These copies could not be removed, and are not in the vault: " + string.Join(", ", _left) + ". Delete them.";
                    keepStaging = stayed.Count > 0 || _notBack.Count > 0;
                    if (added.Count > 0) about += " In the vault by now: " + string.Join(", ", added) + ".";
                    List<Outsider> lost = !stored ? needed.Where(o => o.Unsaved && File.Exists(Staged(staging, needed, o))).ToList() : new List<Outsider>();
                    if (lost.Count > 0)
                    {
                        keepStaging = true;
                        about += " SOLIDWORKS had changes that weren't saved in " + string.Join(", ", lost.Select(o => o.Name)) + ". A copy with them is in " + staging + ".";
                    }
                    VaultException known = ex as VaultException;
                    throw new VaultException(ex.Message + "\n\n" + about) { SignedOut = known != null && known.SignedOut };
                }
            }
            finally
            {
                foreach (FileStream file in kept.Values) file.Dispose();
                // The vault's copy takes the place of a library part that had a window of its own.
                windows.Reopen(closed, steps, notes);
                if (!keepStaging) Remove(staging);
            }
        }

        /// <summary>What could not be put back, with where the copy from before is.</summary>
        readonly Dictionary<string, string> _notBack = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        /// <summary>New copies that could not be removed again.</summary>
        readonly List<string> _left = new List<string>();

        /// <summary>Puts back what was in a file. Never fails, because the others have to be put back too.</summary>
        bool PutBack(string saved, string file)
        {
            try { CopyTo(saved, file); return true; }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            // It may not have been changed yet, when what kept it from being changed keeps it from being put back.
            try { if (Checksum(saved) == Checksum(file)) return true; }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            _notBack[file] = saved;
            return false;
        }

        static string Staged(string staging, List<Outsider> needed, Outsider outsider)
        {
            return Path.Combine(staging, "p" + needed.IndexOf(outsider), Path.GetFileName(outsider.Target));
        }

        /// <summary>A copy of the file as SOLIDWORKS has it, which leaves the file itself alone.</summary>
        void Stage(Outsider outsider, string copy)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(copy));
            IModelDoc2 doc = Loaded(outsider.Path);
            if (doc == null || !doc.GetSaveFlag()) { CopyTo(outsider.Path, copy); return; }
            int errors = 0, warnings = 0;
            if (!doc.Extension.SaveAs(copy, (int)swSaveAsVersion_e.swSaveAsCurrentVersion,
                (int)(swSaveAsOptions_e.swSaveAsOptions_Silent | swSaveAsOptions_e.swSaveAsOptions_Copy), null, ref errors, ref warnings))
                throw new VaultException("SOLIDWORKS could not copy " + outsider.Path + ", error " + errors + ". Nothing was checked in.");
        }

        string Add(Outsider outsider, string copy, string comment)
        {
            string folder = Path.GetDirectoryName(outsider.Target);
            bool made = !Directory.Exists(folder);
            Directory.CreateDirectory(folder);
            // The very same file can lie there already.
            string before = File.Exists(outsider.Target) ? Path.Combine(Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(copy), "before")).FullName, outsider.Name) : null;
            if (before != null) CopyTo(outsider.Target, before);
            CopyTo(copy, outsider.Target);
            try { return _actions.CheckInCopy(outsider.Target, outsider.Record, comment); }
            catch (Exception)
            {
                if (_actions.MayBeStored(outsider.Target, true)) throw;
                if (before != null) PutBack(before, outsider.Target);
                else
                {
                    try
                    {
                        File.Delete(outsider.Target);
                        if (made && !Directory.EnumerateFileSystemEntries(folder).Any()) Directory.Delete(folder);
                    }
                    // What failed first is what has to be said.
                    catch (IOException) { _left.Add(outsider.Target); }
                    catch (UnauthorizedAccessException) { _left.Add(outsider.Target); }
                }
                throw;
            }
        }

        /// <summary>Stores the library's file, which has all sizes of the vault's one and more, as its next version.</summary>
        string Renew(Outsider outsider, string copy, string comment, string staging)
        {
            _helper.Run("check-out", outsider.Target);
            string before = Path.Combine(Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(copy), "before")).FullName, Path.GetFileName(outsider.Target));
            CopyTo(outsider.Target, before);
            try
            {
                CopyTo(copy, outsider.Target);
                return _actions.CheckInCopy(outsider.Target, outsider.Record, comment);
            }
            catch (Exception)
            {
                // One that could not be put back stays checked out, because it isn't what the vault has.
                if (!_actions.MayBeStored(outsider.Target, false) && PutBack(before, outsider.Target))
                {
                    try { _helper.Run("undo-check-out", outsider.Target); }
                    // It is as it was, and says itself that it is still checked out.
                    catch (VaultException) { }
                }
                throw;
            }
        }

        // ---- Files ----

        /// <summary>Copies a file, also one that is read-only or open in SOLIDWORKS. The copy can be written to.</summary>
        static void CopyTo(string from, string to)
        {
            using (FileStream source = new FileStream(from, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            using (FileStream target = new FileStream(to, FileMode.Create, FileAccess.Write, FileShare.Read)) source.CopyTo(target);
        }

        static string Checksum(string path)
        {
            using (SHA256 sum = SHA256.Create())
            using (FileStream file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                return BitConverter.ToString(sum.ComputeHash(file)).Replace("-", "").ToLowerInvariant();
        }

        /// <summary>The folder for looks, which only holds a copy while it is looked at.</summary>
        static string _looks;

        /// <summary>
        /// Removes what could not be removed at the time, after a week: folders for looks, and empty ones from a release or a
        /// rename. Never those called library, because the only copy of somebody's work can be in one.
        /// </summary>
        internal static void Sweep(string place)
        {
            foreach (string folder in Directory.GetDirectories(place, "pdmlite-*"))
            {
                string name = Path.GetFileName(folder);
                try
                {
                    if (Directory.GetLastWriteTimeUtc(folder) < DateTime.UtcNow.AddDays(-7) && (Regex.IsMatch(name, "^pdmlite-look-[0-9a-f]{8}$") ||
                        Regex.IsMatch(name, "^pdmlite-(release|rename)-[0-9A-Za-z]{6}$") && !Directory.EnumerateFiles(folder, "*", SearchOption.AllDirectories).Any())) Remove(folder);
                }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
        }

        static string NewFolder(string what)
        {
            return Directory.CreateDirectory(Path.Combine(Path.GetTempPath(), "pdmlite-" + what + "-" + Guid.NewGuid().ToString("N").Substring(0, 8))).FullName;
        }

        static void Remove(string folder)
        {
            // Only holds copies.
            try { Directory.Delete(folder, true); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }

        static bool Inside(string root, string path)
        {
            return (Real(Path.GetDirectoryName(path)) + "\\").StartsWith(root + "\\", StringComparison.OrdinalIgnoreCase);
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint how, uint flags, IntPtr template);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern uint GetFinalPathNameByHandle(Microsoft.Win32.SafeHandles.SafeFileHandle file, StringBuilder path, uint length, uint flags);

        /// <summary>
        /// A folder as Windows knows it, because a link, a drive letter for it or a short name would make a file in the vault folder
        /// look like one outside. What doesn't exist is taken as written.
        /// </summary>
        static string Real(string folder)
        {
            const uint ShareAll = 7, OpenExisting = 3, FolderToo = 0x02000000;
            using (Microsoft.Win32.SafeHandles.SafeFileHandle handle = CreateFile(folder, 0, ShareAll, IntPtr.Zero, OpenExisting, FolderToo, IntPtr.Zero))
            {
                StringBuilder path = new StringBuilder(2000);
                if (handle.IsInvalid) return folder.TrimEnd('\\');
                uint length = GetFinalPathNameByHandle(handle, path, (uint)path.Capacity, 0);
                if (length == 0 || length >= path.Capacity) return folder.TrimEnd('\\');
                string real = path.ToString().TrimEnd('\\');
                return real.StartsWith(@"\\?\UNC\") ? @"\\" + real.Substring(8) : real.StartsWith(@"\\?\") ? real.Substring(4) : real;
            }
        }
    }
}
