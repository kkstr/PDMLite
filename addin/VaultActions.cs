using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>What the actions need to ask or tell the user. The test answers in the user's place.</summary>
    public interface IUser
    {
        void Tell(string message);
        bool Confirm(string question);
        /// <summary>Returns null if the user cancels.</summary>
        string AskComment(string title);
        /// <summary>Returns the name of a file in the vault, or null if the user cancels.</summary>
        string PickFile(Helper helper);
    }

    /// <summary>Everything the add-in can do. Failures are thrown as VaultException.</summary>
    public class VaultActions
    {
        readonly ISldWorks _sw;
        readonly Helper _helper;
        readonly IUser _user;

        public VaultActions(ISldWorks sw, Helper helper, IUser user) { _sw = sw; _helper = helper; _user = user; }

        public static bool IsCadFile(string path)
        {
            string type = Path.GetExtension(path).ToUpperInvariant();
            return type == ".SLDPRT" || type == ".SLDASM" || type == ".SLDDRW";
        }

        CadFile Active()
        {
            IModelDoc2 doc = _sw.ActiveDoc as IModelDoc2;
            if (doc == null) throw new VaultException("Open a part, assembly or drawing first.");
            CadFile file = new CadFile(_sw, doc);
            if (file.FilePath == "") throw new VaultException("Save the file under its final name first.");
            return file;
        }

        public void CheckOut()
        {
            CadFile file = Active();
            Answer status = _helper.Run("status", file.FilePath);
            if (!status.Is("in_vault")) throw new VaultException(file.Name + " is not in the vault yet. Check it in to add it.");
            int latest = status.Part("file").Number("latest_version");
            if (status.Has("local_version") && status.Number("local_version") != latest)
                // SOLIDWORKS keeps the file open, so it can't be replaced underneath it.
                throw new VaultException("You have version " + status.Text("local_version") + " open, and the latest is " +
                    latest + ". Close the file, then use Open from vault.");
            _helper.Run("check-out", file.FilePath);
            file.SetReadOnly(false);
        }

        public void CheckIn()
        {
            CadFile file = Active();
            Answer status = _helper.Run("status", file.FilePath);
            bool isNew = !status.Is("in_vault");
            if (!isNew && !status.Is("held_here"))
                throw new VaultException(file.Name + " is not checked out on this computer.");
            string comment = _user.AskComment((isNew ? "Add " : "Check in ") + file.Name);
            if (comment == null) return;

            // Written before saving, so that a title block shows what the release will make true.
            file.WriteProperty("Revision", status.Text("working_revision"));
            string number = status.Part("card").Text("part_number");
            if (number != "") file.WriteProperty("Part Number", number);
            file.Save();

            List<object> references = new List<object>();
            foreach (KeyValuePair<string, int> used in file.ReadReferences())
                references.Add(new { file = used.Key, quantity = used.Value });
            Answer stored = _helper.Send(
                new { file = file.FilePath, comment = comment, card = file.ReadCard(), references = references }, "check-in");
            file.SetReadOnly(true);
            if (stored.Has("warning")) _user.Tell("Stored, but: " + stored.Text("warning"));
        }

        public void UndoCheckOut()
        {
            CadFile file = Active();
            if (!_user.Confirm("Let go of " + file.Name + " without storing a new version?")) return;
            Answer result = _helper.Run("undo-check-out", file.FilePath);
            if (result.Is("has_changes"))
                _user.Tell("Your changed copy of " + file.Name + " is still on this computer, but not in the vault. To go " +
                    "back to the vault's version, close the file, move or delete your copy, then use Open from vault.");
            else
                file.SetReadOnly(true);
        }

        /// <summary>"new-revision" becomes "New revision".</summary>
        public static string Sentence(string action) { return char.ToUpper(action[0]) + action.Substring(1).Replace('-', ' '); }

        /// <summary>Release, new-revision, minor-edit, finish-minor-edit, retire or reinstate.</summary>
        public void ChangeState(string action)
        {
            CadFile file = Active();
            if (!_user.Confirm(Sentence(action) + ": " + file.Name + "?")) return;
            _helper.Run("change-state", file.FilePath, action);
        }

        public void OpenFromVault()
        {
            string name = _user.PickFile(_helper);
            if (name == null) return;
            Open(_helper.Run("open", name).Text("path"));
        }

        /// <summary>Opens a local file in SOLIDWORKS and makes it the active one.</summary>
        public void Open(string path)
        {
            int type;
            switch (Path.GetExtension(path).ToUpperInvariant())
            {
                case ".SLDPRT": type = (int)swDocumentTypes_e.swDocPART; break;
                case ".SLDASM": type = (int)swDocumentTypes_e.swDocASSEMBLY; break;
                case ".SLDDRW": type = (int)swDocumentTypes_e.swDocDRAWING; break;
                default:
                    _user.Tell("Saved as " + path + ". It isn't a SOLIDWORKS file, so it was not opened.");
                    return;
            }
            int errors = 0, warnings = 0;
            IModelDoc2 doc = _sw.OpenDoc6(path, type, (int)swOpenDocOptions_e.swOpenDocOptions_Silent, "", ref errors, ref warnings);
            if (doc == null) throw new VaultException("SOLIDWORKS could not open " + path + ", error " + errors + ".");
            _sw.ActivateDoc3(doc.GetTitle(), false, (int)swRebuildOnActivation_e.swDontRebuildActiveDoc, ref errors);
        }

        /// <summary>The open file's path, or null. Quick, and must run on the SOLIDWORKS thread.</summary>
        public string ActivePath()
        {
            IModelDoc2 doc = _sw.ActiveDoc as IModelDoc2;
            string path = doc == null ? null : doc.GetPathName();
            return string.IsNullOrEmpty(path) ? null : path;
        }

        /// <summary>Where a file stands, for the panel. Doesn't touch SOLIDWORKS, so any thread will do.</summary>
        public static string Describe(Helper helper, string path)
        {
            Answer status = helper.Run("status", path);
            if (!status.Is("in_vault")) return "Not in the vault yet";
            Answer file = status.Part("file"), checkout = file.Part("checkout");
            StringBuilder text = new StringBuilder();
            string state = file.Text("state").Replace('_', ' ');
            text.Append(char.ToUpper(state[0])).Append(state.Substring(1));
            if (file.Has("revision")) text.Append(", revision ").Append(file.Text("revision"));
            text.AppendLine();
            text.AppendLine("Version " + file.Text("latest_version") + " is the latest");
            string local = status.Text("local_version");
            if (local == "") text.AppendLine("Your copy has changes");
            else if (local != file.Text("latest_version")) text.AppendLine("Your copy is version " + local);
            if (status.Is("held_here")) text.AppendLine("Checked out to you here");
            else if (file.Has("checkout"))
                text.AppendLine("Checked out by " + checkout.Text("user") + " on " + checkout.Text("computer"));
            string number = status.Part("card").Text("part_number");
            if (number != "") text.AppendLine("Part number " + number);
            return text.ToString();
        }
    }
}
