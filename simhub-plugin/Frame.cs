// Encoder for the UDP frame the Pico expects. The byte layout is defined (and tested) in
// firmware/src/telemetry.rs; keep this file in step with it. Little endian, version 3.
using System;
using System.Collections.Generic;

namespace Interlagos.SimHub
{
    public enum LedMode : byte { Position = 0, Field = 1, Flags = 2, Sectors = 3, Revs = 4 }

    public enum LedFlag : byte { None = 0, Green, Yellow, Red, Blue, White, Checkered, Black, SafetyCar, VirtualSafetyCar }

    /// <summary>Timing-screen colours: purple overall best, green personal best, yellow slower, red invalid.</summary>
    public enum SectorStatus : byte { None = 0, Purple, Green, Yellow, Red }

    public struct CarDot { public byte Id; public double Pct; public byte R, G, B; }

    public sealed class FrameWriter
    {
        public const int MaxPacket = 256, HeaderLen = 21, MaxCars = 32;

        public readonly byte[] Buf = new byte[MaxPacket];
        public int Length { get; private set; }
        byte seq;
        readonly float[] scratch = new float[1];   // BitConverter.GetBytes would allocate on every field

        /// <summary>Start a frame: the 21 byte header. Payload is appended with one of the Add methods.</summary>
        public void Begin(LedMode mode, bool inPit, int trackLenM, double lapPct, double speedKmh, int lap,
                          int sector, int sectorCount, double sector2Start, double sector3Start)
        {
            var b = Buf;
            b[0] = 3;
            b[1] = (byte)mode;
            b[2] = seq++;
            b[3] = (byte)(inPit ? 1 : 0);
            PutU16(4, trackLenM);
            PutF(6, lapPct);
            PutF(10, speedKmh);
            b[14] = (byte)(lap & 0xFF);
            b[15] = (byte)Math.Max(0, Math.Min(255, sector));
            b[16] = (byte)Math.Max(0, Math.Min(3, sectorCount));
            PutU16(17, sector2Start > 0 ? U16(sector2Start) : 0);   // 0 = unknown
            PutU16(19, sector3Start > 0 ? U16(sector3Start) : 0);
            Length = HeaderLen;
        }

        /// <summary>Field mode: a car count, then 6 bytes per car (id, lap fraction u16, r, g, b).</summary>
        public void AddField(List<CarDot> cars)
        {
            int n = Math.Min(cars.Count, MaxCars);
            Buf[Length++] = (byte)n;
            for (int i = 0; i < n; i++)
            {
                var c = cars[i];
                Buf[Length++] = c.Id;
                PutU16(Length, U16(c.Pct)); Length += 2;
                Buf[Length++] = c.R; Buf[Length++] = c.G; Buf[Length++] = c.B;
            }
        }

        /// <summary>Flags mode: the flag, then a bit mask of sectors under yellow (bit 0 = sector 1).</summary>
        public void AddFlags(LedFlag flag, int sectorYellowMask)
        {
            Buf[Length++] = (byte)flag;
            Buf[Length++] = (byte)(sectorYellowMask & 0xFF);
        }

        /// <summary>Sectors mode: sector 1..3, then the whole lap.</summary>
        public void AddSectors(SectorStatus s1, SectorStatus s2, SectorStatus s3, SectorStatus lap)
        {
            Buf[Length++] = (byte)s1; Buf[Length++] = (byte)s2; Buf[Length++] = (byte)s3; Buf[Length++] = (byte)lap;
        }

        /// <summary>Revs mode: the rev-light level, 0 (lights off) to 255 (every light lit).</summary>
        public void AddRevs(double level)
        {
            if (double.IsNaN(level)) level = 0;
            Buf[Length++] = (byte)(Math.Max(0, Math.Min(1, level)) * 255.0 + 0.5);
        }

        void PutU16(int off, int v)
        {
            if (v < 0) v = 0;
            if (v > 65535) v = 65535;
            Buf[off] = (byte)(v & 0xFF);
            Buf[off + 1] = (byte)(v >> 8);
        }

        void PutF(int off, double v)
        {
            scratch[0] = double.IsNaN(v) || double.IsInfinity(v) ? 0f : (float)v;
            Buffer.BlockCopy(scratch, 0, Buf, off, 4);   // x86/x64 Windows is little endian, as the protocol is
        }

        static int U16(double v)
        {
            if (double.IsNaN(v)) return 0;
            if (v < 0) v = 0;
            if (v > 1) v = 1;
            return (int)(v * 65535.0 + 0.5);
        }
    }
}
