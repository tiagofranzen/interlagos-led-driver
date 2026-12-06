// Flags mode. SimHub gives the flags as booleans (Flag_Yellow, ...) and a text (Flag_Name).
// What each game fills is unverified, so odd Flag_Name values are logged once, to be mapped from real data.
// SimHub has no per-sector yellow in Assetto Corsa, EVO or iRacing. Only ACC's raw block has globalYellow1..3, read when present;
// otherwise a yellow flag covers every sector.
using System;
using System.Globalization;

namespace Interlagos.SimHub
{
    public sealed class FlagReader
    {
        /// <summary>Priority: red, black, safety car, virtual safety car, yellow, blue, checkered, white, green.</summary>
        public LedFlag Read(object n, string game, int sectorCount, out int sectorYellowMask)
        {
            sectorYellowMask = 0;
            string name = Sim.S(Sim.Get(n, "Flag_Name"));
            if (!string.IsNullOrEmpty(name)) Log.InfoOnce("Flag_Name value seen: '" + name + "'");
            LedFlag text = FromText(name);

            bool yellow = Sim.B(Sim.Get(n, "Flag_Yellow"));
            LedFlag flag;
            if (Sim.B(Sim.Get(n, "Flag_Red"))) flag = LedFlag.Red;
            else if (Sim.B(Sim.Get(n, "Flag_Black"))) flag = LedFlag.Black;
            else if (text == LedFlag.SafetyCar || text == LedFlag.VirtualSafetyCar) flag = text;
            else if (yellow) flag = LedFlag.Yellow;
            else if (Sim.B(Sim.Get(n, "Flag_Blue"))) flag = LedFlag.Blue;
            else if (Sim.B(Sim.Get(n, "Flag_Checkered"))) flag = LedFlag.Checkered;
            else if (Sim.B(Sim.Get(n, "Flag_White"))) flag = LedFlag.White;
            else if (Sim.B(Sim.Get(n, "Flag_Green"))) flag = LedFlag.Green;
            else flag = LedFlag.None;

            var g = Sim.Graphics(n);
            if (g != null)
            {
                if (Sim.UsesSharedMemoryField(game)) LogRaw(g);   // EVO: numeric values of flag / global_flag are not documented yet
                if (Sim.Has(g, "globalYellow1") || Sim.Has(g, "globalYellow2") || Sim.Has(g, "globalYellow3"))
                {
                    if (Sim.B(Sim.Get(g, "globalYellow1"))) sectorYellowMask |= 1;
                    if (Sim.B(Sim.Get(g, "globalYellow2"))) sectorYellowMask |= 2;
                    if (Sim.B(Sim.Get(g, "globalYellow3"))) sectorYellowMask |= 4;
                    if (sectorYellowMask != 0 && flag == LedFlag.None) flag = LedFlag.Yellow;
                    return flag;
                }
            }
            if (yellow) sectorYellowMask = sectorCount == 2 ? 3 : 7;
            return flag;
        }

        /// <summary>Safety car / virtual safety car from the flag text. Whole words only: "sc", "vsc", "safety", "virtual".</summary>
        static LedFlag FromText(string name)
        {
            if (string.IsNullOrEmpty(name)) return LedFlag.None;
            string s = name.ToLowerInvariant();
            if (s.Contains("virtual") || HasWord(s, "vsc")) return LedFlag.VirtualSafetyCar;
            if (s.Contains("safety") || HasWord(s, "sc") || s.Contains("full course") || HasWord(s, "fcy")) return LedFlag.SafetyCar;
            return LedFlag.None;
        }

        static bool HasWord(string s, string word)
        {
            foreach (var w in s.Split(new[] { ' ', '_', '-', '/', ',', '.', ':', ';' }, StringSplitOptions.RemoveEmptyEntries))
                if (w == word) return true;
            return false;
        }

        static void LogRaw(object g)
        {
            var f = Sim.D(Sim.Get(g, "flag")); var gf = Sim.D(Sim.Get(g, "global_flag"));
            if (f.HasValue) Log.InfoOnce("AC EVO Graphics.flag value seen: " + f.Value.ToString("0", CultureInfo.InvariantCulture));
            if (gf.HasValue) Log.InfoOnce("AC EVO Graphics.global_flag value seen: " + gf.Value.ToString("0", CultureInfo.InvariantCulture));
        }
    }
}
