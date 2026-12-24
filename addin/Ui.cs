// Sizes, fonts and windows that are right on every monitor. Everything is written down in units of a
// screen at 100%, and multiplied by the scale of the monitor the window is on.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Microsoft.Win32;

namespace PdmLite
{
    public static class Ui
    {
        [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
        [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)] static extern int SetWindowTheme(IntPtr window, string app, string id);

        [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr w, IntPtr l);

        /// <summary>Gives a list its check boxes or branches of another size, and throws the ones before away.</summary>
        public static void StateImages(ListView list, ImageList next)
        {
            ImageList before = list.StateImageList;
            LetGoOfStateImages(list);
            list.StateImageList = next;
            if (before != null && before != next) before.Dispose();
        }

        /// <summary>
        /// Windows destroys the state images of a list with check boxes along with the list, although they are ours. Windows
        /// Forms then destroys them a second time, and by then that can be another list of the same program, SOLIDWORKS' own
        /// included. So they are taken away from every list before it goes.
        /// </summary>
        public static void LetGoOfStateImages(Control within)
        {
            const int SetImageList = 0x1003, State = 2;
            ListView list = within as ListView;
            if (list != null && list.IsHandleCreated) SendMessage(list.Handle, SetImageList, (IntPtr)State, IntPtr.Zero);
            foreach (Control child in within.Controls) LetGoOfStateImages(child);
        }

        /// <summary>The test draws windows as they would be at another scale.</summary>
        public static float? Forced;
        /// <summary>The test keeps windows here, off the screen, and otherwise shows them as they are for a user.</summary>
        public static Rectangle? Area;
        /// <summary>Where window sizes are remembered. Null remembers nothing.</summary>
        public static string Store = @"Software\PDMLite\Windows";

        /// <summary>Says that something went wrong in one of our windows. The test replaces it.</summary>
        public static Action<Exception> Failed = delegate(Exception e)
        {
            MessageBox.Show("Something went wrong in PDMLite, so what you were doing may not have been done.\n\n" + e.Message +
                "\n\nThe details are in " + ErrorLog + ".", "PDMLite", MessageBoxButtons.OK, MessageBoxIcon.Warning);
        };
        public static readonly string ErrorLog = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"PDMLite\window-errors.log");
        static readonly HashSet<string> _said = new HashSet<string>();

        /// <summary>
        /// Runs what a window does when something happens to it. A mistake there is said in our own words. Without this,
        /// .NET shows a box of its own, which tells nothing and offers to quit SOLIDWORKS.
        /// </summary>
        public static void Guard(Action action)
        {
            try { action(); }
            catch (Exception e) { Report(e); }
        }

        /// <summary>Each mistake is said once, so that one made while drawing can't bring up box after box.</summary>
        public static void Report(Exception error)
        {
            if (!_said.Add(error.GetType().FullName + error.StackTrace)) return;
            Log(error.ToString());
            Failed(error);
        }

