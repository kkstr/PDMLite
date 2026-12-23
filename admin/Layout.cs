// What the pages are built from. Controls are laid out top to bottom or side by side by the code here, in units of a
// screen at 100%, so that nothing is cut off at any scale.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>How one control sits in a Stack or a Flow. Kept in its Tag.</summary>
    public class Look
    {
        /// <summary>Space above, in units.</summary>
        public int Gap = 8;
        /// <summary>The most it takes of the width, in units. 0 is all there is.</summary>
        public int Width;
        /// <summary>In units, for those that don't say how high they are.</summary>
        public int Height;
        /// <summary>Space to the left, in units.</summary>
        public int Indent;
        public bool Bold, Hidden;
        /// <summary>A note about the tick box above, starting where its words start.</summary>
        public bool UnderTick;
        /// <summary>Starts a line of its own in a Flow.</summary>
        public bool NewLine;

        public static Look Of(Control control)
        {
            Look look = control.Tag as Look;
            if (look == null) control.Tag = look = new Look();
            return look;
        }
    }

    static class Arranging
    {
        static readonly Dictionary<string, Font> Fonts = new Dictionary<string, Font>();

        public static Font Font(float scale, bool bold)
        {
            string key = scale + "/" + bold;
            Font font;
            if (!Fonts.TryGetValue(key, out font)) Fonts[key] = font = Ui.Font(scale, bold);
            return font;
        }

        /// <summary>Gives a control its size for a width, and returns it.</summary>
        public static Size Size(Control control, int width, float s)
        {
            Look look = Look.Of(control);
            if (look.Width > 0) width = Math.Min(width, Ui.Px(s, look.Width));
            if (look.Bold) control.Font = Font(s, true);
            Size size;
            Stack stack = control as Stack;
            Flow flow = control as Flow;
            if (stack != null) size = new Size(width, stack.Arrange(width, s));
            else if (flow != null) size = new Size(width, flow.Arrange(width, s));
            else if (control is Label)
                // Asked of the label, which leaves room beside its words that measuring the words alone would not know of.
                size = new Size(width, control.Text == "" ? 0 : control.GetPreferredSize(new Size(width, 0)).Height + 2);
            else if (control is CheckBox)
            {
                control.MaximumSize = new Size(width, 0);
                Size wants = control.GetPreferredSize(control.MaximumSize);
                size = new Size(Math.Min(width, wants.Width), wants.Height);
            }
            else if (control is Button)
            {
                Size wants = control.GetPreferredSize(System.Drawing.Size.Empty);
                size = new Size(Math.Min(width, wants.Width), wants.Height);
            }
            else if (control is TextBox)
                size = new Size(width, ((TextBox)control).Multiline ? Ui.Px(s, look.Height) : ((TextBox)control).PreferredHeight);
            else if (control is ComboBox) size = new Size(width, ((ComboBox)control).PreferredHeight);
            else size = new Size(width, Ui.Px(s, look.Height));
            control.Size = size;
            return control.Size;
        }
    }

    /// <summary>Controls under each other.</summary>
    public class Stack : Panel
    {
        /// <summary>Space around what is in it, in units.</summary>
        public int Inside;

        public T Add<T>(T control, int gap = 8, int width = 0, int indent = 0) where T : Control
        {
            Look look = Look.Of(control);
            look.Gap = gap;
            look.Width = width;
            look.Indent = indent;
            Controls.Add(control);
            return control;
        }

        public int Arrange(int width, float s)
        {
            int pad = Ui.Px(s, Inside), y = pad;
            bool first = true;
            foreach (Control child in Controls)
            {
                Look look = Look.Of(child);
                if (look.Hidden) { child.Visible = false; continue; }
                child.Visible = true;
                // Where ThemedCheckBox starts its words: past its box and the space after it, and the room GDI leaves beside them.
                int left = pad + (look.UnderTick ? child.Font.Height - 2 + child.Font.Height * 5 / 16 : Ui.Px(s, look.Indent));
                Size size = Arranging.Size(child, Math.Max(1, width - pad - left), s);
                if (size.Height == 0) continue;
                if (!first) y += Ui.Px(s, look.Gap);
                child.Location = new Point(left, y);
                y += child.Height;
                first = false;
            }
            return y + pad;
        }

        public void Empty()
        {
            while (Controls.Count > 0) Controls[0].Dispose();
        }
    }

    /// <summary>Controls side by side, going on to the next line when there is no more room.</summary>
    public class Flow : Panel
    {
        public int Inside;
        /// <summary>Keeps to the right, as the buttons of a window do.</summary>
        public bool ToTheRight;

        public T Add<T>(T control, int width = 0) where T : Control
        {
            Look.Of(control).Width = width;
            Controls.Add(control);
            return control;
        }

        public int Arrange(int width, float s)
        {
            int pad = Ui.Px(s, Inside), gap = Ui.Px(s, 8), x = pad, y = pad, high = 0;
            List<Control> line = new List<Control>();
            Action end = delegate
            {
                int shift = ToTheRight ? width - pad - (x - gap) : 0;
                foreach (Control one in line) one.Location = new Point(one.Left + shift, y + (high - one.Height) / 2);
                line.Clear();
            };
            foreach (Control child in Controls)
            {
                Look look = Look.Of(child);
                if (look.Hidden) { child.Visible = false; continue; }
                child.Visible = true;
                Size size = Arranging.Size(child, Math.Max(1, width - 2 * pad), s);
                // A width of its own keeps what follows in line from row to row.
                if (child is Label && look.Width > 0) size = Arranging.Size(child, Math.Max(1, width - 2 * pad), s);
                else if (child is Label)
                {
                    size = new Size(Math.Min(width - 2 * pad, TextRenderer.MeasureText(child.Text, child.Font, System.Drawing.Size.Empty, TextFormatFlags.NoPrefix).Width + 4), size.Height);
                    child.Size = Arranging.Size(child, size.Width, s);
                }
                if ((look.NewLine || x + child.Width > width - pad) && line.Count > 0)
                {
                    end();
                    x = pad;
                    y += high + gap;
                    high = 0;
                }
                child.Left = x;
                x += child.Width + gap;
                high = Math.Max(high, child.Height);
                line.Add(child);
            }
            end();
            return y + high + pad;
        }
    }

    /// <summary>A Stack that scrolls when it is higher than the room for it.</summary>
    public class Scroller : Panel
    {
        public readonly Stack Content = new Stack { Inside = 16 };
        public float S = 1;

        [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool ShowScrollBar(IntPtr window, int bar, bool show);

        public Scroller(Theme theme)
        {
            AutoScroll = true;
            Controls.Add(Content);
            Ui.Native(this, theme.Dark ? "DarkMode_Explorer" : "Explorer");
        }

        public void Refit()
        {
            if (ClientSize.Width <= 0) return;
            Point at = AutoScrollPosition;
            AutoScrollPosition = Point.Empty;
            // Room for the scroll bar is always left, so that its coming and going changes no line breaks.
            Fit(Width - SystemInformation.VerticalScrollBarWidth);
            // On a monitor at another scale than the first, the bar can be wider than Windows says.
            if (VerticalScroll.Visible && Content.Width > ClientSize.Width) Fit(ClientSize.Width);
            AutoScrollPosition = new Point(-at.X, -at.Y);
            // Windows can keep a sideways bar that was needed for a moment, although nothing is beside what is seen.
            if (IsHandleCreated && !HorizontalScroll.Visible) ShowScrollBar(Handle, 0, false);
        }

        void Fit(int width)
        {
            SuspendLayout();
            Content.Size = new Size(width, Content.Arrange(width, S));
            Content.Location = Point.Empty;
            ResumeLayout(true);
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            Ui.Guard(Refit);
        }
    }

    /// <summary>
    /// A list that shows the chosen row in the theme's colour and has nothing below the last row. Windows would paint a
    /// colour of its own over the chosen row, and run the lines between the columns on to the bottom.
    /// </summary>
    class QuietList : ListView
    {
        readonly Theme _theme;

        public QuietList(Theme theme) { _theme = theme; }

        protected override void WndProc(ref Message message)
        {
            base.WndProc(ref message);
            const int Paint = 0x000F, PrintClient = 0x0318;
            if (message.Msg != Paint && message.Msg != PrintClient) return;
            IntPtr dc = message.WParam;
            bool printing = message.Msg == PrintClient;
            Ui.Guard(delegate
            {
                using (Graphics g = printing ? Graphics.FromHdc(dc) : Graphics.FromHwnd(Handle)) Tidy(g);
            });
        }

        void Tidy(Graphics g)
        {
            if (View != View.Details || Items.Count == 0) return;
            foreach (ListViewItem item in SelectedItems)
            {
                // Windows can ask for a repaint while the rows are still going in, when one is not there yet.
                if (item == null) continue;
                Rectangle row = item.Bounds;
                if (row.Bottom <= 0 || row.Top >= ClientSize.Height) continue;
                // Under the header nothing is drawn, so that a row scrolled half out of sight leaves it alone.
                ListViewItem top = TopItem;
                if (top != null && row.Top < top.Bounds.Top) continue;
                using (Brush back = new SolidBrush(_theme.Selected)) g.FillRectangle(back, row);
                int x = row.X;
                for (int i = 0; i < Columns.Count && i < item.SubItems.Count; i++)
                {
                    Rectangle cell = new Rectangle(x, row.Y, Columns[i].Width, row.Height);
                    TextRenderer.DrawText(g, item.SubItems[i].Text, Font, Rectangle.Inflate(cell, -3, 0), item.ForeColor == ForeColor ? _theme.SelectedText : item.ForeColor,
                        TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
                    x += Columns[i].Width;
                }
            }
            ListViewItem last = Items[Items.Count - 1];
            if (last == null) return;
            int end = last.Bounds.Bottom;
            if (end < ClientSize.Height) using (Brush back = new SolidBrush(_theme.Back)) g.FillRectangle(back, 0, end, ClientSize.Width, ClientSize.Height - end);
        }
    }

    /// <summary>Makes the controls of the pages, in the theme.</summary>
    public class Make
    {
        readonly Theme _theme;

        public Make(Theme theme) { _theme = theme; }

        public Label Text(string text) { return new Label { Text = text, UseMnemonic = false, AutoSize = false }; }

        public Label Note(string text) { Label made = Text(text); made.ForeColor = _theme.Faint; return made; }

        public Label Heading(string text) { Label made = Text(text); Look.Of(made).Bold = true; return made; }

        public TextBox Box(string text = "")
        {
            TextBox box = new TextBox { Text = text };
            _theme.Apply(box);
            return box;
        }

        public TextBox Secret()
        {
            TextBox box = Box();
            box.UseSystemPasswordChar = true;
            return box;
        }

        /// <summary>A box for several lines, one thing on each.</summary>
        public TextBox Lines(IEnumerable<string> lines, int height)
        {
            TextBox box = Box(string.Join("\r\n", lines));
            box.Multiline = true;
            box.AcceptsReturn = true;
            box.WordWrap = false;
            Look.Of(box).Height = height;
            // A scroll bar only once there is more than fits.
            Action scroll = delegate
            {
                ScrollBars wanted = box.Lines.Length * box.Font.Height > box.ClientSize.Height ? ScrollBars.Vertical : ScrollBars.None;
                if (box.ScrollBars != wanted) box.ScrollBars = wanted;
            };
            // Put off, because a box can't be given a scroll bar while it is being made or laid out.
            EventHandler later = delegate
            {
                Ui.Guard(delegate { if (box.IsHandleCreated) box.BeginInvoke((Action)delegate { Ui.Guard(scroll); }); });
            };
            box.TextChanged += later;
            box.SizeChanged += later;
            box.HandleCreated += later;
            Ui.Native(box, _theme.Dark ? "DarkMode_Explorer" : "Explorer");
            return box;
        }

        public static List<string> LinesOf(TextBox box)
        {
            List<string> lines = new List<string>();
            foreach (string line in box.Text.Split('\n'))
                if (line.Trim() != "") lines.Add(line.Trim());
            return lines;
        }

        /// <summary>Read, not typed in. A disabled box can hardly be seen in a dark window.</summary>
        public void Fixed(TextBox box)
        {
            box.ReadOnly = true;
            box.TabStop = false;
            box.BackColor = _theme.Back;
        }

        public ComboBox Choice(IEnumerable<string> choices, int selected)
        {
            ComboBox box = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList };
            foreach (string choice in choices) box.Items.Add(choice);
            box.SelectedIndex = selected < box.Items.Count ? selected : -1;
            _theme.Apply(box);
            return box;
        }

        public ThemedCheckBox Tick(string text, bool ticked)
        {
            return new ThemedCheckBox(_theme, text) { Checked = ticked };
        }

        public ThemedButton Button(string text, Action press)
        {
            ThemedButton button = new ThemedButton(_theme, text);
            button.Click += delegate { Ui.Guard(press); };
            return button;
        }

        /// <summary>A list with a header, with one row chosen at a time.</summary>
        public ListView List(params string[] columns)
        {
            ListView list = new QuietList(_theme)
            {
                View = View.Details, FullRowSelect = true, MultiSelect = false, HideSelection = false,
                HeaderStyle = ColumnHeaderStyle.Nonclickable,
            };
            foreach (string column in columns) list.Columns.Add(column);
            _theme.Apply(list);
            Ui.Native(list, _theme.Dark ? "DarkMode_Explorer" : "Explorer");
            return list;
        }

        /// <summary>A line between two parts of a window.</summary>
        public Panel Line(DockStyle side)
        {
            return new Panel { Dock = side, BackColor = _theme.Line, Width = 1, Height = 1 };
        }
    }
}
