using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace PdmLite
{
    /// <summary>One way a file can go from the state it is in, such as Check or Send back.</summary>
    public class Step
    {
        /// <summary>The workflow's number for it, or 0 with a server whose states are fixed.</summary>
        public int Id;
        public string Name, Effect = "";
        /// <summary>What VaultActions.Do is told to do.</summary>
        public string Action;
        public bool CommentRequired;
        /// <summary>The values to give: variable, label, required and prefill.</summary>
        public List<Answer> Asks = new List<Answer>();

        /// <summary>Whether it says something about the files as they are now, so that used files go with it.</summary>
        public bool Approves { get { return Effect == "release" || Asks.Count > 0; } }
    }

    /// <summary>Where one local file stands against the vault, in the words the panel and dialogs use.</summary>
    public class FileStatus
    {
        readonly Answer _row, _file, _checkout;

        public FileStatus(string path, Answer row)
        {
            Path = path;
            _row = row;
            _file = row.Part("file");
            _checkout = _file.Part("checkout");
        }

        public readonly string Path;
        public string Name { get { return System.IO.Path.GetFileName(Path); } }
        public bool InVault { get { return _row.Is("in_vault"); } }
        public bool Missing { get { return _row.Is("missing"); } }
        public bool HeldHere { get { return _row.Is("held_here"); } }
        public bool HeldElsewhere { get { return !HeldHere && _file.Has("checkout"); } }
        /// <summary>In SOLIDWORKS, but not saved yet. Set by whoever can ask SOLIDWORKS.</summary>
        public bool Unsaved;
        public bool Changed { get { return InVault && !Missing && (Unsaved || !_row.Has("local_version")); } }
        public bool Old { get { return !Changed && _row.Has("local_version") && (Replaced || _row.Number("local_version") != Latest); } }
        /// <summary>This copy is what its version held before a check-in replaced that. The number is still the same.</summary>
        public bool Replaced { get { return _row.Is("replaced"); } }
        /// <summary>The vault has or had this very content under this name.</summary>
        public bool HasLocalVersion { get { return InVault && _row.Has("local_version"); } }
        public int Latest { get { return _file.Number("latest_version"); } }
        /// <summary>What the vault calls it now, if this copy still has a name from before.</summary>
        public string NewName
        {
            get { return InVault && !string.Equals(_file.Text("name"), Name, StringComparison.OrdinalIgnoreCase) ? _file.Text("name") : ""; }
        }
        /// <summary>Where the vault's copy belongs, if this is another file with the same name.</summary>
        public string Expected { get { return InVault ? _row.Text("expected") : ""; } }
        public string RawState { get { return _file.Text("state"); } }
        public string Revision { get { return _file.Text("revision"); } }
        public string PartNumber { get { return _file.Text("part_number"); } }

        public string State { get { return InVault ? NameOfState(_file) : Missing ? "Missing" : "Not in vault"; } }

        /// <summary>What the workflow calls the state of a file, as the server describes the file.</summary>
        public static string NameOfState(Answer file) { return file.Has("state_name") ? file.Text("state_name") : StateName(file.Text("state")); }

        /// <summary>Whether the server says for itself what each state allows.</summary>
        /// <summary>Told by the helper, because the files of an older server look much the same.</summary>
        bool HasWorkflow { get { return _row.Is("workflow"); } }

        /// <summary>The ways out of the state the file is in, that this user may take.</summary>
        public List<Step> Steps
        {
            get
            {
                List<Step> steps = new List<Step>();
                if (!InVault) return steps;
                if (!HasWorkflow)
                {
                    foreach (string action in StateActions(RawState)) steps.Add(new Step { Name = VaultActions.Sentence(action), Action = action });
                    return steps;
                }
                foreach (Answer way in _row.List("transitions"))
                    steps.Add(new Step { Id = way.Number("id"), Name = way.Text("name"), Effect = way.Text("effect"), Action = "step:" + way.Text("name"),
                        CommentRequired = way.Is("comment_required"), Asks = way.List("asks") });
                return steps;
            }
        }

        public Step Step(string action) { return Steps.FirstOrDefault(s => s.Action == action); }

        public static string StateName(string state)
        {
            switch (state)
            {
                case "in_work": return "In Work";
                case "released": return "Released";
                case "minor_edit": return "Minor Edit";
                case "obsolete": return "Obsolete";
                default: return state;
            }
        }

        /// <summary>Your version and the latest one, as SOLIDWORKS PDM writes it: 2/3.</summary>
        public string Version
        {
            get
            {
                if (!InVault) return "-";
                return (Missing ? "-" : _row.Has("local_version") ? _row.Text("local_version") + (Replaced ? " old" : "") : "edited") + "/" + Latest;
            }
        }

        public string CheckedOutBy
        {
            get
            {
                if (HeldHere) return "You";
                return HeldElsewhere ? _checkout.Text("user") + " on " + _checkout.Text("computer") : "";
            }
        }

        public string Kind { get { return KindOf(Path); } }

        public static string KindOf(string path)
        {
            switch (System.IO.Path.GetExtension(path).ToUpperInvariant())
            {
                case ".SLDPRT": return "part";
                case ".SLDASM": return "assembly";
                case ".SLDDRW": return "drawing";
                default: return "other";
            }
        }

        public string Badge
        {
            get
            {
                if (Missing) return "missing";
                if (!InVault) return "new";
                if (HeldHere) return "mine";
                if (HeldElsewhere) return "other";
                if (Changed) return "changed";
                if (Old) return "old";
                if (_file.Text("state_kind") == "locked") return "locked";
                return RawState == "released" ? "released" : "";
            }
        }

        /// <summary>What deserves attention, or an empty text.</summary>
        public string Warning
        {
            get
            {
                if (Missing) return "The file is missing on this computer";
                if (!InVault) return "Not in the vault yet";
                // Added from File Explorer, so nothing has read its properties and references.
                if (_file.Is("unread")) return "Open it in SOLIDWORKS and check it in once";
                if (NewName != "") return "Now called " + NewName + " in the vault";
                if (Expected != "") return "Not the vault's copy, which is at " + Expected;
                if (HeldElsewhere) return "Checked out by " + CheckedOutBy;
                if (Changed && !HeldHere) return "Changed without being checked out";
                if (Old && Replaced) return "Version " + _row.Text("local_version") + " was replaced in the vault since";
                if (Old) return "There is a newer version in the vault";
                return HeldHere && Changed ? "Changed since it was checked out" : "";
            }
        }

        /// <summary>Why an action can't be done on this file, or null if it can.</summary>
        public string Refusal(string action)
        {
            // Getting, checking out and letting go all work without a local copy.
            if (Missing && (!InVault || (action != "get-latest" && action != "check-out" && action != "undo-check-out" && action != "rename")))
                return Name + " is missing on this computer.";
            if (NewName != "" && action != "get-latest")
                return Name + " is now called " + NewName + " in the vault. Get the latest version, and use that.";
            if (Expected != "" && action != "get-latest")
                return Path + " is not the vault's copy of " + Name + ", which belongs at " + Expected +
                    ". Nothing was done. If this one holds your work, move it there first.";
            if (action == "check-in")
                return !InVault || HeldHere ? null : Name + " is not checked out on this computer.";
            if (!InVault) return Name + " is not in the vault yet. Check it in to add it.";
            if (action == "get-latest") return null;
            if (action == "undo-check-out") return HeldHere ? null : Name + " is not checked out on this computer.";
            if (HeldHere || HeldElsewhere)
                return Name + " is checked out by " + (HeldHere ? "you. Check it in first." : CheckedOutBy + ".");
            if (action == "rename") return null;
            // Nothing has read it, so it can't be moved on. The server would refuse checking and releasing it.
            if (_file.Is("unread") && (action == "change-state" || action.StartsWith("step:")))
                return Name + " was added from File Explorer, so nobody has read its properties and references. " +
                    "Open it in SOLIDWORKS and check it in once.";
            if (action == "check-out")
            {
                if (HasWorkflow && _file.Text("state_kind") == "locked")
                    return Name + " is " + State + ". Send it back, or finish releasing it, before checking it out.";
                return (HasWorkflow ? _file.Text("state_kind") == "editable" : RawState == "in_work" || RawState == "minor_edit") ? null
                    : Name + " is " + State + ". Start a new revision or a minor edit first.";
            }
            bool possible = action == "change-state" ? Steps.Count > 0 : Step(action) != null;
            return possible ? null : Name + " is " + State + ", so that isn't possible now.";
        }

        /// <summary>The ways out of a state, as charted in the spec.</summary>
        public static string[] StateActions(string state)
        {
            switch (state)
            {
                case "in_work": return new[] { "release" };
                case "released": return new[] { "new-revision", "minor-edit", "retire" };
                case "minor_edit": return new[] { "finish-minor-edit" };
                case "obsolete": return new[] { "reinstate" };
                default: return new string[0];
            }
        }
    }
}
