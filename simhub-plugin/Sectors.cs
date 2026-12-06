// Sector layout (where the sectors are on the lap) and sector timing colours.
using System;
using System.Collections;
using System.Globalization;

namespace Interlagos.SimHub
{
    /// <summary>
    /// Follows CurrentSectorIndex and learns where sectors 2 and 3 start (the lap fraction where the index changes),
    /// because SimHub has no property for the sector boundaries. Saved per track, so the first lap is the only blind one.
    /// </summary>
    public sealed class SectorTracker
    {
        int minIndex = int.MaxValue, lastSector = -1, count;
        double s2, s3, savedS2, savedS3;
        string file;

        public int Count { get { return count; } }
        public double Sector2Start { get { return s2; } }
        public double Sector3Start { get { return s3; } }

        public string Info
        {
            get
            {
                return "sector index base " + (minIndex == int.MaxValue ? "?" : (minIndex >= 1 ? "1" : "0")) + ", sectors " + count +
                       ", starts " + s2.ToString("0.000", CultureInfo.InvariantCulture) + " / " + s3.ToString("0.000", CultureInfo.InvariantCulture);
            }
        }

        public void Reset(string game, string track)
        {
            minIndex = int.MaxValue; lastSector = -1; count = 0; s2 = s3 = savedS2 = savedS3 = 0;
            file = Storage.PathFor("tracks", game, track, ".txt");
            var t = Storage.Read(file);
            if (t == null) return;
            var p = t.Trim().Split(' ');
            double a, b; int c;
            if (p.Length >= 3 && double.TryParse(p[0], NumberStyles.Float, CultureInfo.InvariantCulture, out a) &&
                double.TryParse(p[1], NumberStyles.Float, CultureInfo.InvariantCulture, out b) && int.TryParse(p[2], out c))
            { s2 = savedS2 = a; s3 = savedS3 = b; count = c; }
        }

        /// <summary>Current sector, 0-based. The base of CurrentSectorIndex (0 or 1) is not documented: it is 1-based when 0 is never seen.</summary>
        public int Update(object n, double pct)
        {
            var raw = Sim.D(Sim.Get(n, "CurrentSectorIndex"));
            if (!raw.HasValue) return Math.Max(0, lastSector);
            int v = (int)raw.Value;
            if (v < minIndex) { minIndex = v; Log.Info("CurrentSectorIndex lowest value seen " + v + ": treated as " + (v >= 1 ? "1-based" : "0-based")); }
            int idx = Math.Max(0, Math.Min(2, v - (minIndex >= 1 ? 1 : 0)));

            if (lastSector >= 0 && idx != lastSector)
            {
                if (idx == lastSector + 1 && pct > 0.001 && pct < 0.999) { if (idx == 1) s2 = pct; else s3 = pct; }
                if (idx == 0 && lastSector >= 1) count = lastSector + 1;   // wrapped to a new lap: the last sector reached was the final one
            }
            if (idx == 2) count = 3;
            lastSector = idx;

            if (file != null && count > 0 && s2 > 0 && (Math.Abs(s2 - savedS2) > 5e-4 || Math.Abs(s3 - savedS3) > 5e-4))
            {
                Storage.Write(file, s2.ToString("R", CultureInfo.InvariantCulture) + " " + s3.ToString("R", CultureInfo.InvariantCulture) + " " + count);
                savedS2 = s2; savedS3 = s3;
            }
            return idx;
        }
    }

    /// <summary>
    /// Timing-screen colours for the three sectors and the lap.
    /// SimHub has no "overall best sector" property, so the overall best is the best of your own sector and every
    /// opponent's BestSectorN (where the game fills it). Where SimHub lacks a personal best (Sector3BestTime is
    /// unverified) the best valid time seen by this plugin is used instead.
    /// While sector 1 is being driven the previous lap's colours stay lit, as on TV; afterwards each sector lights
    /// as it is completed.
    /// </summary>
    public sealed class SectorTimes
    {
        const double Eps = 0.0005;
        readonly double[] t = new double[3], last = new double[3], best = new double[3], myBest = new double[3], oppBest = new double[3];
        double myBestLap, oppBestLap;
        int curLap = -1;
        bool lapInvalid, prevLapInvalid;
        DateTime oppAt = DateTime.MinValue;

        public SectorStatus S1, S2, S3, Lap;

