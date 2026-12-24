// PdmLite.Admin.exe: the one place to sign in. It sits by the clock from the time Windows starts, and what
// is signed in here serves File Explorer, the right-click menu and SOLIDWORKS. It also holds PDM Admin.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Win32;

namespace PdmLite
{
    class Tray : ApplicationContext
    {
        const string Start = @"Software\Microsoft\Windows\CurrentVersion\Run";
        readonly string _folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        readonly Helper _helper;
        readonly AccountWindows _account;
        readonly OwnAccord _ownAccord = new OwnAccord(Path.ChangeExtension(Helper.SettingsFile, "asked"));
        readonly NotifyIcon _icon = new NotifyIcon();
        readonly ContextMenuStrip _menu = new ContextMenuStrip();
        readonly Control _ui = new Control();
        readonly System.Windows.Forms.Timer _poll = new System.Windows.Forms.Timer { Interval = 5000 };
        Session _session = new Session();
        AdminWindow _admin;
        DateTime _written;
        bool _asking, _leaving, _busy;
        string _answered;

        public Tray()
        {
            _helper = new Helper(Path.Combine(_folder, "pdm-helper.exe"));
            _account = new AccountWindows(_helper, delegate { return Ui.WindowsIsDark; });
            IntPtr made = _ui.Handle;
            GC.KeepAlive(made);
            _icon.ContextMenuStrip = _menu;
            _icon.DoubleClick += delegate { Ui.Guard(delegate { if (_session.SignedIn) OpenVault(); else SignIn(); }); };
            _menu.Opening += delegate { Ui.Guard(Fill); };
            Show(_session);
            _icon.Visible = true;
            // Often enough to follow sign-ins made elsewhere at once, and the server only now and then.
            int ticks = 0;
            _poll.Interval = 1000;
            _poll.Tick += delegate
            {
                Ui.Guard(delegate
                {
                    Notices();
                    DateTime written = File.GetLastWriteTimeUtc(Helper.SettingsFile);
                    if (written != _written || ++ticks >= 15)
                    {
                        _written = written;
                        ticks = 0;
                        Look();
                    }
                });
            };
            _poll.Start();
            Look();
        }

        /// <summary>
        /// What File Explorer's program has to say about files that were put into the vault folder, and what it
        /// asks before adding a lot of them. Both are files beside the settings.
        /// </summary>
        void Notices()
        {
            string tell = Path.ChangeExtension(Helper.SettingsFile, "tell.json");
            Answer said = ReadNotice(tell);
            if (said != null)
            {
                File.Delete(tell);
                string text = said.Text("text");
                // The most Windows shows.
                _icon.ShowBalloonTip(15000, "PDMLite", text.Length > 255 ? text.Substring(0, 252) + "..." : text, ToolTipIcon.Info);
            }
            if (_asking) return;
            Answer question = ReadNotice(Path.ChangeExtension(Helper.SettingsFile, "ask.json"));
            if (question == null || question.Text("id") == _answered) return;
            string id = question.Text("id");
            Ask(delegate
            {
                bool yes = new Dialogs().Confirm(question.Text("text"));
                _answered = id;
                File.WriteAllText(Path.ChangeExtension(Helper.SettingsFile, "answer.json"),
                    "{\"id\":" + long.Parse(id) + ",\"yes\":" + (yes ? "true" : "false") + "}");
            });
        }

        /// <summary>Nothing if there is no such file, or it can't be read just now.</summary>
        static Answer ReadNotice(string path)
        {
            try
            {
                if (!File.Exists(path)) return null;
                object read = new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.DeserializeObject(File.ReadAllText(path));
                return read is IDictionary<string, object> ? new Answer(read) : null;
            }
            catch (IOException) { return null; }
            catch (ArgumentException) { return null; }
        }

