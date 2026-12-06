// One colour per car, shared by the LED strip and the Hideous dashboard map.
//
// MIRRORED in Hideous-dashboard (plugin/CarColour.cs). Keep the palette, the key rule and the hash identical,
// otherwise a car has one colour on the strip and another on the map.
//
// Rule: with more than one car class on track the class colour is used (CarClassColor, "#AARRGGBB" or "#RRGGBB").
// Otherwise the colour comes from an 11 colour palette, picked by FNV-1a (32 bit) of the UTF-8 bytes of the car's key,
// modulo 11. Key = car number if there is one, else the driver name, else the decimal slot index.
// Blue and white are left out of the palette: the strip uses them for your own car.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace Interlagos.SimHub
{
    public static class CarColours
    {
        static readonly byte[][] Palette =
        {
            new byte[] { 255, 0, 0 }, new byte[] { 255, 110, 0 }, new byte[] { 255, 220, 0 }, new byte[] { 140, 255, 0 },
            new byte[] { 0, 200, 40 }, new byte[] { 0, 220, 160 }, new byte[] { 0, 200, 255 }, new byte[] { 70, 60, 255 },
            new byte[] { 150, 0, 255 }, new byte[] { 255, 0, 200 }, new byte[] { 255, 100, 160 },
        };

        static readonly Dictionary<string, int> indexOfKey = new Dictionary<string, int>();

        /// <summary>Colour for a car. useClass is true when more than one class is on track.</summary>
        public static void Pick(string key, string classColour, bool useClass, out byte r, out byte g, out byte b)
        {
            if (useClass && TryParseHex(classColour, out r, out g, out b)) return;
            int i;
            if (!indexOfKey.TryGetValue(key, out i))
            {
                uint h = 2166136261;
                unchecked { foreach (byte x in Encoding.UTF8.GetBytes(key)) { h ^= x; h *= 16777619; } }
                i = (int)(h % (uint)Palette.Length);
                if (indexOfKey.Count > 500) indexOfKey.Clear();
                indexOfKey[key] = i;
            }
            r = Palette[i][0]; g = Palette[i][1]; b = Palette[i][2];
        }

        static bool TryParseHex(string s, out byte r, out byte g, out byte b)
        {
            r = g = b = 0;
            if (string.IsNullOrEmpty(s)) return false;
            s = s.Trim().TrimStart('#');
            if (s.Length == 8) s = s.Substring(2);   // drop the alpha
            if (s.Length != 6) return false;
            int v;
            if (!int.TryParse(s, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out v)) return false;
            r = (byte)((v >> 16) & 0xFF); g = (byte)((v >> 8) & 0xFF); b = (byte)(v & 0xFF);
            return true;
        }
    }
}
