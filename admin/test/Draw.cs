// Draws the pages and dialogs of PDM Admin to pictures, in both themes and at several scales.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Windows.Forms;

namespace PdmLite.Test
{
    static partial class Program
    {
        static string _out;

        static void DrawAll(string folder, float[] scales)
        {
            _out = folder;
            Directory.CreateDirectory(_out);
            foreach (bool dark in new[] { true, false })
                foreach (float scale in scales)
                {
                    Contrast(new Theme(dark));
                    Draw(dark, scale);
                }
        }

        static double Light(Color c)
        {
            Func<int, double> part = delegate(int v) { double x = v / 255.0; return x <= 0.04045 ? x / 12.92 : Math.Pow((x + 0.055) / 1.055, 2.4); };
            return 0.2126 * part(c.R) + 0.7152 * part(c.G) + 0.0722 * part(c.B);
        }

        static void Contrast(Theme theme)
        {
            Action<string, Color, Color, double> need = delegate(string what, Color fore, Color back, double least)
            {
                double a = Light(fore), b = Light(back), ratio = (Math.Max(a, b) + 0.05) / (Math.Min(a, b) + 0.05);
                if (ratio < least) Wrong(theme.Dark ? "dark" : "light", what + " has " + ratio.ToString("0.0") + ":1, at least " + least);
            };
            need("text", theme.Text, theme.Back, 7);
            need("side notes", theme.Faint, theme.Back, 7);
            need("warnings", theme.Warning, theme.Back, 7);
            need("disabled", theme.Disabled, theme.Back, 4.5);
            need("selected row", theme.SelectedText, theme.Selected, 7);
            need("typed text", theme.Text, theme.Field, 7);
        }

        static void Picture(Form form, string name)
        {
            Pump(250);
            Save(form, Path.Combine(_out, name + ".png"));
            Room(form, name);
        }

        static void Draw(bool dark, float scale)
        {
            string tail = "-" + (dark ? "dark" : "light") + "-" + (int)(scale * 100);
            FakeServer server = new FakeServer();
            AdminWindow window = Open(server, dark, scale);
            string next = "";
            window.ShowForm = delegate(PdmForm form)
            {
                form.ShowInTaskbar = false;
                form.Prepare(scale, Away);
                form.Show();
                Picture(form, next + tail);
                form.Hide();
                return DialogResult.Cancel;
            };

            window.Open("Users");
            Picture(window, "users" + tail);
            // Further down, where the groups, password and computers are.
            Scroller details = Seen<Scroller>(window).Last(s => s.Content.Controls.Count > 0);
            details.AutoScrollPosition = new Point(0, 100000);
            Picture(window, "users-further-down" + tail);
            next = "password";
            Press(window, "Set a new password...");
            next = "confirm";
            Press(window, "Sign out");
            Press(window, "New user");
            Picture(window, "users-new" + tail);

            window.Open("Groups");
            Pick(window, "Checkers");
            Picture(window, "groups" + tail);

            MorePictures(window, server, tail, delegate(string name) { next = name; });
            Close(window);

            foreach (string state in new[] { "not-administrator", "unreachable", "older" })
            {
                FakeServer refusing = new FakeServer();
                if (state == "not-administrator") refusing.IsAdmin = false;
                if (state == "older") refusing.Api = 1;
                if (state == "unreachable")
                    refusing.Fail = delegate { return new AdminError("the vault server at http://vault.example:7300 can't be reached"); };
                AdminWindow refused = Open(refusing, dark, scale);
                Picture(refused, state + tail);
                Close(refused);
            }
        }

        static void Press(Control from, string button)
        {
            ThemedButton found = Seen<ThemedButton>(from).FirstOrDefault(b => b.Text == button && b.Enabled);
            if (found == null) { Wrong("press", "there is no button " + button); return; }
            // PerformClick needs the window to be the active one, which these never are.
            typeof(Control).GetMethod("OnClick", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)
                .Invoke(found, new object[] { EventArgs.Empty });
            Pump();
        }

        /// <summary>Chooses the row that starts with these words in the list of the page on show.</summary>
        static void Pick(Control from, string first)
        {
            foreach (ListView list in Seen<ListView>(from))
                foreach (ListViewItem item in list.Items)
                    if (item.Text == first)
                    {
                        item.Selected = true;
                        Pump();
                        return;
                    }
            Wrong("pick", "there is no row " + first);
        }
    }
}
