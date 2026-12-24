using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;

namespace PdmLite
{
    /// <summary>Icons, drawn here so that they are sharp at every size and need no files.</summary>
    public static class Icons
    {
        /// <summary>In the order SOLIDWORKS gets them. The number of a command's icon is its place here.</summary>
        public static readonly string[] Commands =
        {
            "check-out", "check-in", "undo-check-out", "get-latest", "release", "new-revision", "minor-edit",
            "open", "show", "refresh", "settings", "retire", "vault", "rename"
        };

        static readonly Color Blue = Color.FromArgb(38, 120, 200), Green = Color.FromArgb(46, 150, 70),
            Orange = Color.FromArgb(222, 125, 20), Red = Color.FromArgb(205, 55, 50), Grey = Color.FromArgb(120, 130, 140);

        /// <summary>A button's icon. Drawn on a 16 by 16 grid, at any size.</summary>
        public static Bitmap Command(string name, int size) { return Draw(size, delegate(Graphics g) { DrawCommand(g, name); }); }

        /// <summary>A file's icon: its kind, with a badge for where it stands.</summary>
        public static Bitmap FileIcon(string kind, string badge, int size)
        {
            return Draw(size, delegate(Graphics g)
            {
                switch (kind)
                {
                    case "folder": Folder(g); break;
                    case "part": Cube(g, 1.5f, 1.5f, 12, Color.FromArgb(150, 165, 180)); break;
                    case "assembly":
                        Cube(g, 5.5f, 0.5f, 8.5f, Color.FromArgb(235, 190, 70));
                        Cube(g, 0.5f, 5.5f, 8.5f, Color.FromArgb(150, 165, 180));
                        break;
                    default: Sheet(g, kind == "drawing" ? Blue : Grey); break;
                }
                switch (badge)
                {
                    case "mine": Pencil(g, 6.2f, 16, 1.05f, Green); break;
                    case "other": Padlock(g, 8, 7, Red); break;
                    // Waiting for the next step, such as approval: nobody can check it out.
                    case "locked": Padlock(g, 8, 7, Blue); break;
                    case "changed": Dot(g, Orange); Text(g, "!"); break;
                    case "old": Dot(g, Orange); Arrow(g, Color.White, 12, 9.2f, 12, 14.6f, 1.3f); break;
                    case "new": Dot(g, Blue); Text(g, "+"); break;
                    case "released": Dot(g, Green); Tick(g, Color.White); break;
                    case "missing": Dot(g, Red); Text(g, "×"); break;
                }
            });
        }

        /// <summary>The small box that opens and closes a branch of the tree.</summary>
        public static Bitmap Branch(bool open, int size, Color color)
        {
            return Draw(size, delegate(Graphics g)
            {
                using (Pen pen = new Pen(color, 1.5f))
                    g.DrawLines(pen, open
                        ? new[] { new PointF(4, 6), new PointF(8, 10), new PointF(12, 6) }
                        : new[] { new PointF(6, 4), new PointF(10, 8), new PointF(6, 12) });
            });
        }

        /// <summary>An empty and a ticked box, for lists, at any scale and in either theme.</summary>
        public static System.Windows.Forms.ImageList CheckBoxes(int size, Theme theme)
        {
            System.Windows.Forms.ImageList list = new System.Windows.Forms.ImageList { ImageSize = new Size(size, size), ColorDepth = System.Windows.Forms.ColorDepth.Depth32Bit };
            foreach (bool ticked in new[] { false, true }) list.Images.Add(CheckBox(size, ticked, theme));
            return list;
        }

