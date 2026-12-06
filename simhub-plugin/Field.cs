// Field mode: every other car as a dot. SimHub's own opponent list is used for every game except
// Assetto Corsa EVO (see EvoField.cs). Cars in the pits are left out; with more than 32 cars the ones nearest to you stay.
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;

namespace Interlagos.SimHub
{
    public sealed class FieldBuilder
    {
        /// <summary>The cars of the latest Fill, ready for FrameWriter.AddField.</summary>
        public readonly List<CarDot> Cars = new List<CarDot>(64);

        readonly HashSet<string> classes = new HashSet<string>();
        readonly Dictionary<string, byte> ids = new Dictionary<string, byte>();
        double refPct;

        public void Reset() { Cars.Clear(); ids.Clear(); }

        public void Fill(object n, double playerPct)
        {
            Cars.Clear();
            var opps = Sim.Get(n, "Opponents") as IEnumerable;
            if (opps == null) return;

            classes.Clear();
            foreach (var o in opps)
            {
                string c = Sim.S(Sim.Get(o, "CarClass"));
                if (!string.IsNullOrEmpty(c)) classes.Add(c);
            }
            bool multiClass = classes.Count > 1;

            int slot = 0;
            foreach (var o in opps)
            {
                int i = slot++;
                if (Sim.B(Sim.Get(o, "IsPlayer"))) continue;
                if (Sim.B(Sim.Get(o, "IsCarInPit")) || Sim.B(Sim.Get(o, "IsCarInPitLane"))) continue;
                var p = Sim.D(Sim.Get(o, "TrackPositionPercent"));
                if (!p.HasValue || p.Value < -0.001 || p.Value > 1.001) continue;

                string key = Sim.S(Sim.Get(o, "CarNumber"));
                if (string.IsNullOrEmpty(key)) key = Sim.S(Sim.Get(o, "Name"));
                if (string.IsNullOrEmpty(key)) key = i.ToString(CultureInfo.InvariantCulture);

                var dot = new CarDot { Id = IdOf(key), Pct = p.Value };
                CarColours.Pick(key, Sim.S(Sim.Get(o, "CarClassColor")), multiClass, out dot.R, out dot.G, out dot.B);
                Cars.Add(dot);
            }

            if (Cars.Count > FrameWriter.MaxCars)
            {
                refPct = playerPct;
                Cars.Sort(CompareByDistance);
                Cars.RemoveRange(FrameWriter.MaxCars, Cars.Count - FrameWriter.MaxCars);
            }
        }

        /// <summary>A stable id per car for the Pico, so it can follow each dot from packet to packet.</summary>
        byte IdOf(string key)
        {
            byte id;
            if (!ids.TryGetValue(key, out id)) { id = (byte)(ids.Count & 0xFF); ids[key] = id; }
            return id;
        }

        int CompareByDistance(CarDot a, CarDot b) { return Distance(a.Pct).CompareTo(Distance(b.Pct)); }

        double Distance(double pct)
        {
            double d = Math.Abs(pct - refPct);
            return d > 0.5 ? 1.0 - d : d;
        }
    }
}
