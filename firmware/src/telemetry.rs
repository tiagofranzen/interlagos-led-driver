//! Frame sent from the PC (SimHub plugin) to the Pico over UDP, one per update.
//!
//! Fixed little-endian layout, hand-rolled so any language can produce it (no
//! postcard, no variable-length integers). One packet is at most
//! [`MAX_PACKET_SIZE`] bytes. The plugin picks the mode; the Pico renders
//! whatever arrives.
//!
//! Header, always present ([`HEADER_LEN`] bytes):
//!
//! | offset | size | type | field          | notes                                   |
//! |--------|------|------|----------------|-----------------------------------------|
//! | 0      | 1    | u8   | version        | [`PROTOCOL_VERSION`]                    |
//! | 1      | 1    | u8   | mode           | [`Mode`]                                |
//! | 2      | 1    | u8   | seq            | wraps; older packets are dropped        |
//! | 3      | 1    | u8   | state          | bit 0: player is in the pit lane        |
//! | 4      | 2    | u16  | track_len_m    | metres, 0 = unknown                     |
//! | 6      | 4    | f32  | lap_pct        | 0.0 ..= 1.0, player                     |
//! | 10     | 4    | f32  | speed_kmh      | player                                  |
//! | 14     | 1    | u8   | lap            | wraps after 255                         |
//! | 15     | 1    | u8   | sector         | current sector, 0-based                 |
//! | 16     | 1    | u8   | sector_count   | 2 or 3, 0 = unknown                     |
//! | 17     | 2    | u16  | sector2_start  | lap fraction * 65535, 0 = unknown       |
//! | 19     | 2    | u16  | sector3_start  | lap fraction * 65535, 0 = unknown       |
//!
//! Payload by mode, directly after the header:
//!
//! * `Position`: none.
//! * `Field`: `u8` car count, then per car 6 bytes: `u8` id (stable per car),
//!   `u16` lap fraction * 65535, `u8` r, `u8` g, `u8` b. The player is not listed.
//! * `Flags`: `u8` [`Flag`], `u8` bit mask of sectors under yellow (bit 0 = sector 1).
//! * `Sectors`: three `u8` [`SectorStatus`] (sector 1..3), then one for the lap.
//! * `Revs`: `u8` rev-light level, 0 = lights off, 255 = every light lit (the car's own rev bar).
//!
//! Colours are chosen by the plugin (the Hideous dashboard map uses the same
//! palette), so the Pico never needs to know about cars or classes.

use heapless::Vec;

/// UDP port the Pico listens on.
pub const UDP_PORT: u16 = 5005;

/// UDP port for manually lighting a single LED, e.g. to count the LEDs on a strip.
///
/// The packet is the LED index as ASCII decimal text (0-based, surrounding
/// whitespace ignored), so it can be sent by hand:
///
/// ```text
/// echo 12 | nc -u -w1 <pico-ip> 5006
/// ```
///
/// The Pico replies with a short text message saying whether it worked. The LED
/// stays lit until another index or a telemetry packet arrives.
pub const LED_TEST_PORT: u16 = 5006;

pub const PROTOCOL_VERSION: u8 = 3;
/// Most cars one `Field` packet can carry.
pub const MAX_CARS: usize = 32;
pub const HEADER_LEN: usize = 21;
const CAR_LEN: usize = 6;
/// Size of the largest packet we accept.
pub const MAX_PACKET_SIZE: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Only the player, smoothed.
    Position,
    /// Every car as a dot in its own colour.
    Field,
    /// Track and sector flags.
    Flags,
    /// Sector times in timing-screen colours.
    Sectors,
    /// The player's comet in rev-light colours (green, yellow, red).
    Revs,
}

impl Mode {
    fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Mode::Position,
            1 => Mode::Field,
            2 => Mode::Flags,
            3 => Mode::Sectors,
            4 => Mode::Revs,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    None,
    Green,
    Yellow,
    Red,
    Blue,
    White,
    Checkered,
    Black,
    /// Safety car or full course yellow.
    SafetyCar,
    /// Virtual safety car.
    VirtualSafetyCar,
}

impl Flag {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Flag::Green,
            2 => Flag::Yellow,
            3 => Flag::Red,
            4 => Flag::Blue,
            5 => Flag::White,
            6 => Flag::Checkered,
            7 => Flag::Black,
            8 => Flag::SafetyCar,
            9 => Flag::VirtualSafetyCar,
            _ => Flag::None,
        }
    }
}

