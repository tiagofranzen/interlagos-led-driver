//! Simulated telemetry sender.
//!
//! Drives a virtual car around a track and sends the same UDP frames the Pico
//! expects from SimHub, so the LED strip can be tested without running a game.
//!
//! Usage: interlagos-telemetry-sender <pico-ip> [--mode MODE] [--port N] [--rate HZ] [--lap-time SECS]
//! Modes: position (default), field, flags, sectors, revs.

// Single source of truth for the packet format, shared with the firmware. The
// smoothing and rendering modules come along so `cargo test` here covers them.
#[path = "../../firmware/src/telemetry.rs"]
#[allow(dead_code)]
mod telemetry;
#[path = "../../firmware/src/tracker.rs"]
#[allow(dead_code)]
mod tracker;
#[path = "../../firmware/src/render.rs"]
#[allow(dead_code)]
mod render;

use std::f32::consts::TAU;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant};

use telemetry::{Car, Flag, Frame, Payload, SectorStatus, MAX_PACKET_SIZE, UDP_PORT};

/// Interlagos lap length in metres.
const TRACK_LENGTH_M: f32 = 4309.0;
const MIN_SPEED_KMH: f32 = 90.0;
const MAX_SPEED_KMH: f32 = 290.0;
/// Where sectors 2 and 3 start (made up, roughly thirds).
const SECTOR2_START: f32 = 0.31;
const SECTOR3_START: f32 = 0.67;
/// Colours for the simulated field, as the plugin's palette would pick them.
const FIELD_COLOURS: [[u8; 3]; 6] = [
    [255, 0, 0],
    [255, 110, 0],
    [0, 200, 40],
    [0, 200, 255],
    [150, 0, 255],
    [255, 0, 200],
];

#[derive(Clone, Copy, PartialEq)]
enum SimMode {
    Position,
    Field,
    Flags,
    Sectors,
    Revs,
}

struct Options {
    pico_ip: String,
    port: u16,
    rate_hz: f32,
    mode: SimMode,
    /// Approximate lap time, used to scale the simulated speed.
    lap_time_s: f32,
}

fn usage() -> ! {
    eprintln!(
        "Usage: interlagos-telemetry-sender <pico-ip> [--mode MODE] [--port N] [--rate HZ] [--lap-time SECS]"
    );
    eprintln!("  --mode      position (default), field, flags, sectors or revs");
    eprintln!("  --port      UDP port on the Pico (default {UDP_PORT})");
    eprintln!("  --rate      packets per second (default 60)");
    eprintln!("  --lap-time  simulated lap time in seconds (default 70)");
    exit(2);
}

fn parse_args() -> Options {
    let mut args = std::env::args().skip(1);
    let mut options = Options {
        pico_ip: String::new(),
        port: UDP_PORT,
        rate_hz: 60.0,
        mode: SimMode::Position,
        lap_time_s: 70.0,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => options.port = value(&mut args, &arg),
            "--rate" => options.rate_hz = value(&mut args, &arg),
            "--lap-time" => options.lap_time_s = value(&mut args, &arg),
            "--mode" => {
                options.mode = match value::<String>(&mut args, &arg).as_str() {
                    "position" => SimMode::Position,
                    "field" => SimMode::Field,
                    "flags" => SimMode::Flags,
                    "sectors" => SimMode::Sectors,
                    "revs" => SimMode::Revs,
                    other => {
                        eprintln!("Unknown mode: {other}");
                        usage();
                    }
                }
            }
            "-h" | "--help" => usage(),
            _ if arg.starts_with('-') => {
                eprintln!("Unknown option: {arg}");
                usage();
            }
            _ if options.pico_ip.is_empty() => options.pico_ip = arg,
            _ => usage(),
        }
    }

    if options.pico_ip.is_empty() || options.rate_hz <= 0.0 || options.lap_time_s <= 0.0 {
        usage();
    }
    options
}

fn value<T: std::str::FromStr>(args: &mut impl Iterator<Item = String>, name: &str) -> T {
    args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
        eprintln!("Missing or invalid value for {name}");
        usage();
    })
}

