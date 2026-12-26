using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;

namespace PdmLite
{
    /// <summary>
    /// Does the waiting jobs while SOLIDWORKS is open and nobody is using it, one at a time. The vault is asked and the files
    /// are fetched away from SOLIDWORKS' thread, and only the export itself runs on it.
    /// </summary>
    class ExportRunner : IDisposable
    {
        const int Look = 30000, Renew = 180000;
        /// <summary>After this long the job is let go of, and another try or another computer takes it.</summary>
        static readonly TimeSpan Limit = TimeSpan.FromMinutes(30);
        static readonly TimeSpan Quiet = TimeSpan.FromSeconds(10);

        readonly ISldWorks _sw;
        readonly Helper _helper;
        readonly Control _thread = new Control();
        readonly System.Windows.Forms.Timer _timer = new System.Windows.Forms.Timer { Interval = Look };
        bool _working, _disposed;
        readonly ExportMark _mark = new ExportMark(Path.ChangeExtension(Helper.SettingsFile, "exporting"));
        Held _held;

        /// <summary>A job that has been taken and fetched, and not yet done.</summary>
        class Held
        {
            public int Id;
            public Answer Job, Taken;
            public DateTime End;
            public System.Threading.Timer Keep;
            /// <summary>The server is an older one that can't take it back.</summary>
            public bool Stays;
        }

        public ExportRunner(ISldWorks sw, Helper helper)
        {
            _sw = sw;
            _helper = helper;
            IntPtr made = _thread.Handle; // So that answers can come back to this thread.
            _timer.Tick += delegate { Ui.Guard(Tick); };
            _timer.Start();
        }

        public void Dispose()
        {
            _disposed = true;
            _timer.Dispose();
            // The lease of a job that was never started runs out by itself, where it couldn't be given back.
            if (_held != null) _held.Keep.Dispose();
        }

        [StructLayout(LayoutKind.Sequential)]
        struct LastInput { public uint Size, Time; }

        [DllImport("user32.dll")]
        static extern bool GetLastInputInfo(ref LastInput info);

        /// <summary>An export holds SOLIDWORKS up, so it waits until the keyboard and mouse have been still.</summary>
        static bool Idle()
        {
            LastInput info = new LastInput { Size = 8 };
            return GetLastInputInfo(ref info) && unchecked((uint)System.Environment.TickCount - info.Time) >= Quiet.TotalMilliseconds;
        }

        bool Suits() { return ExportRules.Suits(_sw.Visible, Application.OpenForms.Cast<Form>().Any(form => form is PdmForm)); }

        bool Unsaved() { return Loaded().Any(doc => doc.GetSaveFlag()); }

        static bool IsSolidWorks(int process)
        {
            try { return process != Process.GetCurrentProcess().Id && Process.GetProcessById(process).ProcessName.Equals("SLDWORKS", StringComparison.OrdinalIgnoreCase); }
            catch (ArgumentException) { return false; }
            catch (InvalidOperationException) { return false; }
        }

        void Tick()
        {
            if (_working) return;
            if (_held != null) { Try(); return; }
            if (_mark.There) { Stopped(); return; }
            if (!Suits() || !ExportRules.MayTake(Idle(), Unsaved())) return;
            _working = true;
            Away(delegate { return _helper.RunList("jobs"); }, delegate(object answer)
            {
                // Signed out, no right to, or an older server: there is nothing to do, and nothing to say.
                Answer job = answer == null || !Suits() || !ExportRules.MayTake(Idle(), Unsaved()) ? null : ((List<Answer>)answer).FirstOrDefault(May);
                if (job == null) { _working = false; return; }
                Take(job);
            });
        }

        /// <summary>The last export took SOLIDWORKS with it. Its job is ended as failed, and a person decides about another try.</summary>
        void Stopped()
        {
            int id = _mark.Left(IsSolidWorks);
            if (id == 0) return; // Another SOLIDWORKS is exporting, and one export at a time is enough.
            _working = true;
            Away(delegate { return _helper.Send(new { id = id, message = "SOLIDWORKS stopped during this export." }, "stop-job"); },
                delegate(object answer)
                {
                    // Without the vault, the note stays and nothing else is taken.
                    if (answer != null) _mark.Clear();
                    _working = false;
                });
        }

        List<IModelDoc2> Loaded()
        {
            Array docs = _sw.GetDocuments() as Array;
            return docs == null ? new List<IModelDoc2>() : docs.Cast<IModelDoc2>().ToList();
        }

