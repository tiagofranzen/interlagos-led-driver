//! Over-the-air update image: the header the client sends, the checks the Pico
//! makes before it writes anything, and the checksum. Plain code with no
//! embassy dependencies, so the sender crate compiles it for tests and for the
//! `ota` upload tool (single source of truth for the format).
//!
//! The client opens a TCP connection to [`OTA_PORT`] and sends, in this order:
//!
//! | offset | size | field                                              |
//! |--------|------|----------------------------------------------------|
//! | 0      | 4    | magic `OTA1`                                       |
//! | 4      | 4    | image length in bytes, u32 little endian           |
//! | 8      | 4    | CRC-32 of the image (IEEE), u32 little endian      |
//! | 12     | 32   | shared secret, zero padded (`OTA_TOKEN` at build)  |
//! | 44     | len  | the image: the application as a raw binary         |
//!
//! The Pico answers with one text line, `ok ...` or `error ...`, and reboots
//! into the new image after an `ok`.

/// TCP port the Pico listens on for updates.
pub const OTA_PORT: u16 = 5007;
pub const MAGIC: [u8; 4] = *b"OTA1";
pub const TOKEN_LEN: usize = 32;
pub const HEADER_LEN: usize = 12 + TOKEN_LEN;

/// RAM on the RP2040: a valid initial stack pointer points into it.
const RAM_START: u32 = 0x2000_0000;
const RAM_END: u32 = 0x2004_2000;

#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    pub len: u32,
    pub crc: u32,
    pub token: [u8; TOKEN_LEN],
}

impl Header {
    pub fn parse(b: &[u8; HEADER_LEN], max_len: u32) -> Result<Header, &'static str> {
        if b[..4] != MAGIC {
            return Err("not an update (bad magic)");
        }
        let len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let crc = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        if len < 8 || len > max_len {
            return Err("image size does not fit the update slot");
        }
        let mut token = [0u8; TOKEN_LEN];
        token.copy_from_slice(&b[12..]);
        Ok(Header { len, crc, token })
    }

    #[cfg(not(target_os = "none"))]
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[..4].copy_from_slice(&MAGIC);
        b[4..8].copy_from_slice(&self.len.to_le_bytes());
        b[8..12].copy_from_slice(&self.crc.to_le_bytes());
        b[12..].copy_from_slice(&self.token);
        b
    }
}

/// The secret as sent on the wire: zero padded to [`TOKEN_LEN`]. `None` when too long.
pub fn pad_token(token: &[u8]) -> Option<[u8; TOKEN_LEN]> {
    if token.is_empty() || token.len() > TOKEN_LEN {
        return None;
    }
    let mut padded = [0u8; TOKEN_LEN];
    padded[..token.len()].copy_from_slice(token);
    Some(padded)
}

/// Compare without stopping at the first difference.
pub fn token_matches(a: &[u8; TOKEN_LEN], b: &[u8; TOKEN_LEN]) -> bool {
    a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// First two words of an application image are its initial stack pointer and
/// reset vector. Refusing anything else stops a wrong file (an ELF, a binary
/// linked for another address, a text file) from replacing a working image.
pub fn check_vectors(first: &[u8], active_start: u32, active_end: u32) -> Result<(), &'static str> {
    if first.len() < 8 {
        return Err("image too short");
    }
    let sp = u32::from_le_bytes([first[0], first[1], first[2], first[3]]);
    let reset = u32::from_le_bytes([first[4], first[5], first[6], first[7]]);
    if !(RAM_START..=RAM_END).contains(&sp) || sp % 4 != 0 {
        return Err("not an application image (bad stack pointer)");
    }
    if reset & 1 == 0 || !(active_start..active_end).contains(&(reset & !1)) {
        return Err("image is linked for another flash address");
    }
    Ok(())
}

/// CRC-32 (IEEE 802.3, as in zlib), computed a byte at a time as the data arrives.
pub struct Crc32(u32);

impl Crc32 {
    pub const fn new() -> Self {
        Crc32(0xFFFF_FFFF)
    }

    pub fn update(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 ^= byte as u32;
            for _ in 0..8 {
                self.0 = if self.0 & 1 != 0 { (self.0 >> 1) ^ 0xEDB8_8320 } else { self.0 >> 1 };
            }
        }
    }

    pub fn finish(&self) -> u32 {
        !self.0
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        let mut crc = Crc32::new();
        crc.update(b"1234");
        crc.update(b"56789");
        assert_eq!(crc.finish(), 0xCBF4_3926);
    }

    #[test]
    fn header_round_trips_and_is_44_bytes() {
        let header = Header { len: 381_584, crc: 0xDEAD_BEEF, token: pad_token(b"secret").unwrap() };
        let bytes = header.encode();
        assert_eq!(bytes.len(), 44);
        assert_eq!(&bytes[..4], b"OTA1");
        assert_eq!(Header::parse(&bytes, 655_360).unwrap(), header);
    }

    #[test]
    fn header_rejects_bad_magic_and_bad_sizes() {
        let good = Header { len: 100, crc: 0, token: [0; TOKEN_LEN] }.encode();
        let mut bad = good;
        bad[0] = b'X';
        assert!(Header::parse(&bad, 1000).is_err());
        assert!(Header::parse(&good, 99).is_err(), "bigger than the slot");
        let empty = Header { len: 0, crc: 0, token: [0; TOKEN_LEN] }.encode();
        assert!(Header::parse(&empty, 1000).is_err());
    }

    #[test]
    fn token_comparison() {
        let a = pad_token(b"abc").unwrap();
        assert!(token_matches(&a, &pad_token(b"abc").unwrap()));
        assert!(!token_matches(&a, &pad_token(b"abd").unwrap()));
        assert!(pad_token(&[b'x'; 33]).is_none());
        assert!(pad_token(b"").is_none());
    }

    #[test]
    fn vectors_must_point_into_the_application_slot() {
        let image = |sp: u32, reset: u32| {
            let mut v = sp.to_le_bytes().to_vec();
            v.extend_from_slice(&reset.to_le_bytes());
            v
        };
        let (start, end) = (0x1000_7000, 0x1009_7000);
        assert!(check_vectors(&image(0x2004_2000, 0x1000_71C1), start, end).is_ok());
        assert!(check_vectors(&image(0x1000_0000, 0x1000_71C1), start, end).is_err(), "sp in flash");
        assert!(check_vectors(&image(0x2004_2000, 0x1000_01C1), start, end).is_err(), "linked at 0x10000100");
        assert!(check_vectors(&image(0x2004_2000, 0x1000_71C0), start, end).is_err(), "no thumb bit");
        assert!(check_vectors(b"\x7fELF", start, end).is_err(), "too short / an ELF");
    }
}
