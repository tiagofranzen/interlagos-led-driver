// Interlagos LED — SimHub plugin.
// On every SimHub update while a game runs, one UDP frame (see Frame.cs and firmware/src/telemetry.rs) goes to the Pico W
// that drives the LED strip. The mode chosen on the settings page decides what the frame carries:
//   Position (you), Field (every car), Flags, Sectors (timing colours), Revs (your comet in rev-light colours).
// SimHub calls DataUpdate at most 60 times a second; the Pico smooths and extrapolates between frames.
// Values are read by property name, so a game that lacks one just leaves that part of the strip dark. Diagnostics.cs says which.
using System;
using System.Net.Sockets;
using GameReaderCommon;
using SimHub.Plugins;

namespace Interlagos.SimHub
{
    [PluginDescription("Lap position, all cars, flags and sector times on the Interlagos LED strip (Pico W) over UDP")]
    [PluginAuthor("Interlagos")]
    [PluginName("Interlagos LED")]
    public partial class InterlagosLedPlugin : IPlugin, IDataPlugin, IWPFSettingsV2
    {
        UdpClient udp;
        volatile bool resetSocket;
        DateTime nextConnect = DateTime.MinValue;
        long packets;

        string gameName, trackKey;
        DateTime sessionAt;
        int diagStage;                 // report is built 1 s and 8 s into a session: values are often empty in the first frames
        volatile bool diagRequested;
        volatile string diagText = "No game running yet. Start a game and drive: the report appears here.";

        readonly FrameWriter frame = new FrameWriter();
        readonly SectorTracker sectors = new SectorTracker();
        readonly SectorTimes times = new SectorTimes();
        readonly FieldBuilder field = new FieldBuilder();
        readonly EvoField evo = new EvoField();
        readonly FlagReader flags = new FlagReader();

        public PluginManager PluginManager { get; set; }

        public void Init(PluginManager pluginManager)
        {
            Storage.Init();
            LoadSettings();
            Log.Info("sending to " + cfg.Host + ":" + cfg.Port + ", mode " + cfg.Mode);
        }

        public void End(PluginManager pluginManager) { CloseSocket(); }

        public void DataUpdate(PluginManager pluginManager, ref GameData data)
        {
            if (!data.GameRunning || data.NewData == null) return;
            try { Tick(data.GameName, data.NewData); }
            catch (Exception e) { Log.InfoOnce("update failed: " + e.GetType().Name + ": " + e.Message); }
        }

        void Tick(string game, object n)
        {
            string track = Sim.TrackKey(n);
            if (game != gameName || track != trackKey) NewSession(game, track);

            var pctValue = Sim.D(Sim.Get(n, "TrackPositionPercent"));
            if (!pctValue.HasValue) return;   // no position: nothing worth sending
            double pct = Math.Max(0.0, Math.Min(1.0, pctValue.Value));
            double speed = Sim.D(Sim.Get(n, "SpeedKmh")) ?? 0;
            int lap = (int)(Sim.D(Sim.Get(n, "CurrentLap")) ?? 0);
            bool inPit = Sim.InPit(n);
            LedMode mode = cfg.ParsedMode;

            int sector = sectors.Update(n, pct);
            frame.Begin(mode, inPit, Sim.TrackLengthM(n), pct, speed, lap, sector, sectors.Count, sectors.Sector2Start, sectors.Sector3Start);

            bool evoGame = Sim.UsesSharedMemoryField(game);
            if (evoGame && (mode == LedMode.Field || !evo.Ready)) evo.Update(n, pct, speed, inPit, field.Cars);   // also learns the track shape in any mode

            switch (mode)
            {
                case LedMode.Field:
                    if (!evoGame) field.Fill(n, pct);
                    frame.AddField(field.Cars);
                    break;
                case LedMode.Flags:
                    int yellowMask;
                    LedFlag flag = flags.Read(n, game, sectors.Count, out yellowMask);
                    frame.AddFlags(flag, yellowMask);
                    break;
                case LedMode.Revs:
                    frame.AddRevs(Sim.RevLevel(n));
                    break;
                case LedMode.Sectors:
                    times.Update(n, sector, sectors.Count);
                    frame.AddSectors(times.S1, times.S2, times.S3, times.Lap);
                    break;
            }
            Send();
            MaybeReport(game, track, n, mode);
        }

        void NewSession(string game, string track)
        {
            gameName = game; trackKey = track; sessionAt = DateTime.UtcNow; diagStage = 0;
            sectors.Reset(game, track); times.Reset(); field.Reset(); evo.Reset(game, track); Log.ResetOnce();
            Log.Info("session: " + game + " / " + track);
        }

        // ------------------------------------------------------------------ network
        void Send()
        {
            try
            {
                if (resetSocket) { CloseSocket(); resetSocket = false; }
                if (udp == null)
                {
                    if (DateTime.UtcNow < nextConnect) return;   // do not resolve a bad host name 60 times a second
                    nextConnect = DateTime.UtcNow.AddSeconds(2);
                    udp = new UdpClient();
                    udp.Connect(cfg.Host, cfg.Port);
                }
                udp.Send(frame.Buf, frame.Length);
                packets++;
            }
            catch (SocketException) { /* the Pico is not answering: keep trying on the next update */ }
            catch { CloseSocket(); }
        }

        void CloseSocket() { try { udp?.Close(); } catch { } udp = null; }

        // ------------------------------------------------------------------ diagnostics
        void MaybeReport(string game, string track, object n, LedMode mode)
        {
            double secs = (DateTime.UtcNow - sessionAt).TotalSeconds;
            bool due = diagRequested || (diagStage == 0 && secs > 1) || (diagStage == 1 && secs > 8);
            if (!due) return;
            if (!diagRequested) diagStage++;
            diagRequested = false;
            string learned = sectors.Info + (Sim.UsesSharedMemoryField(game) ? "; " + evo.Info : "");
            diagText = Diagnostics.Build(game, track, n, mode, learned);
            Log.Info("what this game provides:\n" + diagText);
        }
    }
}