        /// <summary>Starts with Windows from now on.</summary>
        public static void StartWithWindows()
        {
            using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Start))
                key.SetValue("PDMLite.Admin", "\"" + Assembly.GetExecutingAssembly().Location + "\" --background");
        }

        /// <summary>Asked from another thread, by a second start of the program.</summary>
        public void Asked(string what)
        {
            _ui.BeginInvoke((Action)delegate
            {
                Ui.Guard(delegate
                {
                    if (what == "exit") Leave();
                    else if (what == "sign-in-by-itself") { if (_ownAccord.May(DateTime.UtcNow)) SignIn(); }
                    else if (what == "sign-in") SignIn();
                    // Starting it for the first time only asks for a sign-in that is missing.
                    else if (what == "start") { if (!_session.SignedIn) SignIn(); }
                    // From the Start menu, or a second start. Who is signed in may not be known yet.
                    else Look(delegate
                    {
                        if (!_session.SignedIn) SignIn();
                        else if (_session.Admin) Administer();
                        else OpenVault();
                    });
                });
            });
        }

        /// <summary>Finds out who is signed in, without making anything wait.</summary>
        /// <summary>How many exports wait for SOLIDWORKS, as last counted, and how many looks ago that was.</summary>
        int _waiting, _since = int.MaxValue / 2;

        void Look(Action then = null)
        {
            // Counting asks the vault more than the other looks do, so about once a minute.
            bool count = ++_since >= 12;
            if (count) _since = 0;
            ThreadPool.QueueUserWorkItem(delegate
            {
                Session found = null;
                try { found = Session.Read(_helper); }
                catch (VaultException) { }
                int waiting = -1;
                try { if (count) waiting = found != null && found.SignedIn && found.Reachable ? _helper.RunList("jobs").Count : 0; }
                catch (VaultException) { } // No right to do them, so none wait for this user.
                _ui.BeginInvoke((Action)delegate
                {
                    Ui.Guard(delegate
                    {
                        if (found != null && !found.Same(_session))
                        {
                            bool other = found.User != _session.User || found.SignedIn != _session.SignedIn;
                            Show(found);
                            if (other && _admin != null && !_admin.IsDisposed && _admin.Visible) Reload();
                        }
                        else if (found != null) _session = found;
                        if (waiting >= 0 && waiting != _waiting)
                        {
                            _waiting = waiting;
                            Say();
                        }
                        if (then != null) then();
                    });
                });
            });
        }

        void Show(Session session)
        {
            _session = session;
            if (session.SignedIn) _ownAccord.SignedIn();
            Color dot = !session.SignedIn ? Color.FromArgb(150, 155, 160) : !session.Reachable ? Color.FromArgb(235, 150, 40) : Color.FromArgb(50, 170, 80);
            Icon old = _icon.Icon;
            _icon.Icon = Draw(dot);
            if (old != null) old.Dispose();
            Say();
        }

        void Say()
        {
            string text = "PDMLite: " + _session.Said;
            if (_waiting > 0 && _session.SignedIn) text += "\n" + (_waiting == 1 ? "1 export waits" : _waiting + " exports wait") + " for SOLIDWORKS";
            // The most Windows takes.
            _icon.Text = text.Length > 63 ? text.Substring(0, 63) : text;
        }

        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern bool DestroyIcon(IntPtr icon);

        /// <summary>A vault with a dot that says how things stand.</summary>
        static Icon Draw(Color dot)
        {
            using (Bitmap picture = new Bitmap(32, 32))
            {
                using (Graphics g = Graphics.FromImage(picture))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    using (Brush body = new SolidBrush(Color.FromArgb(0, 95, 184))) g.FillRectangle(body, 2, 4, 24, 24);
                    using (Pen wheel = new Pen(Color.White, 3))
                    {
                        g.DrawEllipse(wheel, 8, 10, 12, 12);
                        g.DrawLine(wheel, 14, 16, 14, 11);
                    }
                    using (Brush mark = new SolidBrush(dot)) g.FillEllipse(mark, 16, 16, 15, 15);
                    using (Pen edge = new Pen(Color.White, 2)) g.DrawEllipse(edge, 16, 16, 15, 15);
                }
                IntPtr handle = picture.GetHicon();
                Icon icon = (Icon)Icon.FromHandle(handle).Clone();
                DestroyIcon(handle);
                return icon;
            }
        }

        void Fill()
        {
            TrayMenu.Fill(_menu, new Theme(Ui.WindowsIsDark), _session, delegate(string chosen)
            {
                switch (chosen)
                {
                    case "sign-out": SignOut(); break;
                    case "sign-in": SignIn(); break;
                    case "open": OpenVault(); break;
                    case "admin": Administer(); break;
                    case "password": Ask(delegate { _account.ChangePassword(); }); break;
                    case "settings": Ask(delegate { new Dialogs().EditSettings(_helper); }); break;
                    case "exit": Leave(); break;
                }
            });
        }

        /// <summary>One window of this kind at a time, however often it is asked for.</summary>
        void Ask(Action window)
        {
            if (_asking) return;
            _asking = true;
            try { window(); }
            catch (VaultException ex) { new Dialogs().Tell(ex.Message); }
            finally { _asking = false; }
            Look();
        }

        void SignIn()
        {
            if (_busy) return;
            _busy = true;
            // What is known may be old, so it is asked for first.
            Look(delegate
            {
                _busy = false;
                if (_session.SignedIn && _session.Reachable) return;
                if (_session.Server != "") Ask(AskToSignIn);
                else
                {
                    Ask(delegate { new Dialogs().EditSettings(_helper); });
                    Look(delegate { if (_session.Server != "" && !_session.SignedIn) Ask(AskToSignIn); });
                }
            });
        }

        void AskToSignIn()
        {
            if (_account.SignIn(_session)) _ownAccord.SignedIn();
            else _ownAccord.Cancelled(DateTime.UtcNow);
        }

        void SignOut()
        {
            if (!MayClose("sign out")) return;
            Ask(delegate
            {
                if (_account.SignOut(_session) && _admin != null && !_admin.IsDisposed) _admin.Hide();
            });
        }

        void OpenVault()
        {
            if (Directory.Exists(_session.Folder)) Process.Start("explorer.exe", "\"" + _session.Folder + "\"");
        }

        void Administer()
        {
            bool made = _admin == null || _admin.IsDisposed;
            if (made)
            {
                _admin = new AdminWindow(new Theme(Ui.WindowsIsDark), new HelperAdminClient(Path.Combine(_folder, "pdm-helper.exe")));
                // Closing or minimising only puts it away. Exit is in the menu by the clock.
                _admin.FormClosing += delegate(object sender, FormClosingEventArgs e)
                {
                    if (_leaving || e.CloseReason != CloseReason.UserClosing) return;
                    e.Cancel = true;
                    _admin.Hide();
                };
                _admin.Resize += delegate
                {
                    if (_admin.WindowState != FormWindowState.Minimized) return;
                    _admin.Hide();
                    _admin.WindowState = FormWindowState.Normal;
                };
            }
            _admin.Show();
            _admin.Activate();
            if (!made && !_admin.HasUnsavedChanges) Reload();
        }

        async void Reload()
        {
            try { await _admin.Reload(); }
            catch (Exception ex) { Ui.Report(ex); }
        }

        /// <summary>Whether unsaved changes in PDM Admin may be lost.</summary>
        bool MayClose(string purpose)
        {
            return _admin == null || _admin.IsDisposed || !_admin.HasUnsavedChanges ||
                new Dialogs().Discard("PDM Admin has changes that are not saved. To keep them, cancel, and save them first.\n\nAnd " + purpose + "?", "Discard changes");
        }

        void Leave()
        {
            if (!MayClose("exit")) return;
            _leaving = true;
            _icon.Visible = false;
            _icon.Dispose();
            _poll.Dispose();
            ExitThread();
        }
    }

    static class TrayProgram
    {
        [STAThread]
        static int Main(string[] args)
        {
            // --background is how Windows and setup start it: no window.
            string what = args.Length > 0 ? args[0].TrimStart('-') : "";
            Ui.PerMonitorProgram();
            Application.EnableVisualStyles();
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
            Application.ThreadException += delegate(object sender, ThreadExceptionEventArgs e) { Ui.Report(e.Exception); };

            // One for each Windows session. A second start only passes on what is wanted.
            bool first;
            using (Mutex one = new Mutex(true, @"Local\PDMLite.Admin", out first))
            {
                Dictionary<string, EventWaitHandle> asks = new[] { "show", "sign-in", "sign-in-by-itself", "exit" }.ToDictionary(
                    name => name, name => new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\PDMLite.Admin." + name));
                if (!first)
                {
                    EventWaitHandle ask;
                    if (what != "background") (asks.TryGetValue(what, out ask) ? ask : asks["show"]).Set();
                    return 0;
                }
                if (what == "exit") return 0;
                Tray.StartWithWindows();
                Tray tray = new Tray();
                foreach (KeyValuePair<string, EventWaitHandle> ask in asks)
                {
                    string name = ask.Key;
                    ThreadPool.RegisterWaitForSingleObject(ask.Value, delegate { tray.Asked(name); }, null, -1, false);
                }
                // --open is the Start menu's: the window also when the program wasn't running.
                if (what != "background") tray.Asked(what.StartsWith("sign-in") ? what : what == "open" ? "show" : "start");
                Application.Run(tray);
                return 0;
            }
        }
    }
}
