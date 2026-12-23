using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace PdmLite
{
    /// <summary>Colours that follow SOLIDWORKS, which has light and dark interfaces.</summary>
    public class Theme
    {
        public readonly bool Dark;
        /// <summary>
        /// Text carries what there is to know. Faint is for side notes and still 7:1 against the background, and Disabled
        /// is 4.5:1. render.ps1 works them out.
        /// </summary>
        public readonly Color Back, Text, Faint, Disabled, Line, Edge, Field, Hover, Selected, SelectedText, Accent, Warning;

        public Theme(bool dark)
        {
            Dark = dark;
            Back = dark ? Color.FromArgb(45, 47, 50) : Color.White;
            Text = dark ? Color.FromArgb(245, 245, 245) : Color.FromArgb(20, 20, 20);
            Faint = dark ? Color.FromArgb(195, 200, 205) : Color.FromArgb(72, 77, 82);
            Disabled = dark ? Color.FromArgb(160, 165, 170) : Color.FromArgb(105, 110, 115);
            Line = dark ? Color.FromArgb(75, 78, 82) : Color.FromArgb(215, 218, 222);
            Edge = dark ? Color.FromArgb(125, 130, 136) : Color.FromArgb(140, 146, 152);
            Field = dark ? Color.FromArgb(32, 34, 36) : Color.White;
            Hover = dark ? Color.FromArgb(62, 72, 84) : Color.FromArgb(225, 238, 250);
            Selected = dark ? Color.FromArgb(38, 79, 120) : Color.FromArgb(204, 228, 247);
            SelectedText = dark ? Color.White : Color.FromArgb(20, 20, 20);
            Accent = dark ? Color.FromArgb(105, 175, 240) : Color.FromArgb(0, 95, 184);
            Warning = dark ? Color.FromArgb(255, 190, 100) : Color.FromArgb(138, 66, 0);
        }

        [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr w, IntPtr l);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
        static extern int SetWindowTheme(IntPtr window, string app, string id);

        /// <summary>Gives a list the look of File Explorer, with a header that fits the theme.</summary>
        public void Apply(ListView list)
        {
            list.BackColor = Back;
            list.ForeColor = Text;
            list.BorderStyle = BorderStyle.None;
            if (list.IsHandleCreated) SetWindowTheme(list.Handle, Dark ? "DarkMode_Explorer" : "Explorer", null);
            else list.HandleCreated += delegate { Ui.Guard(delegate { SetWindowTheme(list.Handle, Dark ? "DarkMode_Explorer" : "Explorer", null); }); };
            // The last column takes what is left, so the header has no empty end.
            bool sizing = false;
            EventHandler fill = delegate
            {
                Ui.Guard(delegate
                {
                    if (sizing || list.Columns.Count == 0) return;
                    sizing = true;
                    int others = 0;
                    for (int i = 0; i < list.Columns.Count - 1; i++) others += list.Columns[i].Width;
                    ColumnHeader last = list.Columns[list.Columns.Count - 1];
                    if (last.Tag == null) last.Tag = last.Width;
                    last.Width = Math.Max((int)last.Tag, list.ClientSize.Width - others);
                    sizing = false;
                });
            };
            list.SizeChanged += fill;
            list.HandleCreated += fill;
            list.ColumnWidthChanged += delegate(object sender, ColumnWidthChangedEventArgs e)
            {
                Ui.Guard(delegate
                {
                    if (e.ColumnIndex < list.Columns.Count - 1) fill(sender, e);
                });
            };
            list.OwnerDraw = true;
            // Drawn here: Windows would draw the selected row with black text in a dark list.
            list.DrawItem += delegate(object sender, DrawListViewItemEventArgs e)
            {
                Ui.Guard(delegate
                {
                    using (Brush back = new SolidBrush(e.Item.Selected ? Selected : Back)) e.Graphics.FillRectangle(back, e.Bounds);
                });
            };
            list.DrawSubItem += delegate(object sender, DrawListViewSubItemEventArgs e)
            {
                Ui.Guard(delegate
                {
                    Rectangle room = e.ColumnIndex == 0 ? new Rectangle(e.Bounds.X, e.Bounds.Y, list.Columns[0].Width, e.Bounds.Height) : e.Bounds;
                    if (e.ColumnIndex == 0 && list.SmallImageList != null)
                    {
                        int x = room.X + e.Item.IndentCount * list.SmallImageList.ImageSize.Width;
                        if (list.StateImageList != null)
                        {
                            Size box = list.StateImageList.ImageSize;
                            // With check boxes, the two images are the empty and the ticked box.
                            int state = list.CheckBoxes ? (e.Item.Checked ? 1 : 0) : e.Item.StateImageIndex > 0 ? e.Item.StateImageIndex : -1;
                            if (state >= 0) list.StateImageList.Draw(e.Graphics, x, room.Y + (room.Height - box.Height) / 2, state);
                            x += box.Width;
                        }
                        Size icon = list.SmallImageList.ImageSize;
                        if (e.Item.ImageKey != "" && list.SmallImageList.Images.ContainsKey(e.Item.ImageKey))
                            e.Graphics.DrawImage(list.SmallImageList.Images[e.Item.ImageKey], x + 3, room.Y + (room.Height - icon.Height) / 2, icon.Width, icon.Height);
                        room = Rectangle.FromLTRB(x + icon.Width + 3, room.Top, room.Right, room.Bottom);
                    }
                    TextRenderer.DrawText(e.Graphics, e.SubItem.Text, list.Font, Rectangle.Inflate(room, -3, 0),
                        e.Item.Selected && e.Item.ForeColor == list.ForeColor ? SelectedText : e.Item.ForeColor,
                        TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
                });
            };
            list.DrawColumnHeader += delegate(object sender, DrawListViewColumnHeaderEventArgs e)
            {
                Ui.Guard(delegate
                {
                    using (Brush back = new SolidBrush(Back)) e.Graphics.FillRectangle(back, e.Bounds);
                    using (Pen line = new Pen(Line))
                    {
                        e.Graphics.DrawLine(line, e.Bounds.Left, e.Bounds.Bottom - 1, e.Bounds.Right, e.Bounds.Bottom - 1);
                        e.Graphics.DrawLine(line, e.Bounds.Right - 1, e.Bounds.Top + 4, e.Bounds.Right - 1, e.Bounds.Bottom - 5);
                    }
                    TextRenderer.DrawText(e.Graphics, e.Header.Text, list.Font, Rectangle.Inflate(e.Bounds, -5, 0), Faint,
                        TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis);
                });
            };
        }

        public void Apply(ToolStrip strip)
        {
            strip.Renderer = new Renderer(this);
            strip.BackColor = Back;
            strip.ForeColor = Text;
        }

        /// <summary>For a text box, which would otherwise stay white.</summary>
        public void Apply(TextBox box)
        {
            box.BackColor = Field;
            box.ForeColor = Text;
            box.BorderStyle = BorderStyle.FixedSingle;
            // Room beside the text, which would otherwise touch the border. Windows forgets it with each new font.
            EventHandler room = delegate
            {
                if (!box.IsHandleCreated) return;
                int margin = Math.Max(4, box.Font.Height / 3);
                SendMessage(box.Handle, 0xD3, (IntPtr)3, (IntPtr)(margin | margin << 16));
            };
            box.HandleCreated += delegate { Ui.Guard(delegate { room(box, EventArgs.Empty); }); };
            box.FontChanged += delegate { Ui.Guard(delegate { room(box, EventArgs.Empty); }); };
            room(box, EventArgs.Empty);
        }

        public void Apply(ComboBox box)
        {
            box.BackColor = Field;
            box.ForeColor = Text;
            box.FlatStyle = Dark ? FlatStyle.Flat : FlatStyle.Standard;
            if (Dark) Ui.Native(box, "DarkMode_CFD");
        }

        class Renderer : ToolStripProfessionalRenderer
        {
            readonly Theme _theme;

            public Renderer(Theme theme) : base(new Colours(theme))
            {
                _theme = theme;
                RoundedEdges = false;
            }

            // Windows' own grey for what can't be chosen can hardly be seen on a dark background.
            protected override void OnRenderItemText(ToolStripItemTextRenderEventArgs e)
            {
                if (e.Item.Enabled) { e.TextColor = _theme.Text; base.OnRenderItemText(e); return; }
                TextRenderer.DrawText(e.Graphics, e.Text, e.TextFont, e.TextRectangle, _theme.Disabled, e.TextFormat);
            }

            protected override void OnRenderItemImage(ToolStripItemImageRenderEventArgs e)
            {
                if (e.Item.Enabled || e.Image == null) { base.OnRenderItemImage(e); return; }
                ColorMatrix grey = new ColorMatrix(new[]
                {
                    new[] { .3f, .3f, .3f, 0f, 0f }, new[] { .59f, .59f, .59f, 0f, 0f }, new[] { .11f, .11f, .11f, 0f, 0f },
                    new[] { 0f, 0f, 0f, .7f, 0f }, new[] { 0f, 0f, 0f, 0f, 1f },
                });
                using (ImageAttributes faded = new ImageAttributes())
                {
                    faded.SetColorMatrix(grey);
                    e.Graphics.DrawImage(e.Image, e.ImageRectangle, 0, 0, e.Image.Width, e.Image.Height, GraphicsUnit.Pixel, faded);
                }
            }

            protected override void OnRenderArrow(ToolStripArrowRenderEventArgs e)
            {
                e.ArrowColor = e.Item == null || e.Item.Enabled ? _theme.Text : _theme.Disabled;
                base.OnRenderArrow(e);
            }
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
        public ImageList List { get; private set; }

        public FileIcons(int size) { List = Sized(size); }

        static ImageList Sized(int size) { return new ImageList { ImageSize = new Size(size, size), ColorDepth = ColorDepth.Depth32Bit }; }

        /// <summary>Gives the list icons of another size, for another scale. Its rows ask for theirs again.</summary>
        public void Give(ListView list, int size)
        {
            ImageList old = List;
            // A new one, because changing the size of one that a list is using can leave it taking no more pictures.
            if (old.ImageSize.Width != size) List = Sized(size);
            list.SmallImageList = List;
            if (old != List) old.Dispose();
        }

        public string For(string kind, string badge)
        {
            string key = kind + "/" + badge;
            // Windows now and then refuses a picture for no reason that could be found. It is asked twice, and a row without
            // a picture is better than no list.
            for (int attempt = 0; attempt < 2 && !List.Images.ContainsKey(key); attempt++)
                try { List.Images.Add(key, Icons.FileIcon(kind, badge, List.ImageSize.Width)); }
                catch (InvalidOperationException) { }
            return key;
        }
    }
}