        public static Bitmap CheckBox(int size, bool ticked, Theme theme)
        {
            return Draw(size, delegate(Graphics g)
            {
                using (Brush back = new SolidBrush(ticked ? theme.Accent : theme.Field)) g.FillRectangle(back, 2, 2, 12, 12);
                using (Pen edge = new Pen(ticked ? theme.Accent : theme.Edge, 1.2f)) g.DrawRectangle(edge, 2, 2, 12, 12);
                if (ticked)
                    using (Pen mark = new Pen(theme.Dark ? Color.FromArgb(20, 20, 20) : Color.White, 2))
                        g.DrawLines(mark, new[] { new PointF(4.5f, 8), new PointF(7, 10.8f), new PointF(11.8f, 5.2f) });
            });
        }

        /// <summary>Writes the icons as SOLIDWORKS wants them: one file for each size.</summary>
        public static string[] Save(string folder, string name, string[] icons, int[] sizes)
        {
            Directory.CreateDirectory(folder);
            List<string> paths = new List<string>();
            foreach (int size in sizes)
            {
                string path = Path.Combine(folder, name + "-" + size + ".png");
                using (Bitmap strip = new Bitmap(size * icons.Length, size, PixelFormat.Format32bppArgb))
                {
                    using (Graphics g = Graphics.FromImage(strip))
                        for (int i = 0; i < icons.Length; i++)
                            using (Bitmap icon = Command(icons[i], size)) g.DrawImage(icon, i * size, 0, size, size);
                    strip.Save(path, ImageFormat.Png);
                }
                paths.Add(path);
            }
            return paths.ToArray();
        }

        static Bitmap Draw(int size, Action<Graphics> draw)
        {
            Bitmap icon = new Bitmap(size, size, PixelFormat.Format32bppArgb);
            using (Graphics g = Graphics.FromImage(icon))
            {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                g.ScaleTransform(size / 16f, size / 16f);
                draw(g);
            }
            return icon;
        }

        static void DrawCommand(Graphics g, string name)
        {
            switch (name)
            {
                case "check-out": Sheet(g, Grey); Pencil(g, 6, 15, 1, Green); break;
                case "check-in": Tray(g); Arrow(g, Blue, 8, 1, 8, 10, 2.2f); break;
                case "get-latest": Sheet(g, Grey); Arrow(g, Green, 10.5f, 5, 10.5f, 15, 2.4f); break;
                case "undo-check-out":
                    using (Pen pen = new Pen(Orange, 2.2f)) g.DrawArc(pen, 3.5f, 4, 9, 9, -120, 235);
                    Triangle(g, Orange, new PointF(1.2f, 5.6f), new PointF(8, 1), new PointF(7.6f, 8));
                    break;
                case "release": Stamp(g, Green); Tick2(g); break;
                case "new-revision": Sheet(g, Grey); Plus(g, Blue, 11, 11); break;
                case "minor-edit": Pencil(g, 2, 14.5f, 1.5f, Orange); break;
                case "retire":
                    using (Pen pen = new Pen(Red, 2)) { g.DrawEllipse(pen, 2, 2, 12, 12); g.DrawLine(pen, 4, 12, 12, 4); }
                    break;
                case "open": Folder(g); Arrow(g, Blue, 8, 14.6f, 8, 6, 2.2f); break;
                case "show": Folder(g); break;
                case "refresh":
                    using (Pen pen = new Pen(Blue, 2)) { g.DrawArc(pen, 3, 3, 10, 10, 200, 130); g.DrawArc(pen, 3, 3, 10, 10, 20, 130); }
                    Triangle(g, Blue, new PointF(9.6f, 6.4f), new PointF(15, 6.4f), new PointF(14, 1.4f));
                    Triangle(g, Blue, new PointF(6.4f, 9.6f), new PointF(1, 9.6f), new PointF(2, 14.6f));
                    break;
                case "settings":
                    using (Pen pen = new Pen(Grey, 2.4f))
                    {
                        for (int i = 0; i < 8; i++)
                        {
                            double a = i * Math.PI / 4;
                            g.DrawLine(pen, 8 + 4 * (float)Math.Cos(a), 8 + 4 * (float)Math.Sin(a), 8 + 7 * (float)Math.Cos(a), 8 + 7 * (float)Math.Sin(a));
                        }
                        g.DrawEllipse(pen, 4.2f, 4.2f, 7.6f, 7.6f);
                    }
                    break;
                case "rename":
                    using (Pen pen = new Pen(Grey, 1.5f)) g.DrawRectangle(pen, 1, 4.5f, 14, 7);
                    using (Pen pen = new Pen(Blue, 1.6f))
                    {
                        g.DrawLine(pen, 10, 1.8f, 10, 14.2f); g.DrawLine(pen, 7.8f, 1.8f, 12.2f, 1.8f); g.DrawLine(pen, 7.8f, 14.2f, 12.2f, 14.2f);
                        g.DrawLine(pen, 3.5f, 8, 7.5f, 8);
                    }
                    break;
                case "vault":
                    using (GraphicsPath box = Rounded(1, 1.5f, 14, 12, 2)) using (Brush fill = new SolidBrush(Blue)) g.FillPath(fill, box);
                    using (Pen pen = new Pen(Color.White, 1.5f))
                    {
                        g.DrawEllipse(pen, 5, 4.5f, 6, 6);
                        g.DrawLine(pen, 8, 5, 8, 10); g.DrawLine(pen, 5.5f, 7.5f, 10.5f, 7.5f);
                    }
                    using (Brush feet = new SolidBrush(Blue)) { g.FillRectangle(feet, 2.5f, 13, 2.5f, 2); g.FillRectangle(feet, 11, 13, 2.5f, 2); }
                    break;
            }
        }