/// Speed at a position on the lap: three fast sections and three slow corners.
fn profile_kmh(lap_pct: f32) -> f32 {
    let wave = (lap_pct * 3.0 * TAU).sin() * 0.5 + 0.5; // 0.0 ..= 1.0
    MIN_SPEED_KMH + wave * (MAX_SPEED_KMH - MIN_SPEED_KMH)
}

/// A car that speeds up and slows down around the lap.
struct Driver {
    lap_pct: f32,
    lap: u8,
    /// Scales speed so one lap takes roughly `lap_time_s`.
    speed_scale: f32,
}

impl Driver {
    fn new(lap_time_s: f32) -> Self {
        // Time to drive one lap with the unscaled profile. The car spends longer
        // in the slow sections, so this is not simply length / average speed.
        const STEPS: usize = 10_000;
        let unscaled_lap_time_s: f32 = (0..STEPS)
            .map(|i| {
                let speed_ms = profile_kmh((i as f32 + 0.5) / STEPS as f32) / 3.6;
                TRACK_LENGTH_M / STEPS as f32 / speed_ms
            })
            .sum();
        Self {
            lap_pct: 0.0,
            lap: 1,
            speed_scale: unscaled_lap_time_s / lap_time_s,
        }
    }

    fn speed_kmh(&self) -> f32 {
        profile_kmh(self.lap_pct) * self.speed_scale
    }

    fn step(&mut self, dt_s: f32) {
        self.lap_pct += self.speed_kmh() / 3.6 * dt_s / TRACK_LENGTH_M;
        while self.lap_pct >= 1.0 {
            self.lap_pct -= 1.0;
            self.lap = self.lap.wrapping_add(1);
        }
    }
}

/// Build the frame for `mode` at simulated time `t_s`.
fn build_frame(mode: SimMode, seq: u8, driver: &Driver, lap_time_s: f32, t_s: f32) -> Frame {
    let payload = match mode {
        SimMode::Position => Payload::Position,
        SimMode::Field => {
            let mut cars = heapless::Vec::new();
            for (i, rgb) in FIELD_COLOURS.iter().enumerate() {
                // Each car laps at its own pace, spread around the track.
                let pace = 1.0 + 0.03 * (i as f32 - 2.0);
                let pct = (i as f32 / FIELD_COLOURS.len() as f32 + t_s / lap_time_s * pace).fract();
                let _ = cars.push(Car { id: i as u8, lap_pct: pct, rgb: *rgb });
            }
            Payload::Field(cars)
        }
        SimMode::Flags => {
            // Change flag every 4 s, with a yellow in sector 2 only in between.
            let steps = [Flag::None, Flag::Green, Flag::Yellow, Flag::Blue, Flag::Red, Flag::White,
                Flag::Checkered, Flag::SafetyCar, Flag::VirtualSafetyCar];
            let step = (t_s / 4.0) as usize % (steps.len() + 1);
            match steps.get(step) {
                Some(flag) => Payload::Flags { flag: *flag, sector_yellow: 0 },
                None => Payload::Flags { flag: Flag::None, sector_yellow: 0b010 },
            }
        }
        SimMode::Sectors => {
            // Fill the sectors in as the lap progresses, restarting every lap.
            let sector = sector_of(driver.lap_pct);
            let lap = (driver.lap % 4) as usize; // a different outcome each lap
            let result = [SectorStatus::Purple, SectorStatus::Green, SectorStatus::Yellow, SectorStatus::Red][lap];
            let mut sectors = [SectorStatus::None; 3];
            for (i, s) in sectors.iter_mut().enumerate().take(sector) {
                *s = if i == 1 { SectorStatus::Green } else { result };
            }
            Payload::Sectors { sectors, lap: if sector == 2 { result } else { SectorStatus::None } }
        }
        SimMode::Revs => {
            // Rev lights follow the speed profile: up on the straights, down in the corners,
            // with a short run at the limiter at the top.
            let wave = (driver.speed_kmh() - MIN_SPEED_KMH * driver.speed_scale)
                / ((MAX_SPEED_KMH - MIN_SPEED_KMH) * driver.speed_scale);
            Payload::Revs(((wave.clamp(0.0, 1.0) * 1.1).min(1.0) * 255.0) as u8)
        }
    };
    Frame {
        seq,
        in_pit: false,
        track_len_m: TRACK_LENGTH_M as u16,
        lap_pct: driver.lap_pct,
        speed_kmh: driver.speed_kmh(),
        lap: driver.lap,
        sector: sector_of(driver.lap_pct) as u8,
        sector_count: 3,
        sector2_start: Some(SECTOR2_START),
        sector3_start: Some(SECTOR3_START),
        payload,
    }
}

