// What the drawing and the checks share: an AdminWindow off the screen, which is never allowed to take the focus.
// Nothing here may ever appear on the screen.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace PdmLite.Test
{
    static partial class Program
    {
        [DllImport("kernel32.dll")] static extern uint SetErrorMode(uint mode);
        delegate IntPtr Hook(int code, IntPtr w, IntPtr l);
        [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int kind, Hook hook, IntPtr module, int thread);
        [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr w, IntPtr l);
        [DllImport("kernel32.dll")] static extern int GetCurrentThreadId();
        [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);

        [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr window, int index);

        static int _failures, _passed;
        /// <summary>The size of a full HD screen, far off the real ones.</summary>
        static readonly Rectangle Away = new Rectangle(-30000, -30000, 1920, 1040);

        [STAThread]
        static int Main(string[] args)
        {
            // No crash box from Windows and none from Windows Forms. This comes before the first window.
            SetErrorMode(0x0001 | 0x0002);
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
            AppDomain.CurrentDomain.UnhandledException += delegate(object sender, UnhandledExceptionEventArgs e)
            {
                Console.WriteLine("FAIL: " + e.ExceptionObject);
                Environment.Exit(100);
            };
            try
            {
                Ui.PerMonitorProgram();
                Application.EnableVisualStyles();
                Ui.Store = null;
                Ui.Failed = delegate(Exception e)
                {
                    _failures++;
                    Console.WriteLine("FAIL " + e);
                };
                Hook never = delegate(int code, IntPtr w, IntPtr l) { return code == 5 ? (IntPtr)1 : CallNextHookEx(IntPtr.Zero, code, w, l); };
                SetWindowsHookEx(5, never, IntPtr.Zero, GetCurrentThreadId());
                if (args[0] == "draw") DrawAll(args[1], args.Skip(2).Select(a => int.Parse(a) / 100f).ToArray());
                else CheckAll();
                GC.KeepAlive(never);
                Console.WriteLine(_failures == 0 ? "PASS" + (_passed > 0 ? ": " + _passed + " checks" : "") : "FAIL: " + _failures);
                return _failures;
            }
            catch (Exception e)
            {
                Console.WriteLine("FAIL: " + e);
                return 100;
            }
        }

        static void Pump(int milliseconds = 60)
        {
            DateTime end = DateTime.UtcNow.AddMilliseconds(milliseconds);
            do { Application.DoEvents(); Thread.Sleep(10); } while (DateTime.UtcNow < end);
        }

        static AdminWindow Open(FakeServer server, bool dark, float scale)
        {
            Ui.Forced = scale;
            AdminWindow window = new AdminWindow(new Theme(dark), server);
            window.ShowInTaskbar = false;
            // A dialog that nothing was said about is cancelled.
            window.ShowForm = delegate { return DialogResult.Cancel; };
            window.Prepare(scale, Away);
            window.Show();
            Pump(200);
            return window;
        }

        static void Close(AdminWindow window)
        {
            window.Hide();
            window.Dispose();
        }

        static IEnumerable<Control> All(Control from)
        {
            foreach (Control child in from.Controls)
            {
                yield return child;
                foreach (Control below in All(child)) yield return below;
            }
        }

        static IEnumerable<T> Seen<T>(Control from) where T : Control { return All(from).OfType<T>().Where(c => c.Visible); }

        static void Save(Form form, string path)
        {
            using (Bitmap picture = new Bitmap(form.Width, form.Height, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(picture))
                {
                    IntPtr dc = g.GetHdc();
                    PrintWindow(form.Handle, dc, 2);
                    g.ReleaseHdc(dc);
                    // Parts that are off every screen are never painted, so what is inside is asked for separately.
                    using (Bitmap inside = new Bitmap(form.Width, form.Height, PixelFormat.Format32bppArgb))
                    {
                        form.DrawToBitmap(inside, new Rectangle(0, 0, form.Width, form.Height));
                        Point corner = form.PointToScreen(Point.Empty);
                        Rectangle client = new Rectangle(corner.X - form.Left, corner.Y - form.Top, form.ClientSize.Width, form.ClientSize.Height);
                        g.DrawImage(inside, client, client, GraphicsUnit.Pixel);
                    }
                }
                int edge = Math.Max(0, (form.Width - form.ClientSize.Width) / 2 - 1);
                Rectangle seen = new Rectangle(edge, 0, form.Width - 2 * edge, form.Height - edge);
                using (Bitmap window = picture.Clone(seen, picture.PixelFormat))
                    window.Save(path, ImageFormat.Png);
            }
        }

        static void Wrong(string where, string what)
        {
            _failures++;
            Console.WriteLine("FAIL {0}: {1}", where, what);
        }

        /// <summary>How many pixels of a control differ from its background.</summary>
        static int Ink(Control control)
        {
            using (Bitmap picture = new Bitmap(control.Width, control.Height, PixelFormat.Format32bppArgb))
            {
                control.DrawToBitmap(picture, new Rectangle(Point.Empty, control.Size));
                Dictionary<int, int> colours = new Dictionary<int, int>();
                for (int y = 0; y < picture.Height; y++)
                    for (int x = 0; x < picture.Width; x++)
                    {
                        int colour = picture.GetPixel(x, y).ToArgb(), count;
                        colours.TryGetValue(colour, out count);
                        colours[colour] = count + 1;
                    }
                return picture.Width * picture.Height - colours.Values.Max();
            }
        }

        /// <summary>The first column from here on with anything but background in it.</summary>
        static int FirstInk(Control control, int from)
        {
            using (Bitmap picture = new Bitmap(control.Width, control.Height, PixelFormat.Format32bppArgb))
            {
                control.DrawToBitmap(picture, new Rectangle(Point.Empty, control.Size));
                int back = picture.GetPixel(picture.Width - 1, picture.Height - 1).ToArgb();
                for (int x = from; x < picture.Width; x++)
                    for (int y = 0; y < picture.Height; y++)
                        if (picture.GetPixel(x, y).ToArgb() != back) return x;
                return picture.Width;
            }
        }

        /// <summary>Nothing may be cut off: every control with words on it, and every cell of a list, has room for them.</summary>
        static void Room(Control control, string where)
        {
            foreach (Control child in control.Controls)
            {
                if (!child.Visible) continue;
                bool words = child is Label || child is Button || child is CheckBox;
                if (words && child.Text != "")
                {
                    Size wants;
                    // A label that wraps is judged by what it paints, below.
                    if (child is Label) wants = ((Label)child).AutoSize ? TextRenderer.MeasureText(child.Text, child.Font) : child.Size;
                    else if (child is CheckBox) wants = child.GetPreferredSize(child.MaximumSize);
                    else if (child is ThemedButton) wants = child.GetPreferredSize(Size.Empty);
                    else wants = TextRenderer.MeasureText(child.Text, child.Font);
                    if (child.Width < wants.Width - 1 || child.Height < wants.Height - 1)
                        Wrong(where, "cut off: " + child.Text + " " + child.Size + " wants " + wants);
                }
                if ((control is Stack || control is Flow) && child.Right > control.Width + 1)
                    Wrong(where, "outside its box: " + child.GetType().Name + " " + child.Text);
                Scroller scroller = child as Scroller;
                if (scroller != null && scroller.Content.Width > scroller.ClientSize.Width)
                    Wrong(where, "a page scrolls sideways: " + scroller.Content.Width + " in " + scroller.ClientSize.Width);
                if (scroller != null && scroller.IsHandleCreated && (GetWindowLong(scroller.Handle, -16) & 0x100000) != 0)
                    Wrong(where, "a page has a sideways scroll bar");
                // Measuring can be wrong about where words wrap, so what is painted is looked at too: with more height, no
                // more of the words may show.
                if ((child is Label && !((Label)child).AutoSize || child is CheckBox) && child.Text != "" && child.Width > 0 && child.Height > 0)
                {
                    Size size = child.Size;
                    int here = Ink(child);
                    child.Height = size.Height * 2 + 4 * child.Font.Height;
                    int roomy = Ink(child);
                    child.Size = size;
                    if (roomy > here) Wrong(where, "not all of it is painted: " + child.Text + " " + size);
                }
                // A note under a tick box starts where the box's own words start.
                if (child is Label && Look.Of(child).UnderTick && control.Controls.GetChildIndex(child) > 0)
                {
                    CheckBox tick = control.Controls[control.Controls.GetChildIndex(child) - 1] as CheckBox;
                    if (tick != null)
                    {
                        // Past the box itself, which is no wider than the line is high.
                        int ticked = tick.Left + FirstInk(tick, tick.Font.Height - 1), note = child.Left + FirstInk(child, 0);
                        // A letter's own shape moves it a little.
                        if (Math.Abs(ticked - note) > 1 + child.Font.Height / 16) Wrong(where, "a note starts " + (note - ticked) + " pixels beside its tick box's words: " + child.Text);
                    }
                }
                ListView list = child as ListView;
                if (list != null)
                {
                    int columns = 0;
                    foreach (ColumnHeader column in list.Columns) columns += column.Width;
                    if (columns > list.ClientSize.Width + 1) Wrong(where, "a list is wider than its room: " + columns + " in " + list.ClientSize.Width);
                    foreach (ListViewItem item in list.Items)
                        for (int i = 0; i < list.Columns.Count - (string.IsNullOrEmpty(list.AccessibleDescription) ? 0 : 1) && i < item.SubItems.Count; i++)
                            if (TextRenderer.MeasureText(item.SubItems[i].Text, list.Font, Size.Empty, TextFormatFlags.NoPrefix).Width + 4 > list.Columns[i].Width)
                                Wrong(where, "cut off in a list: " + item.SubItems[i].Text);
                }
                Room(child, where);
            }
        }
    }
}
