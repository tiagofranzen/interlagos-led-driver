// "What this game provides": which of the values this plugin reads actually exist and have data, per game.
// SimHub's documentation does not say which game fills what, so this report is how to find out on the real thing.
// Shown on the settings page and written to the SimHub log; paste it back when something does not light up.
using System;
using System.Collections;
using System.Globalization;
using System.Text;

namespace Interlagos.SimHub
{
    public static class Diagnostics
    {
        // Every name the plugin reads. Keep in step with the code that reads them.
        static readonly string[] Player =
        {
            "TrackPositionPercent", "SpeedKmh", "CurrentLap", "TrackLength", "IsInPitLane", "IsInPit",
            "TrackIdWithConfig", "TrackId", "TrackName",
            "CurrentSectorIndex", "Sector1Time", "Sector2Time", "Sector3Time",
            "Sector1BestTime", "Sector2BestTime", "Sector3BestTime",
            "Sector1LastLapTime", "Sector2LastLapTime", "Sector3LastLapTime",
            "IsLapValid", "LapInvalidated", "LastLapTime", "BestLapTime", "SessionFastestLapTime",
            "Flag_Red", "Flag_Black", "Flag_Yellow", "Flag_Blue", "Flag_Checkered", "Flag_White", "Flag_Green", "Flag_Name",
            "CarSettings_CurrentDisplayedRPMPercent", "Rpms", "MaxRpm",
            "Opponents",
        };

        static readonly string[] Opponent =
        {
            "TrackPositionPercent", "IsPlayer", "IsCarInPit", "IsCarInPitLane", "CarNumber", "Name", "CarClass", "CarClassColor",
            "BestSector1", "BestSector2", "BestSector3", "BestLapTime",
        };

        static readonly string[] Raw =
        {
            "active_cars", "car_coordinates", "car_ids", "player_car_id_a", "player_car_id_b", "focused_car_id_a", "focused_car_id_b",
            "flag", "global_flag", "globalYellow", "globalYellow1", "globalYellow2", "globalYellow3", "normalizedCarPosition", "npos",
        };

        public static string Build(string game, string track, object n, LedMode mode, string learned)
        {
            var sb = new StringBuilder();
            sb.Append("Game: ").Append(game ?? "?").Append("   Track: ").Append(track ?? "?").Append("   Mode: ").Append(mode).Append('\n');
            sb.Append("Learned: ").Append(learned).Append('\n');
            sb.Append("\n-- Player (NewData) --\n");
            foreach (var name in Player) Line(sb, n, name);

            sb.Append("\n-- Opponents --\n");
            var opps = Sim.Get(n, "Opponents") as IEnumerable;
            int count = 0; object first = null;
            if (opps != null) foreach (var o in opps) { if (count++ == 0) first = o; }
            sb.Append("count: ").Append(count).Append('\n');
            if (first != null) foreach (var name in Opponent) Line(sb, first, name);

            sb.Append("\n-- Game's own telemetry (GetRawDataObject) --\n");
            var raw = Sim.Raw(n);
            sb.Append("GetRawDataObject: ").Append(raw != null ? "ok" : "missing").Append('\n');
            var g = Sim.Get(raw, "Graphics");
            sb.Append("Graphics: ").Append(g != null ? "ok" : "missing").Append('\n');
            if (g != null) foreach (var name in Raw) Line(sb, g, name);
            return sb.ToString();
        }

        static void Line(StringBuilder sb, object o, string name)
        {
            sb.Append("  ").Append(name.PadRight(24));
            if (!Sim.Has(o, name)) { sb.Append("missing\n"); return; }
            var v = Sim.Get(o, name);
            if (v == null) { sb.Append("no value\n"); return; }
            var d = v is string || v is IEnumerable ? null : Sim.D(v);
            if (d.HasValue) { sb.Append("ok  ").Append(d.Value.ToString("0.###", CultureInfo.InvariantCulture)).Append('\n'); return; }
            if (v is IEnumerable && !(v is string)) { sb.Append("ok  (list)\n"); return; }
            string s = v.ToString();
            sb.Append(s.Length == 0 ? "no value" : "ok  " + (s.Length > 30 ? s.Substring(0, 30) : s)).Append('\n');
        }
    }
}
