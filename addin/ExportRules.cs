// When export jobs may run, and which files they made may be opened. Nothing here needs SOLIDWORKS, so that it can be tested.
using System;
using System.IO;

namespace PdmLite
{
    public static class ExportRules
    {
        /// <summary>What a macro makes can be any kind of file, and opening some kinds runs them.</summary>
        static readonly string[] Opened = { ".pdf", ".step", ".stp", ".stl", ".dxf", ".dwg", ".png", ".jpg", ".txt", ".csv" };

        public static bool MayOpen(string name)
        {
            string type = Path.GetExtension(name);
            return Array.Exists(Opened, known => string.Equals(known, type, StringComparison.OrdinalIgnoreCase));
        }

        /// <summary>
        /// A translator that crashes takes SOLIDWORKS with it, so a job is only taken while the keyboard and mouse are still
        /// and no open document has unsaved changes.
        /// </summary>
        public static bool MayTake(bool still, bool unsaved) { return still && !unsaved; }

        /// <summary>Nor in a SOLIDWORKS that the Explorer menu started out of sight, nor behind a window somebody may be reading.</summary>
        public static bool Suits(bool visible, bool windowOpen) { return visible && !windowOpen; }

        public enum Next { Export, Hold, LetGo, GiveBack }

        /// <summary>
        /// What to do with a job that has been taken, asked right before the export. While the user is at work it is given
        /// back to the vault. An older server can't take it back and counts every take as an attempt, so then it is held,
        /// and in the end its lease is left to run out.
        /// </summary>
        public static Next Taken(bool suits, bool still, bool unsaved, bool namesFree, DateTime now, DateTime end, bool canGiveBack)
        {
            if (now > end) return Next.LetGo;
            if (suits && MayTake(still, unsaved) && namesFree) return Next.Export;
            return NotNow(canGiveBack);
        }

        /// <summary>What to do with a job that can't be done at this moment.</summary>
        public static Next NotNow(bool canGiveBack) { return canGiveBack ? Next.GiveBack : Next.Hold; }
    }

    /// <summary>
    /// A note on disk that an export is under way. One that is still there when its SOLIDWORKS has gone says that the export
    /// took SOLIDWORKS with it, and that job must not be run again by itself.
    /// </summary>
    public class ExportMark
    {
        readonly string _file;

        public ExportMark(string file) { _file = file; }

        public bool There { get { return File.Exists(_file); } }

        /// <summary>
        /// Makes the mark, unless there is one already: that belongs to another SOLIDWORKS, which is exporting or went down
        /// while it did. It appears in one go, so that two can't both make it and none is ever seen half written.
        /// </summary>
        /// <returns>Whether it was made. If not, the one that is there stays as it is.</returns>
        public bool Make(int job, int process)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(_file));
            string mine = _file + "." + process;
            File.WriteAllText(mine, job + " " + process);
            try
            {
                File.Move(mine, _file); // Fails if there is one.
                return true;
            }
            catch (IOException)
            {
                File.Delete(mine);
                return false;
            }
        }

        public void Clear()
        {
            try { File.Delete(_file); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }

        /// <summary>The job that stopped SOLIDWORKS, or 0 if there is none, also while another SOLIDWORKS is still at it.</summary>
        /// <param name="running">Whether a process is a SOLIDWORKS that is running.</param>
        public int Left(Func<int, bool> running)
        {
            if (!There) return 0;
            string[] parts = File.ReadAllText(_file).Split(' ');
            int job, process;
            if (parts.Length != 2 || !int.TryParse(parts[0], out job) || !int.TryParse(parts[1], out process))
            {
                Clear(); // Cut off while it was written, before any export began.
                return 0;
            }
            return running(process) ? 0 : job;
        }
    }
}