        /// <summary>
        /// SOLIDWORKS holds one file of a name. So a job waits while any of its names is loaded, and a macro, which works on
        /// whatever is in front, waits until nothing is.
        /// </summary>
        bool May(Answer job)
        {
            List<IModelDoc2> docs = Loaded();
            if (job.Part("action").Text("kind") == "macro") return docs.Count == 0;
            HashSet<string> open = new HashSet<string>(docs.Select(d => Path.GetFileName(d.GetPathName())), StringComparer.OrdinalIgnoreCase);
            return !job.Texts("names").Any(open.Contains);
        }

        void Take(Answer job)
        {
            int id = job.Number("id");
            Away(delegate { return _helper.Send(new { id = id }, "take-job"); }, delegate(object answer)
            {
                _working = false;
                if (answer == null) return;
                DateTime end = DateTime.UtcNow + Limit;
                _held = new Held { Id = id, Job = job, Taken = (Answer)answer, End = end };
                _held.Keep = new System.Threading.Timer(delegate
                {
                    if (DateTime.UtcNow > end) return;
                    try { _helper.Send(new { id = id }, "renew-job"); }
                    catch (Exception) { } // Finishing then says what is wrong.
                }, null, Renew, Renew);
                Try();
            });
        }

        /// <summary>Asked again here, right before the export, because the vault and the download took a while.</summary>
        void Try()
        {
            Held held = _held;
            ExportRules.Next next = ExportRules.Taken(Suits(), Idle(), Unsaved(), May(held.Job), DateTime.UtcNow, held.End, !held.Stays);
            if (next == ExportRules.Next.LetGo) Drop(held);
            else if (next == ExportRules.Next.Export) Do(held);
            else NotNow(held);
        }

        void NotNow(Held held)
        {
            if (ExportRules.NotNow(!held.Stays) == ExportRules.Next.GiveBack) GiveBack(held);
        }

        /// <summary>Puts the job back for later. Without an answer it stays held, and this is tried again.</summary>
        void GiveBack(Held held)
        {
            _working = true;
            Away(delegate { return _helper.Send(new { id = held.Id }, "give-back-job"); }, delegate(object answer)
            {
                _working = false;
                Answer back = (Answer)answer;
                if (back == null) return;
                if (back.Is("given_back") || back.Is("not_held")) Drop(held);
                else held.Stays = true;
            });
        }

        void Drop(Held held)
        {
            held.Keep.Dispose();
            Remove(held.Taken.Text("folder"));
            _held = null;
        }

        void Do(Held held)
        {
            int id = held.Id;
            string made = null, why = null;
            bool skipped = false;
            _working = true;
            try
            {
                if (!_mark.Make(id, Process.GetCurrentProcess().Id))
                {
                    // Another SOLIDWORKS began an export since this job was taken.
                    _working = false;
                    NotNow(held);
                    return;
                }
                try { made = new Exporter(_sw).Make(held.Taken); }
                finally { _mark.Clear(); } // Not reached if SOLIDWORKS goes down, which is the point.
            }
            catch (SkippedException ex) { why = ex.Message; skipped = true; }
            catch (Exception ex) { why = ex.Message; }
            Away(delegate
            {
                try
                {
                    if (made != null) _helper.Send(new { id = id, name = Path.GetFileName(made), path = made }, "finish-job");
                    else _helper.Send(new { id = id, skipped = skipped, message = why }, "end-job");
                }
                finally
                {
                    held.Keep.Dispose();
                    Remove(held.Taken.Text("folder"));
                }
                return null;
            }, delegate(object nothing)
            {
                _held = null;
                _working = false;
            });
        }

        static void Remove(string folder)
        {
            try
            {
                foreach (string file in Directory.GetFiles(folder, "*", SearchOption.AllDirectories)) File.SetAttributes(file, FileAttributes.Normal);
                Directory.Delete(folder, true);
            }
            catch (IOException) { } // It only holds copies, in the folder for temporary files.
            catch (UnauthorizedAccessException) { }
        }

        /// <summary>Runs the work on another thread, and gives its answer, or null if it failed, to this one.</summary>
        void Away(Func<object> work, Action<object> then)
        {
            ThreadPool.QueueUserWorkItem(delegate
            {
                object answer = null;
                try { answer = work(); }
                catch (Exception) { }
                if (_disposed) return;
                try { _thread.BeginInvoke((Action)delegate { Ui.Guard(delegate { then(answer); }); }); }
                catch (InvalidOperationException) { } // SOLIDWORKS is closing.
            });
        }
    }
}