        static void Sheet(Graphics g, Color line)
        {
            PointF[] outline = { new PointF(2.5f, 1), new PointF(9, 1), new PointF(12.5f, 4.5f), new PointF(12.5f, 15), new PointF(2.5f, 15) };
            g.FillPolygon(Brushes.White, outline);
            using (Pen pen = new Pen(line, 1.2f))
            {
                g.DrawPolygon(pen, outline);
                g.DrawLines(pen, new[] { new PointF(9, 1), new PointF(9, 4.5f), new PointF(12.5f, 4.5f) });
                g.DrawLine(pen, 4.5f, 7, 10.5f, 7); g.DrawLine(pen, 4.5f, 9.5f, 9, 9.5f);
            }
        }

        static void Folder(Graphics g)
        {
            using (Brush back = new SolidBrush(Color.FromArgb(225, 165, 50)))
            {
                g.FillRectangle(back, 1, 2.5f, 6, 3);
                g.FillRectangle(back, 1, 4, 14, 9);
            }
            using (Brush front = new SolidBrush(Color.FromArgb(250, 205, 95))) g.FillRectangle(front, 1, 6, 14, 7.5f);
        }

        static void Tray(Graphics g)
        {
            using (Pen pen = new Pen(Grey, 2))
                g.DrawLines(pen, new[] { new PointF(2, 9), new PointF(2, 14), new PointF(14, 14), new PointF(14, 9) });
        }

        static void Stamp(Graphics g, Color color) { using (Brush b = new SolidBrush(color)) g.FillEllipse(b, 1, 1, 14, 14); }

        static void Tick2(Graphics g)
        {
            using (Pen pen = new Pen(Color.White, 2.2f))
                g.DrawLines(pen, new[] { new PointF(4.3f, 8.3f), new PointF(7, 11), new PointF(11.8f, 5.3f) });
        }

        static void Plus(Graphics g, Color color, float x, float y)
        {
            using (Brush b = new SolidBrush(color)) g.FillEllipse(b, x - 4.5f, y - 4.5f, 9, 9);
            using (Pen pen = new Pen(Color.White, 1.6f)) { g.DrawLine(pen, x - 2.6f, y, x + 2.6f, y); g.DrawLine(pen, x, y - 2.6f, x, y + 2.6f); }
        }