        /// <summary>Kept so that what went wrong can still be found out after its message was closed.</summary>
        public static void Log(string text)
        {
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(ErrorLog));
                // Started anew when it has grown large.
                if (File.Exists(ErrorLog) && new FileInfo(ErrorLog).Length > 200000) File.Delete(ErrorLog);
                File.AppendAllText(ErrorLog, DateTime.Now.ToString("s") + " " + text + Environment.NewLine);
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }

        /// <summary>Windows' "Text size" setting, from 1 to 2.25.</summary>
        public static float TextSize
        {
            get
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Accessibility"))
                {
                    object value = key == null ? null : key.GetValue("TextScaleFactor");
                    return value is int ? Math.Max(100, Math.Min(225, (int)value)) / 100f : 1f;
                }
            }
        }

        /// <summary>Whether Windows is set to dark mode for programs.</summary>
        public static bool WindowsIsDark
        {
            get
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"))
                    return key != null && 0.Equals(key.GetValue("AppsUseLightTheme"));
            }
        }

        /// <summary>
        /// The scale of the monitor a window is on, with the text size. Graphics.DpiX won't do: in SOLIDWORKS it gives
        /// the scale of the main monitor, wherever the window is.
        /// </summary>
        public static float ScaleOf(IntPtr window)
        {
            if (Forced.HasValue) return Forced.Value;
            uint dpi = 0;
            try { if (window != IntPtr.Zero) dpi = GetDpiForWindow(window); }
            catch (EntryPointNotFoundException) { } // Before Windows 10 1607.
            if (dpi == 0) using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) dpi = (uint)g.DpiX;
            return dpi / 96f * TextSize;
        }

        /// <summary>Segoe UI, 10 points at 100%.</summary>
        public static Font Font(float scale, bool bold = false)
        {
            return new Font("Segoe UI", (float)Math.Round(13.33f * scale), bold ? FontStyle.Bold : FontStyle.Regular, GraphicsUnit.Pixel);
        }

        public static int Px(float scale, int units) { return (int)Math.Round(units * scale); }

        /// <summary>For a program of its own, so that Windows doesn't stretch its windows into a blur.</summary>
        public static void PerMonitorProgram()
        {
            try { SetProcessDpiAwarenessContext((IntPtr)(-4)); }
            catch (EntryPointNotFoundException) { }
        }

        /// <summary>
        /// Windows made until this is disposed of are told of every change of monitor, also inside SOLIDWORKS, which
        /// does that in an older way for its own windows.
        /// </summary>
        public static IDisposable PerMonitor() { return new Awareness(); }

        class Awareness : IDisposable
        {
            readonly IntPtr _before;

            public Awareness()
            {
                try { _before = SetThreadDpiAwarenessContext((IntPtr)(-4)); }
                catch (EntryPointNotFoundException) { }
            }

            public void Dispose()
            {
                if (_before != IntPtr.Zero) SetThreadDpiAwarenessContext(_before);
            }
        }

        public static void DarkTitle(IntPtr window, bool dark)
        {
            int on = dark ? 1 : 0;
            try { DwmSetWindowAttribute(window, 20, ref on, sizeof(int)); }
            catch (DllNotFoundException) { }
        }

        /// <summary>Scroll bars and drop-down lists that fit the colours.</summary>
        public static void Native(Control control, string look)
        {
            if (control.IsHandleCreated) SetWindowTheme(control.Handle, look, null);
            else control.HandleCreated += delegate { Ui.Guard(delegate { SetWindowTheme(control.Handle, look, null); }); };
        }

        /// <summary>Gives a box a scroll bar only once there are more lines than fit.</summary>
        public static void ScrollWhenNeeded(TextBox box, Func<int> lines)
        {
            Action scroll = delegate
            {
                // It may have gone while this waited.
                if (!box.IsHandleCreated || box.IsDisposed) return;
                ScrollBars wanted = lines() * box.Font.Height > box.ClientSize.Height ? ScrollBars.Vertical : ScrollBars.None;
                if (box.ScrollBars != wanted) box.ScrollBars = wanted;
            };
            // Put off, because Windows makes the box anew for this, and can't while it is being made or laid out.
            EventHandler later = delegate
            {
                Guard(delegate { if (box.IsHandleCreated) box.BeginInvoke((Action)delegate { Guard(scroll); }); });
            };
            box.TextChanged += later;
            box.SizeChanged += later;
            box.HandleCreated += later;
        }

        /// <summary>Makes each column as wide as what is in it, within reason.</summary>
        public static void FitColumns(ListView list, float scale, int first = 0)
        {
            if (list.Columns.Count == 0) return;
            int[] widths = new int[list.Columns.Count];
            for (int i = 0; i < widths.Length; i++) widths[i] = TextRenderer.MeasureText(list.Columns[i].Text, list.Font).Width + Px(scale, 16);
            int icon = list.SmallImageList == null ? 0 : list.SmallImageList.ImageSize.Width;
            int box = list.StateImageList == null ? 0 : list.StateImageList.ImageSize.Width;
            foreach (ListViewItem item in list.Items)
                for (int i = 0; i < widths.Length && i < item.SubItems.Count; i++)
                {
                    int width = TextRenderer.MeasureText(item.SubItems[i].Text, list.Font, Size.Empty, TextFormatFlags.NoPrefix).Width + Px(scale, 14);
                    if (i == 0) width += icon * (item.IndentCount + 1) + box + Px(scale, 6);
                    int most = i == 0 && first > 0 ? first : Px(scale, 420);
                    widths[i] = Math.Max(widths[i], Math.Min(width, most));
                }
            // The last column also fills what is left, and this is the least it may be.
            list.Columns[widths.Length - 1].Tag = widths[widths.Length - 1];
            for (int i = 0; i < widths.Length - 1; i++) list.Columns[i].Width = widths[i];
            int others = 0;
            for (int i = 0; i < widths.Length - 1; i++) others += widths[i];
            list.Columns[widths.Length - 1].Width = Math.Max(widths[widths.Length - 1], list.ClientSize.Width - others);
        }

        public static Size? Recall(string name)
        {
            if (Store == null) return null;
            using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Store))
            {
                string[] parts = Convert.ToString(key == null ? null : key.GetValue(name)).Split('x');
                int width, height;
                return parts.Length == 2 && int.TryParse(parts[0], out width) && int.TryParse(parts[1], out height) && width > 0 && height > 0
                    ? (Size?)new Size(width, height) : null;
            }
        }

        public static void Remember(string name, Size size)
        {
            if (Store == null) return;
            using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Store))
                key.SetValue(name, size.Width + "x" + size.Height);
        }

        /// <summary>A window handle that dialogs can be shown in front of.</summary>
        public class Window : IWin32Window
        {
            public Window(IntPtr handle) { Handle = handle; }
            public IntPtr Handle { get; private set; }
        }
    }

    /// <summary>
    /// A window that takes its sizes from the monitor it is on, follows the theme, remembers its size and is never
    /// larger than the screen.
    /// </summary>
    public class PdmForm : Form
    {
        public readonly Theme Theme;
        public float S = 1;
        /// <summary>The window this one belongs to, such as SOLIDWORKS. It opens on the same monitor.</summary>
        public IntPtr Near;
        /// <summary>Called with the scale, at first and whenever it changes.</summary>
        public readonly List<Action<float>> Sizes = new List<Action<float>>();
        readonly Size _design, _least;
        readonly string _name;
        /// <summary>Set for windows that are as high as what is in them.</summary>
        public Func<int> ContentHeight;
        bool _ready;

        /// <param name="name">What its size is remembered as.</param>
        public PdmForm(Theme theme, string name, string title, int width, int height, int leastWidth, int leastHeight)
        {
            Theme = theme;
            _name = name;
            _design = new Size(width, height);
            _least = new Size(leastWidth, leastHeight);
            Text = title;
            AutoScaleMode = AutoScaleMode.None;
            BackColor = theme.Back;
            ForeColor = theme.Text;
            StartPosition = FormStartPosition.Manual;
            ShowIcon = false;
            ShowInTaskbar = false;
            MinimizeBox = false;
        }

        /// <summary>Lays out for a scale, without moving the window.</summary>
        public void Lay(float scale)
        {
            S = scale;
            SuspendLayout();
            Font = Ui.Font(scale);
            Padding = new Padding(Ui.Px(scale, 12));
            foreach (Action<float> size in Sizes) Ui.Guard(delegate { size(scale); });
            ResumeLayout(true);
        }

        /// <summary>Sizes and places the window on a screen's working area.</summary>
        public void Prepare(float scale, Rectangle work)
        {
            _ready = true;
            Ui.DarkTitle(Handle, Theme.Dark);
            MinimumSize = Size.Empty;
            Lay(scale);
            Size frame = Size - ClientSize;
            Size wanted = (ContentHeight == null ? Ui.Recall(_name) : null) ?? _design;
            int width = Math.Min(Ui.Px(scale, wanted.Width), work.Width - frame.Width);
            ClientSize = new Size(width, Math.Min(Ui.Px(scale, wanted.Height), work.Height - frame.Height));
            PerformLayout();
            if (ContentHeight != null) ClientSize = new Size(width, Math.Min(ContentHeight(), work.Height - frame.Height));
            Limit(scale, work);
            Location = new Point(work.X + (work.Width - Width) / 2, work.Y + (work.Height - Height) / 2);
            foreach (Action<float> size in Sizes) Ui.Guard(delegate { size(scale); });
        }

        void Limit(float scale, Rectangle work)
        {
            int height = Math.Min(Ui.Px(scale, _least.Height), work.Height);
            if (ContentHeight != null) height = Math.Min(Height, height);
            MinimumSize = new Size(Math.Min(Ui.Px(scale, _least.Width), work.Width), height);
        }

        protected override void OnLoad(EventArgs e)
        {
            Ui.Guard(delegate
            {
                if (!_ready)
                {
                    Rectangle area = Ui.Area ?? (Near != IntPtr.Zero ? Screen.FromHandle(Near) : Screen.FromPoint(Cursor.Position)).WorkingArea;
                    // Moved there first, so that the window has that monitor's scale.
                    Location = new Point(area.X + area.Width / 4, area.Y + area.Height / 4);
                    Prepare(Ui.ScaleOf(Handle), area);
                }
            });
            base.OnLoad(e);
        }

        protected override void WndProc(ref Message message)
        {
            const int DpiChanged = 0x02E0, Destroy = 0x0002;
            // It comes before the lists inside are destroyed.
            if (message.Msg == Destroy) Ui.LetGoOfStateImages(this);
            if (message.Msg == DpiChanged && _ready && !Ui.Forced.HasValue)
            {
                int[] to = new int[4];
                Marshal.Copy(message.LParam, to, 0, 4);
                float scale = (message.WParam.ToInt64() & 0xFFFF) / 96f * Ui.TextSize;
                Rectangle suggested = Rectangle.FromLTRB(to[0], to[1], to[2], to[3]);
                Rectangle work = Screen.FromRectangle(suggested).WorkingArea;
                MinimumSize = Size.Empty;
                Lay(scale);
                // Windows says where the window should go, at its new size.
                Bounds = new Rectangle(suggested.Location, new Size(Math.Min(suggested.Width, work.Width), Math.Min(suggested.Height, work.Height)));
                Limit(scale, work);
                return;
            }
            base.WndProc(ref message);
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (ContentHeight == null && WindowState == FormWindowState.Normal && _ready)
                Ui.Remember(_name, new Size((int)Math.Round(ClientSize.Width / S), (int)Math.Round(ClientSize.Height / S)));
            base.OnFormClosed(e);
        }
    }

    /// <summary>A button drawn here, so that it can be read in both themes, also when it can't be pressed.</summary>
    public class ThemedButton : Button
    {
        readonly Theme _theme;
        bool _over, _down;

        public ThemedButton(Theme theme, string text)
        {
            _theme = theme;
            Text = text;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }

        public override Size GetPreferredSize(Size proposed)
        {
            Size text = TextRenderer.MeasureText(Text, Font);
            return new Size(Math.Max(text.Width + text.Height * 2, text.Height * 5), text.Height + text.Height / 2 + 2);
        }

        protected override void OnMouseEnter(EventArgs e) { _over = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { _over = _down = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e) { _down = true; Invalidate(); base.OnMouseDown(e); }
        protected override void OnMouseUp(MouseEventArgs e) { _down = false; Invalidate(); base.OnMouseUp(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Ui.Guard(delegate
            {
                Rectangle all = ClientRectangle;
                using (Brush back = new SolidBrush(!Enabled ? _theme.Back : _down ? _theme.Selected : _over ? _theme.Hover : _theme.Field))
                    e.Graphics.FillRectangle(back, all);
                using (Pen edge = new Pen(IsDefault && Enabled ? _theme.Accent : _theme.Edge, IsDefault ? 2 : 1))
                    e.Graphics.DrawRectangle(edge, 1, 1, all.Width - 3, all.Height - 3);
                TextRenderer.DrawText(e.Graphics, Text, Font, all, !Enabled ? _theme.Disabled : _down ? _theme.SelectedText : _theme.Text,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | (ShowKeyboardCues ? 0 : TextFormatFlags.HidePrefix));
                if (Focused && ShowFocusCues) ControlPaint.DrawFocusRectangle(e.Graphics, Rectangle.Inflate(all, -4, -4), _theme.Text, _theme.Field);
            });
        }
    }

    /// <summary>A check box drawn here, because Windows' own stays white in a dark window.</summary>
    public class ThemedCheckBox : CheckBox
    {
        readonly Theme _theme;

        public ThemedCheckBox(Theme theme, string text)
        {
            _theme = theme;
            Text = text;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }

        int Box { get { return Font.Height - 2; } }
        int Space { get { return Box + Font.Height / 4; } }

        public override Size GetPreferredSize(Size proposed)
        {
            int most = MaximumSize.Width > 0 ? MaximumSize.Width - Space - 2 : int.MaxValue;
            Size text = TextRenderer.MeasureText(Text, Font, new Size(most, int.MaxValue), TextFormatFlags.WordBreak);
            return new Size(Space + text.Width + 2, Math.Max(text.Height, Box) + 4);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Ui.Guard(delegate
            {
                using (Brush back = new SolidBrush(_theme.Back)) e.Graphics.FillRectangle(back, ClientRectangle);
                using (Bitmap box = Icons.CheckBox(Box, Checked, _theme)) e.Graphics.DrawImage(box, 0, (Height - Box) / 2, Box, Box);
                Rectangle room = new Rectangle(Space, 0, Width - Space, Height);
                TextRenderer.DrawText(e.Graphics, Text, Font, room, Enabled ? _theme.Text : _theme.Disabled,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.WordBreak | (ShowKeyboardCues ? 0 : TextFormatFlags.HidePrefix));
                if (Focused && ShowFocusCues) ControlPaint.DrawFocusRectangle(e.Graphics, room, _theme.Text, _theme.Back);
            });
        }
    }
}
