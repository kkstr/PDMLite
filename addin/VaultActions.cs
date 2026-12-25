using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>One line in a dialog that asks which files to include.</summary>
    public class FileChoice
    {
        public FileStatus Status;
        public int Depth;
        public bool Ticked;
        /// <summary>The version that checking in may replace, or 0 if it can't. The reason is then in Bound.</summary>
        public int Replaces;
        public string Bound = "";
        /// <summary>Set for a file outside the vault folder that a listed file uses. The vault's copy is used from then on.</summary>
        public Outsider Outside;
        public string Path { get { return Status.Path; } }
    }

    /// <summary>A value that a change of state asks for.</summary>
    public class AskField
    {
        public string Variable, Label;
        /// <summary>A date is kept as YYYY-MM-DD, and shown in the user's own format.</summary>
        public string Value = "";
        public bool Required, IsDate;
    }

    /// <summary>What the user is asked before something happens, and the answers.</summary>
    public class FileQuestion
    {
        public string Title, Button, Hint;
        /// <summary>At check-in, what is to be taken into the vault folder.</summary>
        public Library Library;
        /// <summary>In the order of the assembly's tree.</summary>
        public List<FileChoice> Files;
        public bool AsksComment, AsksKeep, CommentRequired;
        public List<AskField> Fields = new List<AskField>();
        public string Comment = "";
        public bool KeepCheckedOut;
        /// <summary>Whether to offer replacing the latest version, whether any of the files allows it, and the answer.</summary>
        public bool AsksReplace, CanReplace, Replace;
    }

    /// <summary>What the actions need to ask or tell the user. The test answers in the user's place.</summary>
    public interface IUser
    {
        void Tell(string message);
        bool Confirm(string question);
        /// <summary>Like Confirm, but going on throws work away: the button says so, and Enter cancels.</summary>
        bool Discard(string question, string action);
        /// <summary>Lets the user tick files. Returns false if the user cancels.</summary>
        bool Ask(FileQuestion question);
        /// <summary>Asks for a new name and folder. Returns false if the user cancels.</summary>
        bool AskName(RelocationQuestion question);
        /// <summary>Which of these changes of state is meant, or null if the user cancels.</summary>
        string PickStep(string about, IList<string> names);
        /// <summary>Returns the name of a file in the vault, or null if the user cancels.</summary>
        string PickFile(Helper helper);
    }

    /// <summary>A SOLIDWORKS for the Explorer menu.</summary>
    public class BegunSolidWorks
    {
        public ISldWorks App;
        /// <summary>It was started for this, so it is closed afterwards. The user's own never is.</summary>
        public bool Ours;
    }

    /// <summary>Everything the add-in and the Explorer menu can do. Failures are thrown as VaultException.</summary>
    public class VaultActions : IDisposable
    {
        ISldWorks _sw;
        readonly Helper _helper;
        readonly IUser _user;
        readonly Func<BegunSolidWorks> _start;
        FileTree _tree;
        bool _started;

        /// <summary>A new file made by a program, so nobody drew it: DrawnBy isn't filled in.</summary>
        public bool NoAuthor;

        public VaultActions(ISldWorks sw, Helper helper, IUser user) : this(sw, helper, user, null) { }

        /// <param name="sw">SOLIDWORKS, or null if it isn't running.</param>
        /// <param name="start">Starts a hidden SOLIDWORKS, which is closed again afterwards.</param>
        public VaultActions(ISldWorks sw, Helper helper, IUser user, Func<BegunSolidWorks> start)
        {
            _sw = sw;
            _helper = helper;
            _user = user;
            _start = start;
            _tree = new FileTree(sw);
        }

        public void Dispose()
        {
            if (!_started) return;
            _started = false;
            Array docs = _sw.GetDocuments() as Array;
            // The user can have come to it meanwhile, such as by opening a file from Explorer.
            if (_sw.Visible || docs != null && docs.Cast<IModelDoc2>().Any(doc => doc.GetSaveFlag()))
            {
                _sw.Visible = true;
                _sw.UserControl = true;
                return;
            }
            _sw.CloseAllDocuments(true);
            _sw.ExitApp();
        }

        public static bool IsCadFile(string path) { return FileStatus.KindOf(path) != "other"; }

        /// <summary>"new-revision" becomes "New revision".</summary>
        public static string Sentence(string action) { return char.ToUpper(action[0]) + action.Substring(1).Replace('-', ' '); }

        /// <summary>The open file's path, or null. Quick, and must run on the SOLIDWORKS thread.</summary>
        public string ActivePath()
        {
            IModelDoc2 doc = _sw.ActiveDoc as IModelDoc2;
            string path = doc == null ? null : doc.GetPathName();
            return string.IsNullOrEmpty(path) ? null : path;
        }

        /// <summary>The open file and all it uses, or null. Must run on the SOLIDWORKS thread.</summary>
        public FileNode ActiveTree()
        {
            string path = ActivePath();
            return path == null ? null : _tree.Read(path);
        }

        /// <summary>Files that SOLIDWORKS has changes for that aren't saved.</summary>
        public HashSet<string> Unsaved(IEnumerable<string> paths)
        {
            return new HashSet<string>(paths.Where(delegate(string path)
            {
                IModelDoc2 doc = Loaded(path);
                // Files that are only looked at get this mark too, for example after a rebuild.
                return doc != null && doc.GetSaveFlag() && !doc.IsOpenedReadOnly();
            }), StringComparer.OrdinalIgnoreCase);
        }

        string ActiveOrThrow()
        {
            if (_sw.ActiveDoc == null) throw new VaultException("Open a part, assembly or drawing first.");
            string path = ActivePath();
            if (path == null) throw new VaultException("Save the file under its final name first.");
            return path;
        }

        IModelDoc2 Loaded(string path) { return _sw == null ? null : _sw.GetOpenDocumentByName(path) as IModelDoc2; }

        /// <summary>
        /// Does one action on the chosen files, or on the active file if none are given. The files they use are offered
        /// too where that makes sense, so an assembly can be checked in or released with its parts.
        /// </summary>
        public void Do(string action, IList<string> chosen)
        {
            if (chosen == null || chosen.Count == 0) chosen = new[] { ActiveOrThrow() };
            // Asked before anything slow happens.
            List<FileStatus> asked = Statuses(chosen);
            foreach (FileStatus status in asked)
                if (status.Refusal(action) != null) throw new VaultException(status.Refusal(action));
            if (action == "change-state")
            {
                List<Step> ways = asked[0].Steps.Where(way => asked.All(s => s.Step(way.Action) != null)).ToList();
                if (ways.Count == 0) throw new VaultException("No change of state is possible for all of these files.");
                string about = asked.Count == 1 ? asked[0].Name + " is " + asked[0].State : asked.Count + " files";
                string name = _user.PickStep(about, ways.Select(w => w.Name).ToList());
                if (name == null) return;
                action = ways.First(w => w.Name == name).Action;
            }
            Step step = asked[0].Step(action);
            if (step != null && step.Id != 0) { ChangeState(step, chosen); return; }
            if (action == "get-latest") { GetLatest(chosen); return; }
            if (action == "rename") { Rename(chosen); return; }
            // Only SOLIDWORKS can read the properties and the list of parts.
            if (action == "check-in" && _sw == null && chosen.Any(IsCadFile) && !StartSolidWorks("read the properties of " + Path.GetFileName(chosen[0]))) return;

            FileQuestion question = Question(action, chosen);
            // Checking out a single file loses nothing, so it needs no question.
            if ((action != "check-out" || question.Files.Count > 1) && !_user.Ask(question)) return;
            List<string> ticked = question.Files.Where(f => f.Ticked).Select(f => f.Path).ToList();
            if (ticked.Count == 0) return;
            List<Outsider> outside = new List<Outsider>();
            if (question.Library != null)
            {
                ticked = question.Files.Where(f => f.Ticked && f.Outside == null).Select(f => f.Path).ToList();
                outside = question.Library.Needed(ticked);
                Outsider left = outside.Find(o => question.Files.Exists(f => f.Outside == o && !f.Ticked));
                if (left != null)
                    throw new VaultException(left.Name + " is not in the vault folder, and " + Path.GetFileName(left.Users[0]) + " uses it. Tick it too, so that " +
                        "the vault's copy is used. Nothing was changed.");
                if (ticked.Count == 0) throw new VaultException("Parts from outside the vault folder are only taken in with a file that uses them. Tick that one too.");
            }
            // Asked before the first check-out, so that "no" leaves everything as it was.
            if (action == "check-out" && !MayReload(ticked.Where(path => Loaded(path) != null &&
                _helper.Overview(new[] { path })[0].Old).ToList())) return;
            HashSet<string> wanted = new HashSet<string>(ticked, StringComparer.OrdinalIgnoreCase);
            List<string> ordered = PartsFirst(chosen).Where(wanted.Contains).ToList();

            Action goBack = Front();
            List<string> done = new List<string>(), notes = new List<string>();
            Action<Action<string>> work = delegate(Action<string> before)
            {
                foreach (string path in ordered)
                {
                    if (before != null) before(path);
                    string note = One(action, path, question);
                    if (note != null) notes.Add(note);
                    done.Add(Path.GetFileName(path));
                }
            };
            try
            {
                if (outside.Count == 0) work(null);
                else question.Library.Run(outside, ordered, question.Comment, work, notes);
            }
            catch (VaultException ex)
            {
                if (done.Count == 0) throw;
                // What there was to say about the files done before must not get lost.
                notes.Insert(0, ex.Message + "\n\nThese were done before that: " + string.Join(", ", done) + ".");
                throw new VaultException(string.Join("\n\n", notes));
            }
            finally { goBack(); }
            if (notes.Count > 0) _user.Tell(string.Join("\n\n", notes));
        }

        /// <summary>Moves files along the workflow, all of them in one step or none, with what the step asks.</summary>
        void ChangeState(Step step, IList<string> chosen)
        {
            FileQuestion question = Question(step.Action, chosen);
            question.Title = question.Button = step.Name;
            question.AsksComment = true;
            question.CommentRequired = step.CommentRequired;
            if (step.Approves && question.Files.Count > 1) question.Hint = "The files that these use are ticked too, because they go together.";
            string initials = step.Asks.Any(a => a.Text("prefill") == "initials") ? _helper.Run("session").Text("initials") : "";
            foreach (Answer ask in step.Asks)
                question.Fields.Add(new AskField
                {
                    Variable = ask.Text("variable"), Label = ask.Text("label"), Required = ask.Is("required"),
                    IsDate = ask.Text("prefill") == "today" || ask.Text("variable").EndsWith("Date", StringComparison.Ordinal),
                    Value = ask.Text("prefill") == "initials" ? initials : ask.Text("prefill") == "today" ? DateTime.Today.ToString("yyyy-MM-dd") : "",
                });
            if (!_user.Ask(question)) return;
            HashSet<string> wanted = new HashSet<string>(question.Files.Where(f => f.Ticked).Select(f => f.Path), StringComparer.OrdinalIgnoreCase);
            if (wanted.Count == 0) return;
            List<string> ordered = PartsFirst(chosen).Where(wanted.Contains).ToList();
            Dictionary<string, object> values = new Dictionary<string, object>();
            foreach (AskField field in question.Fields)
                if (field.Value != "") values[field.Variable] = field.Value;
            bool releases = step.Effect == "release" || step.Effect == "keep_revision";
            if (releases && ordered.Any(IsCadFile) && ReleaseWritten(step, ordered, values, question.Comment)) return;
            _helper.Send(new { transition = step.Id, files = ordered, values = values, comment = question.Comment, latest = step.Approves }, "transition");
        }

        /// <summary>
        /// Releases with the approval written into the SOLIDWORKS files, so that their title blocks show it. It is written into
        /// fresh copies, and the vault takes those and the release in one step, so a failure leaves everything as it was.
        /// False if the user would rather release without.
        /// </summary>
        bool ReleaseWritten(Step step, List<string> files, Dictionary<string, object> values, string comment)
        {
            List<string> notes = new List<string>();
            List<Relocator.Window> closed = new List<Relocator.Window>();
            Relocator windows = null;
            string staging = null;
            try
            {
                List<object> updates = new List<object>();
                try
                {
                    if (_sw == null && !StartSolidWorks("write the approval into the files"))
                        throw new VaultException("SOLIDWORKS was not started.");
                    List<Answer> variables = _helper.ServerList("/variables") ?? new List<Answer>();
                    Answer prepared = _helper.Send(new { files = files }, "prepare-release");
                    staging = prepared.Text("staging");
                    List<Answer> copies = prepared.List("files").Where(f => IsCadFile(f.Text("name"))).ToList();
                    windows = new Relocator(_sw, _helper, _user, OpenDocument) { Nothing = "Nothing was released." };
                    windows.Close(new HashSet<string>(copies.Select(f => f.Text("path")), StringComparer.OrdinalIgnoreCase), closed);
                    foreach (Answer file in copies) updates.Add(WriteApproval(step, file, values, variables));
                }
                catch (Exception ex)
                {
                    if (!_user.Discard("The approval could not be written into the files, so their title blocks would not show it.\n\n" +
                        ex.Message + "\n\nRelease them without it?", "Release without"))
                        throw new VaultException("Nothing was released.");
                    return false;
                }
                Answer done = _helper.Send(new { transition = step.Id, files = files, values = values, comment = comment, updates = updates },
                    "release-with-content");
                notes.AddRange(done.Texts("problems"));
                List<string> others = files.Where(f => !IsCadFile(f)).Select(f => Path.GetFileName(f)).ToList();
                if (others.Count > 0)
                    notes.Add("Released without anything written into them, because they aren't SOLIDWORKS files: " + string.Join(", ", others) + ".");
            }
            finally
            {
                if (windows != null) windows.Reopen(closed, notes);
                // Only holds copies of what is in the vault.
                try { if (staging != null) Directory.Delete(staging, true); }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
            if (notes.Count > 0) _user.Tell(string.Join("\n", notes));
            return true;
        }

        /// <summary>Writes the approval into one fresh copy, and returns what to tell the vault about it.</summary>
        object WriteApproval(Step step, Answer file, Dictionary<string, object> values, List<Answer> variables)
        {
            string name = file.Text("name"), copy = file.Text("copy"), kind = FileStatus.KindOf(name);
            RequireHere(name, CadFile.StoredPaths(_sw, copy));

            Dictionary<string, string> written = new Dictionary<string, string>(), properties = new Dictionary<string, string>();
            foreach (string property in Names.Approval)
            {
                // By the property, because the variable may have been renamed.
                Answer variable = variables.Find(v => v.Text("property") == property);
                string called = variable != null ? variable.Text("name")
                    : property.Substring(0, property.Length - (property.EndsWith("By") ? 2 : 4)) + (property.EndsWith("By") ? " By" : " Date");
                object given;
                string value = values.TryGetValue(called, out given) ? Convert.ToString(given) : file.Part("fields").Text(called);
                bool date = property.EndsWith("Date");
                if (!date) value = value.ToUpperInvariant();
                properties[property] = Shown(property, value);
                // The vault knows them by these names, whatever the variables are called.
                if (value != "") written[property.Substring(0, property.Length - (date ? 4 : 2)) + (date ? " Date" : " By")] = value;
            }
            string revision = step.Effect == "keep_revision" && file.Has("revision") ? file.Text("revision") : file.Text("next_revision");
            properties[Names.Revision] = revision;
            written["Revision"] = revision;
            if (kind == "drawing")
            {
                properties[Names.Watermark] = written["Watermark"] = "";
                properties[Names.ProjectPath] = written["Project Path"] = file.Text("folder");
            }

            WithHidden(_sw, OpenDocument, copy, delegate(IModelDoc2 doc)
            {
                RequireHere(name, CadFile.InVirtual(_sw, copy));
                CadFile open = new CadFile(_sw, doc);
                foreach (KeyValuePair<string, string> property in properties) open.WriteForFile(property.Key, property.Value);
                open.Save();
                return true;
            });
            return new { name = name, version = file.Number("version"), copy = copy, written = written };
        }

        /// <summary>Saving a file without what it uses could damage it.</summary>
        static void RequireHere(string name, IEnumerable<string> uses)
        {
            List<string> missing = uses.Where(used => !File.Exists(used)).Select(used => Path.GetFileName(used)).ToList();
            if (missing.Count > 0)
                throw new VaultException(name + " uses files that aren't on this computer: " + string.Join(", ", missing) + ". Get the latest version first.");
        }

        /// <summary>Opens one of PDMLite's own copies without showing it, and closes it again.</summary>
        internal static T WithHidden<T>(ISldWorks sw, Func<string, IModelDoc2> open, string copy, Func<IModelDoc2, T> work)
        {
            string kind = FileStatus.KindOf(copy);
            int type = (int)(kind == "part" ? swDocumentTypes_e.swDocPART : kind == "assembly" ? swDocumentTypes_e.swDocASSEMBLY : swDocumentTypes_e.swDocDRAWING);
            sw.DocumentVisible(false, type);
            IModelDoc2 doc = null;
            try
            {
                IModelDoc2 opened = open(copy);
                // Another file of that name is the user's, and stays open.
                if (!string.Equals(opened.GetPathName(), copy, StringComparison.OrdinalIgnoreCase))
                    throw new VaultException("SOLIDWORKS opened another file called " + Path.GetFileName(copy) + " instead of the vault's copy. Close it first.");
                doc = opened;
                return work(doc);
            }
            finally
            {
                if (doc != null) sw.CloseDoc(doc.GetTitle());
                sw.DocumentVisible(true, type);
            }
        }

        /// <summary>Returns something the user should know, or null.</summary>
        string One(string action, string path, FileQuestion question)
        {
            switch (action)
            {
                case "check-out": CheckOut(path); return null;
                case "check-in": return CheckIn(path, question.Comment, question.KeepCheckedOut, question.Replace ? question.Files.First(f => string.Equals(f.Path, path, StringComparison.OrdinalIgnoreCase)).Replaces : 0);
                case "undo-check-out": return UndoCheckOut(path);
                default: _helper.Run("change-state", path, action); return null;
            }
        }

        List<FileStatus> Statuses(IEnumerable<string> paths)
        {
            List<FileStatus> statuses = _helper.Overview(paths);
            HashSet<string> unsaved = Unsaved(statuses.Select(s => s.Path));
            foreach (FileStatus status in statuses) status.Unsaved = unsaved.Contains(status.Path);
            return statuses;
        }

        IEnumerable<string> PartsFirst(IEnumerable<string> chosen)
        {
            FileNode all = new FileNode("");
            foreach (string path in chosen) all.Children.Add(_tree.Read(path));
            return all.PartsFirst().Select(f => f.Path).Where(p => p != "");
        }

        FileQuestion Question(string action, IList<string> chosen)
        {
            HashSet<string> asked = new HashSet<string>(chosen, StringComparer.OrdinalIgnoreCase);
            Dictionary<string, FileStatus> statuses = new Dictionary<string, FileStatus>(StringComparer.OrdinalIgnoreCase);
            foreach (FileStatus status in Statuses(PartsFirst(chosen))) statuses[status.Path] = status;

            List<FileChoice> files = new List<FileChoice>();
            HashSet<string> listed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            Library library = null;
            if (action == "check-in" && _sw != null)
            {
                library = new Library(this, _sw, _helper, _user, OpenDocument);
                library.Plan(chosen.Select(path => _tree.Read(path)).ToList(), statuses);
                // Said before anything is asked, as far as the user hasn't got a choice in it.
                library.Problems(chosen);
            }
            foreach (string path in chosen) Offer(action, _tree.Read(path), 0, asked, statuses, listed, files, library);
            Step first = statuses.ContainsKey(chosen[0]) ? statuses[chosen[0]].Step(action) : null;
            if (first != null)
            {
                foreach (FileChoice file in files)
                    if (asked.Contains(file.Path) && file.Status.Step(action).Id != first.Id)
                        throw new VaultException("These files are in different states, so choose " + first.Name + " for one state at a time.");
                files.RemoveAll(file => file.Status.Step(action).Id != first.Id);
            }
            FileQuestion question = new FileQuestion { Title = Sentence(action), Button = Sentence(action), Files = files, Hint = "", Library = library };
            switch (action)
            {
                case "check-in":
                    question.AsksComment = question.AsksKeep = true;
                    question.Hint = "Parts that are new or changed are ticked, because the files that use them need them in the vault.";
                    break;
                case "release":
                    question.Hint = "A file can only be released together with the files it uses, so those are ticked too.";
                    break;
                case "undo-check-out":
                    question.Hint = "Lets go of the files without storing a new version.";
                    break;
            }
            if (files.Count == 1) question.Hint = action == "undo-check-out" ? question.Hint : "";
            if (files.Exists(f => f.Outside != null))
                question.Hint = (question.Hint + "\nParts from outside the vault folder get a copy in it, which is used from then on. The files outside stay as they are.").Trim();
            if (library != null) question.Hint = (question.Hint + "\n" + library.Left()).Trim();
            if (action == "check-in") OfferReplacing(question);
            return question;
        }

        /// <summary>Finds out which of the files may have their latest version replaced.</summary>
        void OfferReplacing(FileQuestion question)
        {
            List<FileChoice> stored = question.Files.Where(f => f.Status.InVault && f.Outside == null).ToList();
            if (stored.Count == 0) return;
            question.AsksReplace = true;
            try
            {
                List<Answer> answers = _helper.About(stored.Select(f => f.Path), "overwritable");
                for (int i = 0; i < stored.Count; i++)
                {
                    stored[i].Bound = answers[i].Text("reason");
                    stored[i].Replaces = stored[i].Bound == "" ? answers[i].Number("version") : 0;
                }
            }
            // Such as from an older helper. Checking in as a new version doesn't depend on this.
            catch (VaultException ex) { foreach (FileChoice file in stored) file.Bound = "that could not be looked up. " + ex.Message; }
            question.CanReplace = stored.Any(f => f.Replaces > 0);
            if (!question.CanReplace)
                question.Hint = (question.Hint + "\n" + (question.Files.Count == 1 ? "The latest version" : "The latest version of " + stored[0].Status.Name) +
                    " can't be replaced, because " + stored[0].Bound.TrimEnd('.') + ".").Trim();
        }

        static void Offer(string action, FileNode node, int depth, HashSet<string> asked, Dictionary<string, FileStatus> statuses,
            HashSet<string> listed, List<FileChoice> files, Library library)
        {
            if (!listed.Add(node.Path)) return;
            FileStatus status = statuses[node.Path];
            Outsider outside = library == null ? null : library.Find(node.Path);
            if (outside != null)
            {
                bool taken = outside.How != Taking.Leave;
                if (taken) files.Add(new FileChoice { Status = status, Depth = depth, Ticked = true, Outside = outside });
                foreach (FileNode child in node.Children) Offer(action, child, taken ? depth + 1 : depth, asked, statuses, listed, files, library);
                return;
            }
            Step step = status.Step(action);
            bool needed = action == "release" || (action == "check-in" && (!status.InVault || status.Changed)) || (step != null && step.Approves);
            bool offered = status.Refusal(action) == null;
            if (offered)
                files.Add(new FileChoice { Status = status, Depth = depth, Ticked = needed || asked.Contains(node.Path) });
            foreach (FileNode child in node.Children)
                Offer(action, child, offered ? depth + 1 : depth, asked, statuses, listed, files, library);
        }

        void CheckOut(string path)
        {
            IModelDoc2 doc = Loaded(path);
            FileStatus status = _helper.Overview(new[] { path })[0];
            // SOLIDWORKS keeps the file open, so it can't simply be replaced underneath it.
            if (doc != null && status.Old) Reload(new[] { path });
            _helper.Run("check-out", path);
            if (doc != null) new CadFile(_sw, Loaded(path)).SetReadOnly(false);
        }

        /// <summary>What copies of library parts are to say about where they came from, until they are checked in.</summary>
        readonly Dictionary<string, string> _records = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        /// <summary>The files that were sent to the vault, whether or not that went well.</summary>
        readonly HashSet<string> _sent = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        /// <summary>Checks in a copy of a library part, which becomes a part like any other.</summary>
        internal string CheckInCopy(string path, string record, string comment)
        {
            _records[path] = record;
            try { return CheckIn(path, comment, false, 0); }
            finally { _records.Remove(path); }
        }

        /// <summary>Whether a check-in from a moment ago that went wrong may have been stored all the same.</summary>
        internal bool MayBeStored(string path, bool wasNew)
        {
            if (!_sent.Contains(path)) return false;
            try
            {
                FileStatus now = _helper.Overview(new[] { path })[0];
                // Kept checked out, it is stored if the vault has this very content.
                return now.InVault && (wasNew || !now.HeldHere || !now.Changed);
            }
            // Without knowing, it is taken for stored: then nothing is undone that the vault may count on.
            catch (VaultException) { return true; }
        }

        /// <param name="replaces">The version to replace, or 0 to add one.</param>
        string CheckIn(string path, string comment, bool keep, int replaces)
        {
            List<string> notes = new List<string>();
            Answer status = _helper.Run("status", path);
            // A new file may be added from outside the vault folder, and what follows at once uses the same path.
            bool added = !status.Is("in_vault");
            if (IsCadFile(path))
            {
                WithDocument(path, delegate(CadFile file)
                {
                    string record;
                    if (_records.TryGetValue(path, out record)) file.MarkCopied(record);
                    else file.MarkTouched();
                    // The vault's variables say what the data card holds. A server from before them has a fixed card.
                    List<Answer> variables = _helper.ServerList("/variables");
                    // Written before saving, so that a title block shows what the release will make true.
                    Answer about = status.Part("file");
                    file.WriteForFile(Names.Revision, about.Has("next_revision") ? about.Text("next_revision") : status.Text("working_revision"));
                    string number = status.Part("card").Text("part_number");
                    if (number != "") file.WriteForFile(Names.PartNumber, number);
                    Measured measured = variables == null ? null : TitleBlock(file, path, status, number, added, variables, notes);
                    Answer stored = Store(file, path, comment, false, replaces, variables, measured, notes);
                    // A new part or assembly is only given its number as it is added, so it isn't in the file yet.
                    string given = stored.Text("part_number");
                    if (added && given != "") AddPartNumber(file, path, comment, given, keep, variables, measured, notes);
                    else Hold(file, path, stored.Number("version"), keep, added, notes);
                    return stored;
                });
            }
            else
            {
                Dictionary<string, object> request = new Dictionary<string, object> { { "file", path }, { "comment", comment },
                    { "card", new Dictionary<string, string>() }, { "references", new object[0] } };
                Answer stored = SendContent(request, replaces);
                Note(notes, path, stored);
                if (keep) KeepCheckedOut(path, stored.Number("version"), added, notes);
            }
            return notes.Count == 0 ? null : string.Join("\n\n", notes);
        }

        /// <summary>An approval as a title block shows it: dates the way this computer writes them.</summary>
        static string Shown(string property, string value)
        {
            DateTime day;
            return property.EndsWith("Date") && DateTime.TryParseExact(value, "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out day)
                ? day.ToString("d") : value.ToUpperInvariant();
        }

        /// <summary>
        /// The vault clears the approval with a new revision, and the file still has the one before. Without this, that would
        /// stay in the title block beside a revision that nobody approved.
        /// </summary>
        static void KeepApprovalTrue(CadFile file, Answer status, bool added, List<Answer> variables, Dictionary<string, string> present)
        {
            foreach (string property in Names.Approval)
            {
                Answer variable = variables.Find(v => v.Text("property") == property);
                if (variable == null) continue;
                string shown, holds = added ? "" : Shown(property, status.Part("card").Part("fields").Text(variable.Text("name")));
                if (!present.TryGetValue(property, out shown)) shown = "";
                if (shown != holds || file.OwnValues(property).Values.Any(own => own != holds)) file.WriteForFile(property, holds);
            }
        }

        /// <summary>What was measured of a model before it was saved.</summary>
        class Measured { public string Weight; }

        /// <summary>Writes into the file what its title block, or that of its drawing, is to show.</summary>
        Measured TitleBlock(CadFile file, string path, Answer status, string number, bool added, List<Answer> variables, List<string> notes)
        {
            string kind = FileStatus.KindOf(path);
            Dictionary<string, string> present = file.Effective();
            KeepApprovalTrue(file, status, added, variables, present);
            if (number != "") file.WriteForFile(Names.PartNo, number);
            if (added)
            {
                string by;
                if (!NoAuthor && (!present.TryGetValue(Names.DrawnBy, out by) || by == ""))
                {
                    Answer me = _helper.Run("session");
                    string name = me.Text("full_name") != "" ? me.Text("full_name") : me.Text("user");
                    if (name != "") file.WriteProperty(Names.DrawnBy, name);
                }
                if (!present.TryGetValue(Names.DateDrawn, out by) || by == "") file.WriteProperty(Names.DateDrawn, DateTime.Today.ToString("d"));
            }
            Measured measured = new Measured();
            if (kind == "drawing")
            {
                file.CopyFromModel(notes);
                string folder = status.Part("file").Has("folder") ? status.Part("file").Text("folder") : FolderInVault(path);
                file.WriteProperty(Names.ProjectPath, folder);
                file.WriteProperty(Names.Watermark, Names.NotReleased);
                if (!file.WeighsInKilograms)
                    notes.Add(Path.GetFileName(path) + " works in another unit of mass than kg, so a weight in its title block would be wrong. " +
                        "Change it under Tools > Options > Document Properties > Units.");
                return measured;
            }
            measured.Weight = file.Weight(notes);
            string shown;
            // An empty weight means a part without a material. What is in the file then stays, because somebody may have typed it.
            if (measured.Weight != null && file.LinkedToMass(Names.Weight))
            {
                if (measured.Weight == "") notes.Add("The Weight in " + file.Name + " is linked to its mass, so without a material it shows a made-up number.");
            }
            else if (!string.IsNullOrEmpty(measured.Weight)) file.WriteWhereRead(Names.Weight, measured.Weight);
            else if (measured.Weight == "" && present.TryGetValue(Names.Weight, out shown) && shown != "")
                notes.Add("The weight typed in " + file.Name + " was left in the file, and is not used.");
            string applied = file.AppliedMaterial(file.ActiveConfiguration), typed;
            if (applied != "" && (!present.TryGetValue(Names.Material, out typed) || typed == "")) file.WriteWhereRead(Names.Material, applied);
            return measured;
        }

        /// <summary>Where a file that is new to the vault lies under the vault folder. Empty at the top, or outside it.</summary>
        string FolderInVault(string path)
        {
            string root = _helper.Run("settings").Text("folder").TrimEnd('\\') + "\\", folder = Path.GetDirectoryName(path) + "\\";
            if (!folder.StartsWith(root, StringComparison.OrdinalIgnoreCase)) return "";
            return folder.Substring(root.Length).TrimEnd('\\').Replace('\\', '/');
        }

        /// <summary>A command of its own for replacing, so that nothing older can take it for one that adds a version.</summary>
        Answer SendContent(Dictionary<string, object> request, int replaces)
        {
            if (replaces > 0) request["version"] = replaces;
            _sent.Add((string)request["file"]);
            return _helper.Send(request, replaces > 0 ? "overwrite" : "check-in");
        }

        /// <summary>Saves an open file and stores it, as a new version or in place of the one given.</summary>
        Answer Store(CadFile file, string path, string comment, bool justAdded, int replaces, List<Answer> variables, Measured measured, List<string> notes)
        {
            file.Save();
            Dictionary<string, object> request = new Dictionary<string, object>
                { { "file", path }, { "comment", comment }, { "just_added", justAdded } };
            List<object> references = new List<object>();
            if (variables == null)
            {
                foreach (KeyValuePair<string, int> used in file.ReadReferences())
                    references.Add(new { file = used.Key, quantity = used.Value });
                request["card"] = file.ReadCard();
            }
            else
            {
                foreach (Use used in file.ReadUses())
                    references.Add(new { file = used.Path, quantity = used.Quantity, configuration = used.Configuration });
                string kind = FileStatus.KindOf(path);
                request["card"] = file.ReadCard(variables, kind, measured.Weight, notes);
                if (kind == "part" || kind == "assembly")
                {
                    request["configurations"] = file.ReadConfigurations(variables, kind, measured.Weight);
                    request["active_configuration"] = file.ActiveConfiguration;
                }
            }
            request["references"] = references;
            Answer stored = SendContent(request, replaces);
            Note(notes, path, stored);
            return stored;
        }

        static void Note(List<string> notes, string path, Answer stored)
        {
            if (stored.Has("warning")) notes.Add(Path.GetFileName(path) + " is stored, but: " + stored.Text("warning"));
        }

        /// <summary>
        /// Checks the file out again if it is to be kept, and otherwise leaves it read-only. The version is stored by
        /// now, so trouble here is only worth a note.
        /// </summary>
        void Hold(CadFile file, string path, int version, bool keep, bool added, List<string> notes)
        {
            bool? held = keep ? KeepCheckedOut(path, version, added, notes) : false;
            // Without knowing, it is left as it is.
            if (held == null) return;
            try { file.SetReadOnly(!held.Value); }
            catch (VaultException ex) { notes.Add(Path.GetFileName(path) + " is stored as version " + version + ". " + ex.Message); }
        }

        /// <summary>Checks out a file that was just stored. Returns whether it is checked out here, or null if unknown.</summary>
        bool? KeepCheckedOut(string path, int version, bool added, List<string> notes)
        {
            try
            {
                HoldInVault(path, added);
                return true;
            }
            catch (VaultException ex)
            {
                string about = Path.GetFileName(path) + " is stored as version " + version +
                    ", but keeping it checked out failed: " + ex.Message;
                bool? held = null;
                // Asked rather than assumed, because a reply can be lost after the vault has acted.
                try { held = _helper.Run("status", path).Is("held_here"); }
                catch (VaultException) { }
                notes.Add(about + (held == null ? "\n\nLook whether it is checked out."
                    : held.Value ? "\n\nIt is checked out to you." : "\n\nIt is not checked out."));
                return held;
            }
        }

        void HoldInVault(string path, bool added)
        {
            if (added) _helper.Run("check-out", path, "--just-added");
            else _helper.Run("check-out", path);
        }

        /// <summary>
        /// Stores the file again with its part number in it, so that no version that can be released has a blank title
        /// block. That replaces the first version, or adds a second one where that isn't possible. The first version is
        /// safe by now, so a failure here is only worth a note.
        /// </summary>
        void AddPartNumber(CadFile file, string path, string comment, string number, bool keep, List<Answer> variables, Measured measured, List<string> notes)
        {
            bool stored = false;
            try
            {
                HoldInVault(path, true);
                file.SetReadOnly(false);
                file.WriteForFile(Names.PartNumber, number);
                if (variables != null) file.WriteForFile(Names.PartNo, number);
                int replaces = OnlyVersion(path);
                Answer second = Store(file, path, replaces > 0 ? comment : "Part number added", true, replaces, variables, measured, notes);
                stored = true;
                Hold(file, path, second.Number("version"), keep, true, notes);
            }
            catch (Exception ex)
            {
                string name = Path.GetFileName(path);
                string about = stored ? name + " is stored with its part number, but: " + ex.Message
                    : name + " is stored, but not with its part number " + number + " in the file: " + ex.Message;
                // Asked rather than assumed, because a reply can be lost after the vault has acted.
                try
                {
                    bool held = _helper.Run("status", path).Is("held_here");
                    file.SetReadOnly(!held);
                    about += held ? "\n\nIt is left checked out to you." : "\n\nIt is not checked out.";
                    if (!stored) about += held ? " Check it in again to store the number."
                        : " Look at its history, and if the number is missing, check it out and check it in again.";
                }
                catch (Exception) { about += "\n\nLook whether it is still checked out."; }
                notes.Add(about);
            }
        }

        /// <summary>1 if that is the only version and it may be replaced, otherwise 0, such as with an older server.</summary>
        int OnlyVersion(string path)
        {
            try
            {
                Answer answer = _helper.About(new[] { path }, "overwritable")[0];
                return answer.Text("reason") == "" && answer.Number("version") == 1 ? 1 : 0;
            }
            catch (VaultException) { return 0; }
        }

        string UndoCheckOut(string path)
        {
            if (_helper.Run("undo-check-out", path).Is("has_changes"))
                return "Your changed copy of " + Path.GetFileName(path) + " is still on this computer, but not in the vault. To go " +
                    "back to the vault's version, close the file and move or delete your copy. The vault's version then takes its place.";
            IModelDoc2 doc = Loaded(path);
            if (doc != null) new CadFile(_sw, doc).SetReadOnly(true);
            return null;
        }

        /// <summary>The open files that getting the latest version would reload: older than the vault's, and not held here.</summary>
        List<FileStatus> Reloads(IList<string> chosen)
        {
            return Statuses(PartsFirst(chosen)).Where(s => s.Old && !s.HeldHere && Loaded(s.Path) != null).ToList();
        }

        /// <summary>
        /// Reloading throws away whatever SOLIDWORKS has changed and not saved, and it gives no warning. A file that was
        /// never checked out can hold such changes. So can the files used by one that is reloaded.
        /// </summary>
        bool MayReload(IList<string> chosen)
        {
            if (chosen.Count == 0) return true;
            List<string> reloaded = Reloads(chosen).ConvertAll(s => s.Path);
            List<string> lost = PartsFirst(reloaded).Where(delegate(string path)
            {
                IModelDoc2 doc = Loaded(path);
                return doc != null && doc.GetSaveFlag();
            }).Select(path => Path.GetFileName(path)).ToList();
            return lost.Count == 0 || _user.Discard("SOLIDWORKS has changes that aren't saved in: " + string.Join(", ", lost) +
                ".\n\nGetting the newer version from the vault throws them away. To keep them, cancel, and save each under another " +
                "name first (File > Save As, saving a copy).\n\nSOLIDWORKS also says this of files it only rebuilt. " +
                "Continue, and lose any changes?", "Discard changes");
        }

        /// <summary>Gets the latest version of files and all they use, and reloads those that are open.</summary>
        void GetLatest(IList<string> chosen)
        {
            if (MayReload(chosen)) Reload(chosen);
        }

        /// <summary>The same, once the user has had the chance to say no.</summary>
        void Reload(IList<string> chosen)
        {
            List<string> open = Reloads(chosen).ConvertAll(s => s.Path), shown = new List<string>();
            Action goBack = Front();
            foreach (string path in open)
            {
                IModelDoc2 doc = Loaded(path);
                // SOLIDWORKS 2026 crashes when it reloads a file that is only open as part of another. In a window of its own it doesn't.
                if (!HasWindow(doc))
                {
                    shown.Add(path);
                    Activate(doc);
                }
                doc.ForceReleaseLocks();
            }
            try { foreach (string path in chosen) _helper.Run("open", Path.GetFileName(path)); }
            finally
            {
                // Also after a failure, because these files have let go of the disk.
                foreach (string path in open)
                {
                    IModelDoc2 doc = Loaded(path);
                    if (doc == null || !HasWindow(doc) || doc.ReloadOrReplace(true, path, true) != (int)swComponentReloadError_e.swReloadOkay)
                        _user.Tell(Path.GetFileName(path) + " is up to date on disk, but SOLIDWORKS could not reload it. Close it and open it again.");
                }
                // Closes only the window, because the other file still uses it.
                foreach (string path in shown)
                {
                    IModelDoc2 doc = Loaded(path);
                    if (doc != null) _sw.CloseDoc(doc.GetTitle());
                }
                if (shown.Count > 0) goBack();
            }
        }

        /// <summary>What brings the file back in front that is there now. By its path, because a reload makes it another object.</summary>
        Action Front()
        {
            IModelDoc2 doc = _sw == null ? null : _sw.ActiveDoc as IModelDoc2;
            string path = doc == null ? "" : doc.GetPathName();
            // One that was never saved has no path, and can't have been reloaded.
            return delegate { Activate(path == "" ? doc : Loaded(path)); };
        }

        /// <summary>Whether a file is open by itself, and not only because another file uses it.</summary>
        internal static bool HasWindow(IModelDoc2 doc) { return doc.GetFirstModelView() != null; }

        /// <summary>Works on a file that need not be open, and leaves SOLIDWORKS as it was.</summary>
        Answer WithDocument(string path, Func<CadFile, Answer> work)
        {
            IModelDoc2 doc = Loaded(path);
            if (doc != null) return work(new CadFile(_sw, doc));
            doc = OpenDocument(path);
            // SOLIDWORKS has a name open only once, and answers with that one. It could be a library's.
            if (!string.Equals(doc.GetPathName(), path, StringComparison.OrdinalIgnoreCase))
                throw new VaultException("SOLIDWORKS has another file called " + Path.GetFileName(path) + " open, at " + doc.GetPathName() + ". Close it first.");
            try { return work(new CadFile(_sw, doc)); }
            finally { _sw.CloseDoc(doc.GetTitle()); }
        }

        void Rename(IList<string> chosen)
        {
            if (chosen.Count > 1) throw new VaultException("Rename or move one file at a time.");
            Answer about = _helper.Run("relocation", Path.GetFileName(chosen[0]));
            RelocationQuestion question = new RelocationQuestion(about);
            if (!_user.AskName(question)) return;
            List<object> moves = question.Moves();
            if (moves.Count == 0) return;
            List<Answer> users = question.Users();
            string[] held = users.Count == 0 && !IsCadFile(chosen[0]) ? new string[0] : about.Texts("held").Where(IsCadFile).ToArray();
            bool needed = held.Length > 0 || users.Any(user => IsCadFile(user.Text("name")));
            if (_sw == null && needed && !StartSolidWorks("change the paths in the files that use " + question.FileName)) return;
            new Relocator(_sw, _helper, _user, OpenDocument).Run(moves, held);
        }

        bool StartSolidWorks(string purpose)
        {
            if (_start == null || !_user.Confirm("SOLIDWORKS has to " + purpose +
                " first. It will start in the background, which can take a minute.")) return false;
            BegunSolidWorks begun = _start();
            _sw = begun.App;
            _started = begun.Ours;
            _tree = new FileTree(_sw);
            return true;
        }

        public void OpenFromVault()
        {
            string name = _user.PickFile(_helper);
            if (name == null) return;
            string path = OpenPath(name);
            if (path == null) path = _helper.Run("open", name).Text("path");
            // SOLIDWORKS holds on to a file that it has open, so an old copy has to be reloaded.
            else GetLatest(new[] { path });
            Open(path);
        }

        /// <summary>Where a file of this name that SOLIDWORKS has open is, or null. The vault has each name once.</summary>
        string OpenPath(string name)
        {
            Array docs = _sw.GetDocuments() as Array;
            string path = docs == null ? null : docs.Cast<IModelDoc2>().Select(doc => doc.GetPathName())
                .FirstOrDefault(p => string.Equals(Path.GetFileName(p), name, StringComparison.OrdinalIgnoreCase));
            // One of the same name from outside the vault's folder is another file.
            if (path == null) return null;
            FileStatus status = _helper.Overview(new[] { path })[0];
            return status.InVault && status.Expected == "" ? path : null;
        }

        /// <summary>Opens a local file in SOLIDWORKS and makes it the active one.</summary>
        public void Open(string path)
        {
            if (!IsCadFile(path)) { _user.Tell("It is in " + path + ". It isn't a SOLIDWORKS file, so it was not opened."); return; }
            Activate(Loaded(path) ?? OpenDocument(path));
        }

        IModelDoc2 OpenDocument(string path)
        {
            int type = (int)(FileStatus.KindOf(path) == "part" ? swDocumentTypes_e.swDocPART
                : FileStatus.KindOf(path) == "assembly" ? swDocumentTypes_e.swDocASSEMBLY : swDocumentTypes_e.swDocDRAWING);
            int errors = 0, warnings = 0;
            IModelDoc2 doc = _sw.OpenDoc6(path, type, (int)swOpenDocOptions_e.swOpenDocOptions_Silent, "", ref errors, ref warnings);
            if (doc == null) throw new VaultException("SOLIDWORKS could not open " + path + ", error " + errors + ".");
            return doc;
        }

        void Activate(IModelDoc2 doc)
        {
            int errors = 0;
            if (doc != null)
                _sw.ActivateDoc3(doc.GetTitle(), false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
        }
    }
}