        public void Reset()
        {
            for (int i = 0; i < 3; i++) { myBest[i] = oppBest[i] = 0; }
            myBestLap = oppBestLap = 0; curLap = -1; lapInvalid = prevLapInvalid = false; oppAt = DateTime.MinValue;
            S1 = S2 = S3 = Lap = SectorStatus.None;
        }

        public void Update(object n, int idx, int count)
        {
            int lap = (int)(Sim.D(Sim.Get(n, "CurrentLap")) ?? -1);
            if (lap != curLap) { if (curLap >= 0) prevLapInvalid = lapInvalid; lapInvalid = false; curLap = lap; }
            var iv = Sim.Get(n, "IsLapValid"); var inv = Sim.Get(n, "LapInvalidated");   // names unverified: either one counts
            if ((iv != null && !Sim.B(iv)) || (inv != null && Sim.B(inv))) lapInvalid = true;
            RefreshOpponents(n);

            for (int k = 0; k < 3; k++)
            {
                string sn = (k + 1).ToString(CultureInfo.InvariantCulture);
                t[k] = Sim.Num(n, "Sector" + sn + "Time");
                last[k] = Sim.Num(n, "Sector" + sn + "LastLapTime");
                best[k] = Sim.Num(n, "Sector" + sn + "BestTime");
            }

            int sectors = count >= 2 ? count : 3;
            var st = new SectorStatus[3];   // 3 enum bytes, once per update: not worth pooling
            SectorStatus lapStatus = SectorStatus.None;
            if (idx == 0)
            {
                // a lap has just been completed: show its sectors and its lap time
                for (int k = 0; k < sectors; k++)
                {
                    if (last[k] > 0 && !prevLapInvalid) Learn(ref myBest[k], last[k]);
                    st[k] = Rate(last[k], Personal(k), Overall(k), prevLapInvalid);
                }
                double lt = Sim.Num(n, "LastLapTime"), bl = Sim.Num(n, "BestLapTime");
                if (lt > 0 && !prevLapInvalid) Learn(ref myBestLap, lt);
                double personalLap = Min(bl, myBestLap);
                double overallLap = Min(Min(personalLap, oppBestLap), Sim.Num(n, "SessionFastestLapTime"));
                lapStatus = Rate(lt, personalLap, overallLap, prevLapInvalid);
            }
            else
            {
                for (int k = 0; k < idx && k < sectors; k++)
                {
                    if (t[k] > 0 && !lapInvalid) Learn(ref myBest[k], t[k]);
                    st[k] = Rate(t[k], Personal(k), Overall(k), lapInvalid);
                }
                if (lapInvalid) lapStatus = SectorStatus.Red;
            }
            S1 = st[0]; S2 = st[1]; S3 = st[2]; Lap = lapStatus;
        }

        double Personal(int k) { return Min(best[k], myBest[k]); }
        double Overall(int k) { return Min(Personal(k), oppBest[k]); }

        static double Min(double a, double b) { return a <= 0 ? b : (b <= 0 ? a : Math.Min(a, b)); }
        static void Learn(ref double best, double v) { if (best <= 0 || v < best) best = v; }

        static SectorStatus Rate(double time, double personal, double overall, bool invalid)
        {
            if (invalid) return SectorStatus.Red;
            if (time <= 0) return SectorStatus.None;
            if (overall > 0 && time <= overall + Eps) return SectorStatus.Purple;
            if (personal > 0 && time <= personal + Eps) return SectorStatus.Green;
            return SectorStatus.Yellow;
        }

        /// <summary>Best sector and lap times of the other cars, refreshed twice a second.</summary>
        void RefreshOpponents(object n)
        {
            if ((DateTime.UtcNow - oppAt).TotalMilliseconds < 500) return;
            oppAt = DateTime.UtcNow;
            for (int k = 0; k < 3; k++) oppBest[k] = 0;
            oppBestLap = 0;
            var opps = Sim.Get(n, "Opponents") as IEnumerable;
            if (opps == null) return;
            foreach (var o in opps)
            {
                if (Sim.B(Sim.Get(o, "IsPlayer"))) continue;
                for (int k = 0; k < 3; k++) oppBest[k] = Min(oppBest[k], Sim.Num(o, "BestSector" + (k + 1).ToString(CultureInfo.InvariantCulture)));
                oppBestLap = Min(oppBestLap, Sim.Num(o, "BestLapTime"));
            }
        }
    }
}
