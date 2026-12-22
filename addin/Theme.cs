using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>Colours that follow SOLIDWORKS, which has light and dark interfaces.</summary>
    public class Theme
    {
        public readonly bool Dark;
        public readonly Color Back, Text, Faint, Line, Warning;

        public Theme(bool dark)
        {
            Dark = dark;
            Back = dark ? Color.FromArgb(45, 47, 50) : Color.White;
            Text = dark ? Color.FromArgb(235, 235, 235) : Color.FromArgb(30, 30, 30);
            Faint = dark ? Color.FromArgb(165, 170, 175) : Color.FromArgb(105, 110, 115);
            Line = dark ? Color.FromArgb(75, 78, 82) : Color.FromArgb(215, 218, 222);
            Warning = dark ? Color.FromArgb(245, 175, 85) : Color.FromArgb(175, 90, 0);
        }

        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
        static extern int SetWindowTheme(IntPtr window, string app, string id);

        /// <summary>Gives a list the look of File Explorer, with a header that fits the theme.</summary>
        public void Apply(ListView list)
        {
            list.BackColor = Back;
            list.ForeColor = Text;
            list.BorderStyle = BorderStyle.None;
            if (list.IsHandleCreated) SetWindowTheme(list.Handle, Dark ? "DarkMode_Explorer" : "Explorer", null);
            else list.HandleCreated += delegate { SetWindowTheme(list.Handle, Dark ? "DarkMode_Explorer" : "Explorer", null); };
            // The last column takes what is left, so the header has no empty end.
            bool sizing = false;
            EventHandler fill = delegate
            {
                if (sizing || list.Columns.Count == 0) return;
                sizing = true;
                int others = 0;
                for (int i = 0; i < list.Columns.Count - 1; i++) others += list.Columns[i].Width;
                ColumnHeader last = list.Columns[list.Columns.Count - 1];
                if (last.Tag == null) last.Tag = last.Width;
                last.Width = Math.Max((int)last.Tag, list.ClientSize.Width - others);
                sizing = false;
            };
            list.SizeChanged += fill;
            list.HandleCreated += fill;
            list.ColumnWidthChanged += delegate(object sender, ColumnWidthChangedEventArgs e)
            {
                if (e.ColumnIndex < list.Columns.Count - 1) fill(sender, e);
            };
            if (!Dark) return;
            list.OwnerDraw = true;
            // Windows would draw the selected row with black text here.
            list.DrawItem += delegate(object sender, DrawListViewItemEventArgs e)
            {
                using (Brush back = new SolidBrush(e.Item.Selected ? Color.FromArgb(38, 79, 120) : Back)) e.Graphics.FillRectangle(back, e.Bounds);
            };
            list.DrawSubItem += delegate(object sender, DrawListViewSubItemEventArgs e)
            {
                Rectangle room = e.ColumnIndex == 0 ? new Rectangle(e.Bounds.X, e.Bounds.Y, list.Columns[0].Width, e.Bounds.Height) : e.Bounds;
                if (e.ColumnIndex == 0 && list.SmallImageList != null)
                {
                    int x = room.X + e.Item.IndentCount * list.SmallImageList.ImageSize.Width;
                    if (list.StateImageList != null)
                    {
                        Size box = list.StateImageList.ImageSize;
                        if (e.Item.StateImageIndex > 0) list.StateImageList.Draw(e.Graphics, x, room.Y + (room.Height - box.Height) / 2, e.Item.StateImageIndex);
                        x += box.Width;
                    }
                    Size icon = list.SmallImageList.ImageSize;
                    if (e.Item.ImageKey != "")
                        e.Graphics.DrawImage(list.SmallImageList.Images[e.Item.ImageKey], x + 3, room.Y + (room.Height - icon.Height) / 2, icon.Width, icon.Height);
                    room = Rectangle.FromLTRB(x + icon.Width + 3, room.Top, room.Right, room.Bottom);
                }
                TextRenderer.DrawText(e.Graphics, e.SubItem.Text, list.Font, Rectangle.Inflate(room, -3, 0), e.Item.ForeColor,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            };
            list.DrawColumnHeader += delegate(object sender, DrawListViewColumnHeaderEventArgs e)
            {
                using (Brush back = new SolidBrush(Back)) e.Graphics.FillRectangle(back, e.Bounds);
                using (Pen line = new Pen(Line))
                {
                    e.Graphics.DrawLine(line, e.Bounds.Left, e.Bounds.Bottom - 1, e.Bounds.Right, e.Bounds.Bottom - 1);
                    e.Graphics.DrawLine(line, e.Bounds.Right - 1, e.Bounds.Top + 4, e.Bounds.Right - 1, e.Bounds.Bottom - 5);
                }
                TextRenderer.DrawText(e.Graphics, e.Header.Text, list.Font, Rectangle.Inflate(e.Bounds, -5, 0), Faint,
                    TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis);
            };
        }

        public void Apply(ToolStrip strip)
        {
            strip.Renderer = new ToolStripProfessionalRenderer(new Colours(this)) { RoundedEdges = false };
            strip.BackColor = Back;
            strip.ForeColor = Text;
        }

        class Colours : ProfessionalColorTable
        {
            readonly Theme _theme;
            readonly Color _hover;

            public Colours(Theme theme)
            {
                _theme = theme;
                UseSystemColors = false;
                _hover = theme.Dark ? Color.FromArgb(70, 85, 100) : Color.FromArgb(215, 232, 248);
            }

            public override Color ToolStripGradientBegin { get { return _theme.Back; } }
            public override Color ToolStripGradientMiddle { get { return _theme.Back; } }
            public override Color ToolStripGradientEnd { get { return _theme.Back; } }
            public override Color ToolStripBorder { get { return _theme.Line; } }
            public override Color ToolStripDropDownBackground { get { return _theme.Back; } }
            public override Color ImageMarginGradientBegin { get { return _theme.Back; } }
            public override Color ImageMarginGradientMiddle { get { return _theme.Back; } }
            public override Color ImageMarginGradientEnd { get { return _theme.Back; } }
            public override Color MenuBorder { get { return _theme.Line; } }
            public override Color MenuItemBorder { get { return _hover; } }
            public override Color MenuItemSelected { get { return _hover; } }
            public override Color ButtonSelectedHighlight { get { return _hover; } }
            public override Color ButtonSelectedGradientBegin { get { return _hover; } }
            public override Color ButtonSelectedGradientMiddle { get { return _hover; } }
            public override Color ButtonSelectedGradientEnd { get { return _hover; } }
            public override Color ButtonSelectedBorder { get { return _hover; } }
            public override Color ButtonPressedGradientBegin { get { return _hover; } }
            public override Color ButtonPressedGradientMiddle { get { return _hover; } }
            public override Color ButtonPressedGradientEnd { get { return _hover; } }
            public override Color SeparatorDark { get { return _theme.Line; } }
            public override Color SeparatorLight { get { return _theme.Back; } }
        }
    }

    /// <summary>File icons for lists, made when they are first needed.</summary>
    public class FileIcons
    {
        public readonly ImageList List;

        public FileIcons(int size) { List = new ImageList { ImageSize = new Size(size, size), ColorDepth = ColorDepth.Depth32Bit }; }

        public string For(string kind, string badge)
        {
            string key = kind + "/" + badge;
            if (!List.Images.ContainsKey(key)) List.Images.Add(key, Icons.FileIcon(kind, badge, List.ImageSize.Width));
            return key;
        }
    }
}