/// How a sector (or the whole lap) compares, as on an F1 timing screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectorStatus {
    /// Not driven yet this lap.
    None,
    /// Best of everybody: purple.
    Purple,
    /// Personal best: green.
    Green,
    /// Slower than the personal best: yellow.
    Yellow,
    /// Invalid (lap deleted, track limits): red.
    Red,
}

impl SectorStatus {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => SectorStatus::Purple,
            2 => SectorStatus::Green,
            3 => SectorStatus::Yellow,
            4 => SectorStatus::Red,
            _ => SectorStatus::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Car {
    pub id: u8,
    pub lap_pct: f32,
    pub rgb: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Position,
    Field(Vec<Car, MAX_CARS>),
    Flags { flag: Flag, sector_yellow: u8 },
    Sectors { sectors: [SectorStatus; 3], lap: SectorStatus },
    /// Rev-light level, 0 ..= 255.
    Revs(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub seq: u8,
    pub in_pit: bool,
    pub track_len_m: u16,
    pub lap_pct: f32,
    pub speed_kmh: f32,
    pub lap: u8,
    pub sector: u8,
    pub sector_count: u8,
    /// Where sectors 2 and 3 start, as lap fractions. `None` when unknown.
    pub sector2_start: Option<f32>,
    pub sector3_start: Option<f32>,
    pub payload: Payload,
}

#[cfg(not(target_os = "none"))]
fn pct_to_u16(p: f32) -> u16 {
    (p.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

fn u16_to_pct(v: u16) -> f32 {
    v as f32 / 65535.0
}

impl Frame {
    /// Parse a packet. `None` for anything malformed, of another version, or
    /// carrying a non-finite position.
    pub fn decode(b: &[u8]) -> Option<Frame> {
        if b.len() < HEADER_LEN || b[0] != PROTOCOL_VERSION {
            return None;
        }
        let f32_at = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let (lap_pct, speed_kmh) = (f32_at(6), f32_at(10));
        if !lap_pct.is_finite() || !speed_kmh.is_finite() {
            return None;
        }
        let rest = &b[HEADER_LEN..];
        let payload = match Mode::from_u8(b[1])? {
            Mode::Position => Payload::Position,
            Mode::Field => {
                let n = *rest.first()? as usize;
                let cars = rest.get(1..1 + n * CAR_LEN)?;
                let mut list = Vec::new();
                for c in cars.chunks_exact(CAR_LEN).take(MAX_CARS) {
                    let pct = u16_to_pct(u16::from_le_bytes([c[1], c[2]]));
                    // Cannot fail: at most MAX_CARS items.
                    let _ = list.push(Car { id: c[0], lap_pct: pct, rgb: [c[3], c[4], c[5]] });
                }
                Payload::Field(list)
            }
            Mode::Flags => Payload::Flags {
                flag: Flag::from_u8(*rest.first()?),
                sector_yellow: *rest.get(1)?,
            },
            Mode::Sectors => {
                let s = rest.get(..4)?;
                Payload::Sectors {
                    sectors: [
                        SectorStatus::from_u8(s[0]),
                        SectorStatus::from_u8(s[1]),
                        SectorStatus::from_u8(s[2]),
                    ],
                    lap: SectorStatus::from_u8(s[3]),
                }
            }
            Mode::Revs => Payload::Revs(*rest.first()?),
        };
        let start = |v: u16| (v != 0).then(|| u16_to_pct(v));
        Some(Frame {
            seq: b[2],
            in_pit: b[3] & 1 != 0,
            track_len_m: u16_at(4),
            lap_pct,
            speed_kmh,
            lap: b[14],
            sector: b[15],
            sector_count: b[16],
            sector2_start: start(u16_at(17)),
            sector3_start: start(u16_at(19)),
            payload,
        })
    }

    /// Write the packet into `out`, returning its length. Used by the test
    /// sender; the plugin has its own C# encoder for the same layout.
    #[cfg(not(target_os = "none"))]
    pub fn encode(&self, out: &mut [u8; MAX_PACKET_SIZE]) -> usize {
        let (mode, payload): (u8, std::vec::Vec<u8>) = match &self.payload {
            Payload::Position => (0, vec![]),
            Payload::Field(cars) => {
                let mut p = vec![cars.len() as u8];
                for c in cars {
                    p.push(c.id);
                    p.extend_from_slice(&pct_to_u16(c.lap_pct).to_le_bytes());
                    p.extend_from_slice(&c.rgb);
                }
                (1, p)
            }
            Payload::Flags { flag, sector_yellow } => (2, vec![*flag as u8, *sector_yellow]),
            Payload::Sectors { sectors, lap } => {
                (3, sectors.iter().chain([lap]).map(|s| *s as u8).collect())
            }
            Payload::Revs(level) => (4, vec![*level]),
        };
        let mut v = std::vec::Vec::with_capacity(HEADER_LEN + payload.len());
        v.extend_from_slice(&[PROTOCOL_VERSION, mode, self.seq, self.in_pit as u8]);
        v.extend_from_slice(&self.track_len_m.to_le_bytes());
        v.extend_from_slice(&self.lap_pct.to_le_bytes());
        v.extend_from_slice(&self.speed_kmh.to_le_bytes());
        v.extend_from_slice(&[self.lap, self.sector, self.sector_count]);
        v.extend_from_slice(&self.sector2_start.map_or(0, pct_to_u16).to_le_bytes());
        v.extend_from_slice(&self.sector3_start.map_or(0, pct_to_u16).to_le_bytes());
        v.extend_from_slice(&payload);
        out[..v.len()].copy_from_slice(&v);
        v.len()
    }
}

#[cfg(all(test, not(target_os = "none")))]
pub mod tests {
    use super::*;

    fn frame(payload: Payload) -> Frame {
        Frame {
            seq: 9,
            in_pit: true,
            track_len_m: 4309,
            lap_pct: 0.25,
            speed_kmh: 123.5,
            lap: 7,
            sector: 1,
            sector_count: 3,
            sector2_start: Some(0.33),
            sector3_start: Some(0.66),
            payload,
        }
    }

    /// Equal, allowing for car positions stored as 16-bit fractions of a lap.
    pub fn same_payload(a: &Payload, b: &Payload) -> bool {
        match (a, b) {
            (Payload::Field(x), Payload::Field(y)) => {
                x.len() == y.len()
                    && x.iter().zip(y).all(|(p, q)| {
                        p.id == q.id && p.rgb == q.rgb && (p.lap_pct - q.lap_pct).abs() < 1.0 / 65535.0
                    })
            }
            _ => a == b,
        }
    }

    fn round_trip(f: &Frame) -> Frame {
        let mut buf = [0u8; MAX_PACKET_SIZE];
        let n = f.encode(&mut buf);
        Frame::decode(&buf[..n]).expect("decodes")
    }

    #[test]
    fn header_has_the_documented_layout() {
        let mut buf = [0u8; MAX_PACKET_SIZE];
        let n = frame(Payload::Position).encode(&mut buf);
        assert_eq!(n, HEADER_LEN);
        assert_eq!(&buf[..6], &[3, 0, 9, 1, 0xD5, 0x10]); // 4309 = 0x10D5
        assert_eq!(&buf[6..10], &0.25f32.to_le_bytes());
        assert_eq!(&buf[10..14], &123.5f32.to_le_bytes());
        assert_eq!(&buf[14..17], &[7, 1, 3]);
    }

    #[test]
    fn every_mode_round_trips() {
        let mut cars = Vec::new();
        cars.push(Car { id: 3, lap_pct: 0.5, rgb: [1, 2, 3] }).unwrap();
        cars.push(Car { id: 4, lap_pct: 0.999, rgb: [255, 0, 9] }).unwrap();
        for p in [
            Payload::Position,
            Payload::Field(cars),
            Payload::Flags { flag: Flag::Yellow, sector_yellow: 0b101 },
            Payload::Sectors {
                sectors: [SectorStatus::Purple, SectorStatus::Green, SectorStatus::None],
                lap: SectorStatus::Red,
            },
            Payload::Revs(200),
        ] {
            let f = frame(p);
            let g = round_trip(&f);
            assert!(same_payload(&g.payload, &f.payload), "{:?} vs {:?}", g.payload, f.payload);
            assert!(g.in_pit && g.lap == 7 && g.sector == 1 && g.seq == 9);
            assert!((g.sector2_start.unwrap() - 0.33).abs() < 1e-4);
        }
    }

    #[test]
    fn rejects_bad_packets() {
        let mut buf = [0u8; MAX_PACKET_SIZE];
        let n = frame(Payload::Flags { flag: Flag::Red, sector_yellow: 0 }).encode(&mut buf);
        assert!(Frame::decode(&buf[..n - 1]).is_none(), "truncated payload");
        assert!(Frame::decode(&buf[..HEADER_LEN - 1]).is_none(), "truncated header");
        buf[0] = 1;
        assert!(Frame::decode(&buf[..n]).is_none(), "wrong version");
        buf[0] = PROTOCOL_VERSION;
        buf[1] = 99;
        assert!(Frame::decode(&buf[..n]).is_none(), "unknown mode");
        buf[1] = 2;
        buf[6..10].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Frame::decode(&buf[..n]).is_none(), "NaN position");
    }
}
