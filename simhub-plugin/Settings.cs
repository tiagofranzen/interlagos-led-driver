// Settings and the page shown in SimHub's left menu. Same pattern as the Hideous Dash plugin: code-built WPF,
// saved with SimHub's own plugin settings.
using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using SimHub.Plugins;

namespace Interlagos.SimHub
{
    public class LedSettings
    {
        public string Host { get; set; } = "192.168.178.198";
        public int Port { get; set; } = 5005;
        public string Mode { get; set; } = "position";   // position | field | flags | sectors | revs
        public int Version { get; set; } = 1;

        public LedMode ParsedMode
        {
            get
            {
                switch (Mode)
                {
                    case "field": return LedMode.Field;
                    case "flags": return LedMode.Flags;
                    case "sectors": return LedMode.Sectors;
                    case "revs": return LedMode.Revs;
                    default: return LedMode.Position;
                }
            }
        }
    }

    public partial class InterlagosLedPlugin
    {
        LedSettings cfg = new LedSettings();

        void LoadSettings()
        {
            try { cfg = this.ReadCommonSettings("InterlagosLedPlugin", () => new LedSettings()) ?? new LedSettings(); } catch { cfg = new LedSettings(); }
            if (string.IsNullOrWhiteSpace(cfg.Host)) cfg.Host = "192.168.178.198";
            if (cfg.Port < 1 || cfg.Port > 65535) cfg.Port = 5005;
        }

        void SaveSettings()
        {
            try { this.SaveCommonSettings("InterlagosLedPlugin", cfg); }
            catch (Exception e) { Log.Error("settings: " + e.Message); }
        }

        // ------------------------------------------------------------------ left menu
        public string LeftMenuTitle => "Interlagos LED";

        // Drawn in code so no image resource is needed: the Interlagos outline (anticlockwise, Senna S top right,
        // Ferradura left, Bico de Pato in the middle) in blue, with a white dot on the start/finish line.
        const string TrackPath =
            "M19,19.5 L20.5,12 L21,8.5 L18.5,7 L20,4.5 L11,3.5 L5,5 L3,8.5 L5,11.5 L8.5,12 L9.5,15 L7,18 L10,19.5 L13,18.5 L15,17 L14.5,14.5 L17,13 L18.5,16 Z";

