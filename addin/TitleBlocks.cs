using System;
using System.Collections.Generic;
using System.Windows.Forms;
using SolidWorks.Interop.sldworks;
using SolidWorks.Interop.swconst;

namespace PdmLite
{
    /// <summary>
    /// Fills the title blocks of drawings from their models as you work: when a drawing comes to the front, gets a view or is
    /// saved. It shows nothing and lets no exception out, because SOLIDWORKS calls it.
    /// </summary>
    public class TitleBlocks : IDisposable
    {
        readonly SldWorks _sw;
        /// <summary>The drawings listened to, which also keeps the delegates alive.</summary>
        readonly Dictionary<object, DrawingWatch> _drawings = new Dictionary<object, DrawingWatch>();
        /// <summary>For what has to wait until SOLIDWORKS is done.</summary>
        readonly Control _poster = new Control();
        bool _filling, _gone;

        /// <summary>Whether a command of ours is at work, which writes into files itself.</summary>
        public bool Busy;
        /// <summary>For the test, whose SOLIDWORKS is hidden with everything in it.</summary>
        public bool AlsoHidden;

        public int Listening { get { return _drawings.Count; } }

        public TitleBlocks(SldWorks sw)
        {
            _sw = sw;
            IntPtr made = _poster.Handle; // So that it can be posted to.
            _sw.ActiveModelDocChangeNotify += Activated;
            FillLater();
        }

        public void Dispose()
        {
            if (_gone) return;
            _gone = true;
            try { _sw.ActiveModelDocChangeNotify -= Activated; }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
            foreach (DrawingWatch watch in new List<DrawingWatch>(_drawings.Values)) watch.Stop();
            _drawings.Clear();
            _poster.Dispose();
        }

        int Activated() { FillLater(); return 0; }

        void FillLater()
        {
            try { if (!_gone) _poster.BeginInvoke((Action)FillActive); }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
        }

        void FillActive()
        {
            try
            {
                IModelDoc2 doc = _gone ? null : _sw.ActiveDoc as IModelDoc2;
                // One that isn't shown is a copy that is being worked on, not a drawing of the user's.
                if (!(doc is IDrawingDoc) || !(AlsoHidden || doc.Visible)) return;
                if (!_drawings.ContainsKey(doc)) _drawings[doc] = new DrawingWatch(this, doc);
                Fill(doc);
            }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
        }

        void Fill(IModelDoc2 doc)
        {
            if (Busy || _filling || _gone) return;
            _filling = true;
            try { new CadFile(_sw, doc).FillTitleBlock(); }
            catch (Exception ex) { Ui.Log(ex.ToString()); }
            finally { _filling = false; }
        }

        /// <summary>Listens to one drawing until it is closed.</summary>
        class DrawingWatch
        {
            readonly TitleBlocks _owner;
            readonly IModelDoc2 _doc;
            readonly DrawingDoc _events;

            public DrawingWatch(TitleBlocks owner, IModelDoc2 doc)
            {
                _owner = owner;
                _doc = doc;
                _events = (DrawingDoc)doc;
                _events.FileSaveNotify += Saving;
                // The first for a file that gets its name from a program, the second for the Save As window.
                _events.FileSaveAsNotify += Saving;
                _events.FileSaveAsNotify2 += Saving;
                _events.AddItemNotify += Added;
                _events.DestroyNotify2 += Closing;
            }

            public void Stop()
            {
                try
                {
                    _events.FileSaveNotify -= Saving;
                    _events.FileSaveAsNotify -= Saving;
                    _events.FileSaveAsNotify2 -= Saving;
                    _events.AddItemNotify -= Added;
                    _events.DestroyNotify2 -= Closing;
                }
                catch (Exception ex) { Ui.Log(ex.ToString()); }
            }

            // Before the file is written, so that the values are in it.
            int Saving(string name) { _owner.Fill(_doc); return 0; }

            // ViewNewNotify2 stays silent for a view that is placed from a model.
            int Added(int what, string name)
            {
                if (what == (int)swNotifyEntityType_e.swNotifyDrawingView) _owner.FillLater();
                return 0;
            }

            int Closing(int how)
            {
                Stop();
                _owner._drawings.Remove(_doc);
                return 0;
            }
        }
    }
}
