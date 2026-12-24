using System;
using System.Collections.Generic;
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
        bool _busy, _disposed;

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

        void Tick()
        {
            if (_busy || !Idle()) return;
            _busy = true;
            Away(delegate { return _helper.RunList("jobs"); }, delegate(object answer)
            {
                // Signed out, no right to, or an older server: there is nothing to do, and nothing to say.
                Answer job = answer == null ? null : ((List<Answer>)answer).FirstOrDefault(May);
                if (job == null) { _busy = false; return; }
                Take(job.Number("id"));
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

        void Take(int id)
        {
            Away(delegate { return _helper.Send(new { id = id }, "take-job"); }, delegate(object answer)
            {
                if (answer == null) { _busy = false; return; }
                Do(id, (Answer)answer);
            });
        }

        void Do(int id, Answer taken)
        {
            DateTime end = DateTime.UtcNow + Limit;
            System.Threading.Timer keep = new System.Threading.Timer(delegate
            {
                if (DateTime.UtcNow > end) return;
                try { _helper.Send(new { id = id }, "renew-job"); }
                catch (Exception) { } // Finishing then says what is wrong.
            }, null, Renew, Renew);
            string made = null, why = null;
            bool skipped = false;
            try { made = new Exporter(_sw).Make(taken); }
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
                    keep.Dispose();
                    Remove(taken.Text("folder"));
                }
                return null;
            }, delegate(object nothing) { _busy = false; });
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