        public ImageSource PictureIcon
        {
            get
            {
                var g = new DrawingGroup();
                g.Children.Add(new GeometryDrawing(Brushes.Transparent, null, new RectangleGeometry(new Rect(0, 0, 24, 24))));   // fixed 24x24 frame
                var pen = new Pen(new SolidColorBrush(Color.FromRgb(0x2E, 0x8B, 0xFF)), 1.7)
                { LineJoin = PenLineJoin.Round, StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
                g.Children.Add(new GeometryDrawing(null, pen, Geometry.Parse(TrackPath)));
                g.Children.Add(new GeometryDrawing(Brushes.White, null, new EllipseGeometry(new Point(19, 19.5), 2, 2)));
                var img = new DrawingImage(g);
                img.Freeze();
                return img;
            }
        }

        // ------------------------------------------------------------------ page
        static readonly string[] ModeValues = { "position", "field", "flags", "sectors", "revs" };
        static readonly string[] ModeLabels = { "Position", "All cars", "Flags", "Sector times", "Rev lights" };
        static readonly string[] ModeHints =
        {
            "Your car, smoothed between updates.",
            "Every car as a dot in its own colour (same colours as the Hideous map). Assetto Corsa EVO: needs one full lap of your own on each track first, to learn its shape.",
            "The current flag over the whole strip, per sector where the game provides it.",
            "Sector colours as on a timing screen: purple overall best, green personal best, yellow slower, red invalid.",
            "Your car with the rev lights: the comet turns green, yellow, red as the revs rise, and its tail grows longer.",
        };

        public Control GetWPFSettingsControl(PluginManager pluginManager)
        {
            var mute = new SolidColorBrush(Color.FromArgb(150, 160, 166, 180));

            TextBlock Txt(string t, double size = 13, bool bold = false, Brush col = null)
            {
                var tb = new TextBlock { Text = t, FontSize = size, FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal, TextWrapping = TextWrapping.Wrap };
                if (col != null) tb.Foreground = col; else tb.SetResourceReference(TextBlock.ForegroundProperty, SystemColors.ControlTextBrushKey);
                return tb;
            }
            TextBlock Heading(string t) { var l = Txt(t, 13, true); l.Margin = new Thickness(0, 16, 0, 4); return l; }

            var root = new StackPanel { Margin = new Thickness(26, 18, 26, 28), MaxWidth = 860, HorizontalAlignment = HorizontalAlignment.Left };
            root.Children.Add(Txt("INTERLAGOS LED", 24, true));
            root.Children.Add(Txt("Lap position, other cars, flags and sector times on the LED strip (Raspberry Pi Pico W).", 13, false, mute));
            var status = Txt("", 13); status.Margin = new Thickness(0, 14, 0, 0); root.Children.Add(status);

            // mode
            root.Children.Add(Heading("Mode"));
            var hint = Txt(ModeHints[Math.Max(0, Array.IndexOf(ModeValues, cfg.Mode))], 11, false, mute);
            var mode = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left };
            foreach (var l in ModeLabels) mode.Items.Add(l);
            mode.SelectedIndex = Math.Max(0, Array.IndexOf(ModeValues, cfg.Mode));
            mode.SelectionChanged += (s, e) =>
            {
                if (mode.SelectedIndex < 0) return;
                cfg.Mode = ModeValues[mode.SelectedIndex]; hint.Text = ModeHints[mode.SelectedIndex]; SaveSettings();
            };
            root.Children.Add(mode);
            hint.Margin = new Thickness(0, 4, 0, 0); root.Children.Add(hint);

            // Pico address
            root.Children.Add(Heading("Pico address"));
            var host = new TextBox { Text = cfg.Host, Width = 220, HorizontalAlignment = HorizontalAlignment.Left };
            host.LostFocus += (s, e) =>
            {
                string h = host.Text.Trim();
                if (h.Length == 0) { host.Text = cfg.Host; return; }
                cfg.Host = h; resetSocket = true; SaveSettings();
            };
            root.Children.Add(host);
            root.Children.Add(Heading("Port"));
            var port = new TextBox { Text = cfg.Port.ToString(), Width = 100, HorizontalAlignment = HorizontalAlignment.Left };
            port.LostFocus += (s, e) =>
            {
                int p;
                if (int.TryParse(port.Text, out p) && p > 0 && p < 65536) { cfg.Port = p; resetSocket = true; SaveSettings(); }
                else port.Text = cfg.Port.ToString();
            };
            root.Children.Add(port);

            // what this game provides
            root.Children.Add(Heading("What this game provides"));
            root.Children.Add(Txt("Which values the current game really delivers. Paste this report when something does not light up.", 11, false, mute));
            var report = new TextBox
            {
                IsReadOnly = true, AcceptsReturn = true, Height = 320, Margin = new Thickness(0, 6, 0, 6),
                FontFamily = new FontFamily("Consolas"), FontSize = 12, TextWrapping = TextWrapping.NoWrap,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            };
            root.Children.Add(report);
            var buttons = new StackPanel { Orientation = Orientation.Horizontal };
            var refresh = new Button { Content = "Refresh report", Padding = new Thickness(14, 5, 14, 5), Margin = new Thickness(0, 0, 8, 0) };
            refresh.Click += (s, e) => diagRequested = true;
            var copy = new Button { Content = "Copy", Padding = new Thickness(14, 5, 14, 5) };
            copy.Click += (s, e) => { try { Clipboard.SetText(report.Text); } catch { } };
            buttons.Children.Add(refresh); buttons.Children.Add(copy);
            root.Children.Add(buttons);

            // live status, once a second
            long lastPackets = packets;
            void Update()
            {
                long now = packets; long rate = now - lastPackets; lastPackets = now;
                status.Text = "Game: " + (string.IsNullOrEmpty(gameName) ? "none running" : gameName) + "    Track: " + (trackKey ?? "-") +
                              "\nSending to " + cfg.Host + ":" + cfg.Port + "    " + rate + " packets/s";
                string text = diagText;
                if (report.Text != text) report.Text = text;   // only when changed, so a selection is not lost
            }
            var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            timer.Tick += (s, e) => Update();
            Update();
            root.Loaded += (s, e) => timer.Start();
            root.Unloaded += (s, e) => timer.Stop();

            return new UserControl { Content = new ScrollViewer { Content = root, VerticalScrollBarVisibility = ScrollBarVisibility.Auto } };
        }
    }
}
