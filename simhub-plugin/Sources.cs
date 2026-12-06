// Reading values out of SimHub, and everything that depends on the game.
// SimHub's data classes differ between versions and games, so values are read by property name through reflection
// (same helpers as the Hideous dashboard plugin): a missing value is simply null, never an exception.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Reflection;

namespace Interlagos.SimHub
{
    public static class Sim
    {
        public static object Get(object o, string name)
        {
            if (o == null) return null;
            var t = o.GetType();
            var p = t.GetProperty(name, BindingFlags.Public | BindingFlags.Instance);
            if (p != null) { try { return p.GetValue(o, null); } catch { return null; } }
            var f = t.GetField(name, BindingFlags.Public | BindingFlags.Instance);
            if (f != null) { try { return f.GetValue(o); } catch { return null; } }
            return null;
        }

        /// <summary>True when the object has a property or field of that name (even if its value is null).</summary>
        public static bool Has(object o, string name)
        {
            if (o == null) return false;
            var t = o.GetType();
            return t.GetProperty(name, BindingFlags.Public | BindingFlags.Instance) != null ||
                   t.GetField(name, BindingFlags.Public | BindingFlags.Instance) != null;
        }

        public static double? D(object v)
        {
            if (v == null) return null;
            if (v is TimeSpan) return ((TimeSpan)v).TotalSeconds;
            if (v is bool) return ((bool)v) ? 1 : 0;
            try { var d = Convert.ToDouble(v, CultureInfo.InvariantCulture); return double.IsNaN(d) || double.IsInfinity(d) ? (double?)null : d; }
            catch { return null; }
        }

        public static bool B(object v) { var d = D(v); return d.HasValue && d.Value != 0; }
        public static string S(object v) { return v == null ? null : v.ToString(); }

        /// <summary>A positive number, or 0 when the value is missing, NaN or not positive (times, lengths).</summary>
        public static double Num(object o, string name)
        {
            var d = D(Get(o, name));
            return d.HasValue && d.Value > 0 ? d.Value : 0;
        }

        /// <summary>The game's own telemetry block (shared memory), when SimHub exposes it.</summary>
        public static object Raw(object n)
        {
            try { return n.GetType().GetMethod("GetRawDataObject")?.Invoke(n, null); } catch { return null; }
        }

        /// <summary>
        /// How far the car's rev lights are lit, 0..1. SimHub's own rev-bar percent (CarSettings_CurrentDisplayedRPMPercent,
        /// 0..100, already scaled to the car's shift-light range) when the game has it, else plain Rpms / MaxRpm.
        /// </summary>
        public static double RevLevel(object n)
        {
            var pct = D(Get(n, "CarSettings_CurrentDisplayedRPMPercent"));
            if (pct.HasValue) return Math.Max(0, Math.Min(1, pct.Value / 100.0));
            double max = Num(n, "MaxRpm");
            var rpm = D(Get(n, "Rpms"));
            return max > 0 && rpm.HasValue ? Math.Max(0, Math.Min(1, rpm.Value / max)) : 0;
        }

        public static object Graphics(object n) { return Get(Raw(n), "Graphics"); }

        // ------------------------------------------------------------------ per game
        // Everything that differs between games lives below, so adding a game is a local change.

        /// <summary>
        /// Assetto Corsa EVO: SimHub lists only the player, so the other cars come from the game's shared memory
        /// (see EvoField.cs). Assetto Corsa, iRacing and Assetto Corsa Rally use SimHub's own opponent list.
        /// </summary>
        public static bool UsesSharedMemoryField(string game)
        {
            return string.Equals(game, "AssettoCorsaEVO", StringComparison.OrdinalIgnoreCase);
        }

        public static string TrackKey(object n)
        {
            return S(Get(n, "TrackIdWithConfig")) ?? S(Get(n, "TrackId")) ?? S(Get(n, "TrackName"));
        }

        /// <summary>Track length in metres, or 0 when unknown or implausible.</summary>
        public static int TrackLengthM(object n)
        {
            double len = Num(n, "TrackLength");
            return len >= 200 && len <= 65535 ? (int)Math.Round(len) : 0;
        }

        public static bool InPit(object n) { return B(Get(n, "IsInPitLane")) || B(Get(n, "IsInPit")); }
    }

    /// <summary>Where the plugin keeps what it learns (sector boundaries, AC EVO track shapes): next to the dll, like Hideous.</summary>
    public static class Storage
    {
        static string root;

        public static void Init()
        {
            try { root = Path.Combine(Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location), "PluginsData", "InterlagosLed"); }
            catch { root = null; }
        }

        static string Safe(string s)
        {
            if (string.IsNullOrEmpty(s)) return "unknown";
            foreach (var c in Path.GetInvalidFileNameChars()) s = s.Replace(c, '_');
            return s;
        }

        public static string PathFor(string kind, string game, string track, string ext)
        {
            return root == null ? null : Path.Combine(root, kind, Safe(game), Safe(track) + ext);
        }

        public static string Read(string path)
        {
            try { return path != null && File.Exists(path) ? File.ReadAllText(path) : null; } catch { return null; }
        }

        public static void Write(string path, string text)
        {
            try { if (path == null) return; Directory.CreateDirectory(Path.GetDirectoryName(path)); File.WriteAllText(path, text); }
            catch (Exception e) { Log.Error("saving " + path + ": " + e.Message); }
        }
    }

    public static class Log
    {
        static readonly HashSet<string> once = new HashSet<string>();
        public static void Info(string s) { try { global::SimHub.Logging.Current.Info("Interlagos LED: " + s); } catch { } }
        public static void Error(string s) { try { global::SimHub.Logging.Current.Error("Interlagos LED: " + s); } catch { } }
        /// <summary>Log a message once per distinct text (values that change every frame must not flood the log).</summary>
        public static void InfoOnce(string s) { if (once.Count > 200) once.Clear(); if (once.Add(s)) Info(s); }
        public static void ResetOnce() { once.Clear(); }
    }
}
