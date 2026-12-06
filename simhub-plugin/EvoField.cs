// Assetto Corsa EVO: all cars on the strip.
// SimHub lists only the player in AC EVO. The game's shared memory has the world position of every car (car_coordinates,
// active_cars) but no lap fraction per car. So this learns the track shape from YOUR laps (lap fraction -> world x,z, 1000 bins,
// saved per track) and projects the other cars onto it. Until you have driven one full lap on a track, the other cars cannot
// be placed and Field mode shows only your own car.
// Which entry in the shared memory is you: matched by the game's car ids when it provides them (focused car first, then
// player car), else by whichever car moves like your car (same method as Hideous Dash).
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace Interlagos.SimHub
{
    public sealed class EvoField
    {
        const int Bins = 1000, MaxCars = 60;
        const double MaxOffTrack = 16.0;   // metres from the line: further away is pit lane or garage

        readonly double[] cx = new double[MaxCars], cz = new double[MaxCars];
        readonly bool[] on = new bool[MaxCars];
        readonly double[] px = new double[MaxCars], pz = new double[MaxCars], score = new double[MaxCars];
        bool prevValid; int prevCount; DateTime prevAt;
        int count, me;
        string meBy = "none";

        readonly double[] mx = new double[Bins], mz = new double[Bins];
        readonly bool[] filled = new bool[Bins];
        int filledCount;
        bool ready;
        string file;

        public bool Ready { get { return ready; } }

        public string Info
        {
            get
            {
                return "cars " + count + ", you = #" + (me + 1) + " (found by " + meBy + "), track shape " +
                       (ready ? "learned" : (filledCount * 100 / Bins) + "% (drive one full lap)");
            }
        }

        public void Reset(string game, string track)
        {
            Array.Clear(filled, 0, Bins); filledCount = 0; ready = false; prevValid = false; count = 0; me = 0; meBy = "none";
            Array.Clear(score, 0, MaxCars);
            file = Storage.PathFor("maps", game, track, ".txt");
            Load();
        }

        /// <summary>Read the cars, learn the track while there is no shape yet, and add the other cars (if shape known) to outCars.</summary>
        public void Update(object n, double pct, double speedKmh, bool inPit, List<CarDot> outCars)
        {
            outCars.Clear();
            if (!Read(n)) return;
            FindMe(n, speedKmh);
            if (!ready) { Learn(pct, speedKmh, inPit); return; }
            for (int i = 0; i < count; i++)
            {
                if (i == me || !on[i]) continue;
                double f;
                if (!Project(cx[i], cz[i], out f)) continue;
                var dot = new CarDot { Id = (byte)i, Pct = f };
                CarColours.Pick(i.ToString(CultureInfo.InvariantCulture), null, false, out dot.R, out dot.G, out dot.B);   // no class colour in the shared memory: slot index is the key
                outCars.Add(dot);
            }
        }

        // ------------------------------------------------------------------ shared memory
        bool Read(object n)
        {
            count = 0;
            try
            {
                var g = Sim.Graphics(n);
                if (g == null) return false;
                int active = Math.Min(MaxCars, Convert.ToInt32(Sim.Get(g, "active_cars") ?? 0));
                var vals = Sim.Get(Sim.Get(g, "car_coordinates"), "Values") as Array;
                if (active <= 0 || vals == null) return false;
                int m = Math.Min(active, vals.Length);
                for (int i = 0; i < m; i++)
                {
                    var f = Sim.Get(vals.GetValue(i), "Values") as float[];
                    bool ok = f != null && f.Length >= 3 && (f[0] != 0 || f[2] != 0);
                    on[i] = ok; cx[i] = ok ? f[0] : 0; cz[i] = ok ? f[2] : 0;
                }
                count = m;
                return true;
            }
            catch { count = 0; return false; }
        }

        void FindMe(object n, double speedKmh)
        {
            // 1. by the game's car ids (layout unverified: every step is guarded)
            try
            {
                var g = Sim.Graphics(n);
                int id = MatchId(g, "focused_car_id_a", "focused_car_id_b");
                if (id < 0) id = MatchId(g, "player_car_id_a", "player_car_id_b");
                if (id >= 0 && id < count) { me = id; meBy = "id"; Remember(); return; }
            }
            catch { }

            // 2. by movement: scores only change when positions change, the car whose speed matches ours wins
            var now = DateTime.UtcNow;
            if (!prevValid || prevCount != count) { Array.Clear(score, 0, MaxCars); Remember(); return; }
            bool moved = false;
            for (int i = 0; i < count && !moved; i++) if (on[i] && (cx[i] != px[i] || cz[i] != pz[i])) moved = true;
            if (!moved) return;
            double dt = (now - prevAt).TotalSeconds, v = speedKmh / 3.6;
            if (dt > 0.01 && dt < 1 && v > 5)
            {
                int best = me; double bs = double.MaxValue;
                for (int i = 0; i < count; i++)
                {
                    if (!on[i]) continue;
                    double vi = Math.Sqrt((cx[i] - px[i]) * (cx[i] - px[i]) + (cz[i] - pz[i]) * (cz[i] - pz[i])) / dt;
                    score[i] = score[i] * 0.95 + Math.Abs(vi - v) * 0.05;
                    if (score[i] < bs) { bs = score[i]; best = i; }
                }
                me = best; meBy = "movement";
            }
            Remember();
        }

        void Remember()
        {
            for (int i = 0; i < count; i++) { px[i] = cx[i]; pz[i] = cz[i]; }
            prevCount = count; prevValid = true; prevAt = DateTime.UtcNow;
        }

        /// <summary>Index of the car whose 128 bit id equals the two halves named a and b, or -1.</summary>
        static int MatchId(object g, string nameA, string nameB)
        {
            if (g == null) return -1;
            try
            {
                var oa = Sim.Get(g, nameA); var ob = Sim.Get(g, nameB);
                if (oa == null || ob == null) return -1;
                ulong a = Convert.ToUInt64(oa), b = Convert.ToUInt64(ob);
                if (a == 0 && b == 0) return -1;
                var vals = Sim.Get(Sim.Get(g, "car_ids"), "Values") as Array;
                if (vals == null) return -1;
                for (int i = 0; i < vals.Length; i++)
                {
                    var item = vals.GetValue(i);
                    var pair = (Sim.Get(item, "Values") ?? item) as Array;
                    if (pair == null || pair.Length < 2) continue;
                    if (Convert.ToUInt64(pair.GetValue(0)) == a && Convert.ToUInt64(pair.GetValue(1)) == b) return i;
                }
            }
            catch { }
            return -1;
        }

        // ------------------------------------------------------------------ track shape
        void Learn(double pct, double speedKmh, bool inPit)
        {
            if (inPit || speedKmh < 5 || me >= count || !on[me] || double.IsNaN(pct)) return;
            int bin = Math.Max(0, Math.Min(Bins - 1, (int)(pct * Bins)));
            mx[bin] = cx[me]; mz[bin] = cz[me];
            if (!filled[bin]) { filled[bin] = true; filledCount++; }
            if (filledCount >= Bins * 9 / 10) Finish();
        }

        /// <summary>Fill the few gaps (fast straights skip bins) by interpolating along the lap, then save.</summary>
        void Finish()
        {
            for (int i = 0; i < Bins; i++)
            {
                if (filled[i]) continue;
                int a = 1, b = 1;
                while (!filled[(i - a + Bins) % Bins]) a++;
                while (!filled[(i + b) % Bins]) b++;
                int pa = (i - a + Bins) % Bins, pb = (i + b) % Bins;
                double w = (double)a / (a + b);
                mx[i] = mx[pa] + (mx[pb] - mx[pa]) * w; mz[i] = mz[pa] + (mz[pb] - mz[pa]) * w;
            }
            ready = true;
            var sb = new StringBuilder();
            for (int i = 0; i < Bins; i++)
                sb.Append(mx[i].ToString("F1", CultureInfo.InvariantCulture)).Append(' ').Append(mz[i].ToString("F1", CultureInfo.InvariantCulture)).Append('\n');
            Storage.Write(file, sb.ToString());
            Log.Info("learned the track shape for AC EVO, saved to " + file);
        }

        void Load()
        {
            var t = Storage.Read(file);
            if (t == null) return;
            var lines = t.Split(new[] { '\n' }, StringSplitOptions.RemoveEmptyEntries);
            if (lines.Length != Bins) return;
            for (int i = 0; i < Bins; i++)
            {
                var p = lines[i].Trim().Split(' ');
                double x, z;
                if (p.Length != 2 || !double.TryParse(p[0], NumberStyles.Float, CultureInfo.InvariantCulture, out x) ||
                    !double.TryParse(p[1], NumberStyles.Float, CultureInfo.InvariantCulture, out z)) return;
                mx[i] = x; mz[i] = z;
            }
            ready = true;
        }

        /// <summary>Lap fraction of a world position: nearest bin, refined by projecting onto the segment to its nearer neighbour.</summary>
        bool Project(double x, double z, out double pct)
        {
            pct = 0;
            int k = 0; double best = double.MaxValue;
            for (int i = 0; i < Bins; i++)
            {
                double dx = mx[i] - x, dz = mz[i] - z, d = dx * dx + dz * dz;
                if (d < best) { best = d; k = i; }
            }
            if (best > MaxOffTrack * MaxOffTrack) return false;
            double t1, d1, t2, d2;
            Segment(k, (k + 1) % Bins, x, z, out t1, out d1);          // between k and the next bin
            Segment((k + Bins - 1) % Bins, k, x, z, out t2, out d2);   // between the previous bin and k
            double pos = d1 <= d2 ? k + t1 : k - 1 + t2;
            pos /= Bins;
            pct = pos - Math.Floor(pos);
            return true;
        }

        void Segment(int a, int b, double x, double z, out double t, out double dist2)
        {
            double sx = mx[b] - mx[a], sz = mz[b] - mz[a], len2 = sx * sx + sz * sz;
            t = len2 < 1e-9 ? 0 : ((x - mx[a]) * sx + (z - mz[a]) * sz) / len2;
            t = Math.Max(0, Math.Min(1, t));
            double qx = mx[a] + sx * t - x, qz = mz[a] + sz * t - z;
            dist2 = qx * qx + qz * qz;
        }
    }
}