fn sector_of(lap_pct: f32) -> usize {
    if lap_pct >= SECTOR3_START {
        2
    } else if lap_pct >= SECTOR2_START {
        1
    } else {
        0
    }
}

fn main() {
    let options = parse_args();
    let target = format!("{}:{}", options.pico_ip, options.port);

    let socket = UdpSocket::bind("0.0.0.0:0").expect("could not open a UDP socket");
    socket
        .connect(&target)
        .unwrap_or_else(|e| panic!("invalid Pico address {target}: {e}"));

    println!(
        "Sending {} frames to {target} at {} Hz, ~{} s laps. Ctrl+C to stop.",
        match options.mode {
            SimMode::Position => "position",
            SimMode::Field => "field",
            SimMode::Flags => "flags",
            SimMode::Sectors => "sectors",
            SimMode::Revs => "revs",
        },
        options.rate_hz,
        options.lap_time_s
    );

    let interval = Duration::from_secs_f32(1.0 / options.rate_hz);
    let mut driver = Driver::new(options.lap_time_s);
    let mut buffer = [0u8; MAX_PACKET_SIZE];
    let start = Instant::now();
    let mut last = start;
    let mut last_report = start;
    let mut seq = 0u8;
    let mut send_failing = false;

    loop {
        let now = Instant::now();
        driver.step((now - last).as_secs_f32());
        last = now;

        let frame = build_frame(
            options.mode,
            seq,
            &driver,
            options.lap_time_s,
            (now - start).as_secs_f32(),
        );
        seq = seq.wrapping_add(1);
        let len = frame.encode(&mut buffer);
        match socket.send(&buffer[..len]) {
            Ok(_) => {
                if send_failing {
                    println!("Pico reachable again, sending resumed");
                    send_failing = false;
                }
            }
            Err(e) => {
                // Report once when the link goes down, not for every packet.
                // "Host is down" usually means the Pico is not answering ARP.
                if !send_failing {
                    eprintln!("send failed: {e}. Retrying every packet until the Pico responds...");
                    send_failing = true;
                }
            }
        }

        if last_report.elapsed() >= Duration::from_secs(1) {
            println!(
                "lap {:>3}  position {:>5.1}%  speed {:>5.1} km/h  ({len} bytes)",
                driver.lap,
                driver.lap_pct * 100.0,
                driver.speed_kmh()
            );
            last_report = Instant::now();
        }

        sleep(interval.saturating_sub(now.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn car_completes_a_lap_in_about_the_requested_time() {
        let mut driver = Driver::new(70.0);
        let dt = 0.01;
        let mut elapsed = 0.0;
        while driver.lap == 1 {
            driver.step(dt);
            assert!((0.0..1.0).contains(&driver.lap_pct));
            elapsed += dt;
        }
        assert!((elapsed - 70.0).abs() < 5.0, "lap took {elapsed} s");
    }

    #[test]
    fn every_simulated_mode_fits_in_one_packet_and_decodes() {
        let driver = Driver::new(70.0);
        for mode in [SimMode::Position, SimMode::Field, SimMode::Flags, SimMode::Sectors, SimMode::Revs] {
            let frame = build_frame(mode, 1, &driver, 70.0, 5.0);
            let mut buffer = [0u8; MAX_PACKET_SIZE];
            let len = frame.encode(&mut buffer);
            let decoded = Frame::decode(&buffer[..len]).unwrap();
            assert!(telemetry::tests::same_payload(&decoded.payload, &frame.payload));
        }
    }
}