        static void Pencil(Graphics g, float x, float y, float scale, Color color)
        {
            GraphicsState state = g.Save();
            g.TranslateTransform(x, y);
            g.RotateTransform(-45);
            g.ScaleTransform(scale, scale);
            Triangle(g, Color.FromArgb(90, 75, 60), new PointF(0, 0), new PointF(2.6f, -1.6f), new PointF(2.6f, 1.6f));
            using (Brush b = new SolidBrush(color)) g.FillRectangle(b, 2.6f, -1.6f, 8, 3.2f);
            g.Restore(state);
        }

        static void Arrow(Graphics g, Color color, float x1, float y1, float x2, float y2, float width)
        {
            float down = y2 > y1 ? 1 : -1, head = width * 1.9f;
            using (Pen pen = new Pen(color, width)) g.DrawLine(pen, x1, y1, x2, y2 - down * head * 0.8f);
            Triangle(g, color, new PointF(x2 - head, y2 - down * head), new PointF(x2 + head, y2 - down * head), new PointF(x2, y2));
        }

        static void Triangle(Graphics g, Color color, params PointF[] points)
        {
            using (Brush b = new SolidBrush(color)) g.FillPolygon(b, points);
        }

        static void Cube(Graphics g, float x, float y, float size, Color color)
        {
            float half = size / 2, quarter = size / 4;
            PointF top = new PointF(x + half, y), left = new PointF(x, y + quarter), right = new PointF(x + size, y + quarter),
                middle = new PointF(x + half, y + half), bottom = new PointF(x + half, y + size),
                lowLeft = new PointF(x, y + size - quarter), lowRight = new PointF(x + size, y + size - quarter);
            Triangle(g, ControlPaintLight(color, 0.45f), top, right, middle, left);
            Triangle(g, color, left, middle, bottom, lowLeft);
            Triangle(g, ControlPaintLight(color, -0.25f), right, middle, bottom, lowRight);
        }

        static Color ControlPaintLight(Color c, float amount)
        {
            float target = amount > 0 ? 255 : 0, a = Math.Abs(amount);
            return Color.FromArgb((int)(c.R + (target - c.R) * a), (int)(c.G + (target - c.G) * a), (int)(c.B + (target - c.B) * a));
        }

        static void Dot(Graphics g, Color color) { using (Brush b = new SolidBrush(color)) g.FillEllipse(b, 8, 8, 8, 8); }

        static void Tick(Graphics g, Color color)
        {
            using (Pen pen = new Pen(color, 1.4f))
                g.DrawLines(pen, new[] { new PointF(9.8f, 12.1f), new PointF(11.4f, 13.7f), new PointF(14.2f, 10.4f) });
        }

        static void Text(Graphics g, string text)
        {
            using (Font font = new Font("Segoe UI", 8, FontStyle.Bold, GraphicsUnit.Pixel))
            using (StringFormat centre = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
                g.DrawString(text, font, Brushes.White, new RectangleF(6, 6.4f, 12, 11), centre);
        }

        static void Padlock(Graphics g, float x, float y, Color color)
        {
            using (Pen pen = new Pen(color, 1.4f)) g.DrawArc(pen, x + 1.8f, y + 0.8f, 4.4f, 6, 180, 180);
            using (Brush b = new SolidBrush(color)) g.FillRectangle(b, x + 0.5f, y + 3.8f, 7, 5);
        }

        static GraphicsPath Rounded(float x, float y, float w, float h, float r)
        {
            GraphicsPath path = new GraphicsPath();
            path.AddArc(x, y, 2 * r, 2 * r, 180, 90); path.AddArc(x + w - 2 * r, y, 2 * r, 2 * r, 270, 90);
            path.AddArc(x + w - 2 * r, y + h - 2 * r, 2 * r, 2 * r, 0, 90); path.AddArc(x, y + h - 2 * r, 2 * r, 2 * r, 90, 90);
            path.CloseFigure();
            return path;
        }
    }
}
