//! What the strip shows while frames are arriving: scene state and drawing.
//!
//! `Scene::apply` takes a decoded frame, `Scene::step` advances the smoothing
//! once per rendered frame, and `Scene::draw` paints the strip for the current
//! mode. Everything is a function of the exact (fractional) positions, so
//! nothing jumps when a position crosses into the next pixel.

use smart_leds::RGB8;

use crate::telemetry::{Flag, Frame, Mode, Payload, SectorStatus, MAX_CARS};
use crate::tracker::{floor, Tracker};

/// Number of addressable pixels on the strip (data line on GPIO 10). Each pixel
/// drives a group of three physical LEDs, so 31 pixels are 93 physical LEDs.
pub const NUM_LEDS: usize = 31;
/// Peak value of each colour channel. 90 LEDs at full white can draw over 5 A,
/// so keep this low unless the strip has its own power supply.
pub const MAX_BRIGHTNESS: u8 = 40;

/// How far the player's comet trails behind it, and glows ahead of it, in pixels.
const TAIL_PIXELS: f32 = 2.0;
const AHEAD_PIXELS: f32 = 1.0;
/// Other cars are plain dots, this many pixels wide on each side.
const DOT_RADIUS: f32 = 1.0;
/// The player's car is drawn in white; the pit lane dims it.
const PLAYER_RGB: [u8; 3] = [255, 255, 255];
const PIT_GAIN: f32 = 0.25;
/// Revs mode: the comet grows from `TAIL_PIXELS` at idle to this many pixels at the limiter.
const REV_TRAIL_PIXELS: f32 = 12.0;
/// Time constant of the smoothing applied to the rev level.
const REV_SMOOTHING_S: f32 = 0.03;

pub type Strip = [RGB8; NUM_LEDS];

/// Scenes are composed at full 8-bit scale; `Scene::draw` then scales the result to
/// `MAX_BRIGHTNESS` with temporal dithering (see `Scene::quantise`).
const FULL_SCALE: f32 = 255.0;

#[derive(Clone, Copy)]
struct CarSlot {
    id: u8,
    live: bool,
    epoch: u8,
    rgb: [u8; 3],
    tracker: Tracker,
    last_ms: u32,
}

const EMPTY_SLOT: CarSlot = CarSlot {
    id: 0,
    live: false,
    epoch: 0,
    rgb: [0; 3],
    tracker: Tracker::new(),
    last_ms: 0,
};

pub struct Scene {
    mode: Mode,
    player: Tracker,
    player_ms: u32,
    in_pit: bool,
    /// 2 or 3.
    sector_count: u8,
    /// Lap fraction where sector 2 and sector 3 start.
    sector_starts: [f32; 2],
    flag: Flag,
    sector_yellow: u8,
    sectors: [SectorStatus; 3],
    lap_status: SectorStatus,
    /// Rev-light level, 0.0 ..= 1.0: `rev_target` is what arrived, `rev` follows it.
    rev_target: f32,
    rev: f32,
    cars: [CarSlot; MAX_CARS],
    epoch: u8,
    /// Rounding error carried from frame to frame for each channel (temporal dithering).
    residual: [[f32; 3]; NUM_LEDS],
}

impl Scene {
    pub const fn new() -> Self {
        Self {
            mode: Mode::Position,
            player: Tracker::new(),
            player_ms: 0,
            in_pit: false,
            sector_count: 3,
            sector_starts: [1.0 / 3.0, 2.0 / 3.0],
            flag: Flag::None,
            sector_yellow: 0,
            sectors: [SectorStatus::None; 3],
            lap_status: SectorStatus::None,
            rev_target: 0.0,
            rev: 0.0,
            cars: [EMPTY_SLOT; MAX_CARS],
            epoch: 0,
            residual: [[0.0; 3]; NUM_LEDS],
        }
    }

    pub fn apply(&mut self, frame: &Frame, now_ms: u32) {
        let elapsed = now_ms.wrapping_sub(self.player_ms) as f32 / 1000.0;
        self.player_ms = now_ms;
        // Speed over track length is the exact velocity; without a track length
        // the tracker estimates it from the samples.
        let velocity = (frame.track_len_m > 0)
            .then(|| frame.speed_kmh.max(0.0) / 3.6 / frame.track_len_m as f32);
        self.player.sample(frame.lap_pct, elapsed, velocity);
        self.in_pit = frame.in_pit;

        self.sector_count = if frame.sector_count == 2 { 2 } else { 3 };
        self.sector_starts = if self.sector_count == 2 {
            [frame.sector2_start.unwrap_or(0.5), 2.0]
        } else {
            [
                frame.sector2_start.unwrap_or(1.0 / 3.0),
                frame.sector3_start.unwrap_or(2.0 / 3.0),
            ]
        };

        if self.mode != frame_mode(&frame.payload) {
            self.mode = frame_mode(&frame.payload);
            self.cars = [EMPTY_SLOT; MAX_CARS];
        }
        match &frame.payload {
            Payload::Position => {}
            Payload::Field(cars) => self.apply_cars(cars, now_ms),
            Payload::Flags { flag, sector_yellow } => {
                self.flag = *flag;
                self.sector_yellow = *sector_yellow;
            }
            Payload::Sectors { sectors, lap } => {
                self.sectors = *sectors;
                self.lap_status = *lap;
            }
            Payload::Revs(level) => self.rev_target = *level as f32 / 255.0,
        }
    }

    fn apply_cars(&mut self, cars: &[crate::telemetry::Car], now_ms: u32) {
        self.epoch = self.epoch.wrapping_add(1);
        for car in cars {
            let index = match self.cars.iter().position(|s| s.live && s.id == car.id) {
                Some(i) => i,
                None => match self.cars.iter().position(|s| !s.live) {
                    Some(i) => {
                        self.cars[i] = CarSlot { id: car.id, live: true, ..EMPTY_SLOT };
                        i
                    }
                    None => continue,
                },
            };
            let slot = &mut self.cars[index];
            let elapsed = now_ms.wrapping_sub(slot.last_ms) as f32 / 1000.0;
            slot.tracker.sample(car.lap_pct, elapsed, None);
            slot.last_ms = now_ms;
            slot.rgb = car.rgb;
            slot.epoch = self.epoch;
        }
        // A car missing from the latest frame has left the track.
        for slot in self.cars.iter_mut() {
            if slot.live && slot.epoch != self.epoch {
                *slot = EMPTY_SLOT;
            }
        }
    }

    pub fn step(&mut self, dt_s: f32) {
        self.player.step(dt_s);
        // Revs move fast: follow them closely, just enough to take the steps out of 60 Hz updates.
        self.rev += (self.rev_target - self.rev) * (dt_s / (REV_SMOOTHING_S + dt_s));
        for slot in self.cars.iter_mut().filter(|s| s.live) {
            slot.tracker.step(dt_s);
        }
    }

    /// Draw the scene into `strip`, which must be all black.
    pub fn draw(&mut self, strip: &mut Strip, now_ms: u32) {
        match self.mode {
            Mode::Position => {}
            Mode::Field => {
                for slot in self.cars.iter().filter(|s| s.live) {
                    splat(strip, slot.tracker.position(), slot.rgb, 1.0, DOT_RADIUS, DOT_RADIUS);
                }
            }
            Mode::Flags => self.draw_flags(strip, now_ms),
            Mode::Sectors => self.draw_sectors(strip),
            Mode::Revs => {}
        }
        let gain = if self.in_pit { PIT_GAIN } else { 1.0 };
        if self.mode == Mode::Revs {
            rev_comet(strip, self.player.position(), self.rev, gain);
        } else {
            splat(strip, self.player.position(), PLAYER_RGB, gain, TAIL_PIXELS, AHEAD_PIXELS);
        }
        self.quantise(strip);
    }

    /// Scale the full-range picture down to `MAX_BRIGHTNESS`. With only 40 levels per
    /// channel a slow fade would move in visible steps, so the rounding error of each
    /// channel is carried into the next frame: at the 100 Hz render clock the eye
    /// averages the flicker between two levels into the in-between brightness.
    fn quantise(&mut self, strip: &mut Strip) {
        for (pixel, residual) in strip.iter_mut().zip(self.residual.iter_mut()) {
            let channels = [&mut pixel.r, &mut pixel.g, &mut pixel.b];
            for (channel, error) in channels.into_iter().zip(residual.iter_mut()) {
                if *channel == 0 {
                    *error = 0.0; // black stays black: no ghost left behind the comet
                    continue;
                }
                let exact = *channel as f32 * MAX_BRIGHTNESS as f32 / FULL_SCALE + *error;
                let level = floor(exact + 0.0001).clamp(0.0, MAX_BRIGHTNESS as f32);
                *error = (exact - level).clamp(0.0, 1.0);
                *channel = level as u8;
            }
        }
    }

    /// Sector (0-based) a lap fraction belongs to.
    fn sector_of(&self, lap_pct: f32) -> usize {
        if self.sector_count == 3 && lap_pct >= self.sector_starts[1] {
            2
        } else if lap_pct >= self.sector_starts[0] {
            1
        } else {
            0
        }
    }

    fn sector_of_pixel(&self, i: usize) -> usize {
        self.sector_of((i as f32 + 0.5) / NUM_LEDS as f32)
    }

    fn draw_flags(&self, strip: &mut Strip, now_ms: u32) {
        let blink = |period_ms: u32| (now_ms / period_ms) % 2 == 0;
        match self.flag {
            Flag::Green => fill(strip, [0, 255, 0], 0.15),
            Flag::Red => fill(strip, [255, 0, 0], 0.8),
            Flag::Blue => {
                if blink(300) {
                    fill(strip, [0, 0, 255], 0.8)
                }
            }
            Flag::White => fill(strip, [255, 255, 255], 0.3),
            Flag::Black => {
                if blink(400) {
                    fill(strip, [255, 255, 255], 0.5)
                }
            }
            Flag::Checkered => {
                for i in 0..NUM_LEDS {
                    if (i as u32 + now_ms / 250) % 2 == 0 {
                        add(&mut strip[i], [255, 255, 255], 0.5);
                    }
                }
            }
            Flag::SafetyCar => {
                if blink(300) {
                    fill(strip, YELLOW, 1.0)
                }
            }
            Flag::VirtualSafetyCar => {
                // Slow breathing: triangle wave over two seconds.
                let phase = (now_ms % 2000) as f32 / 1000.0;
                let level = if phase < 1.0 { phase } else { 2.0 - phase };
                fill(strip, YELLOW, level)
            }
            Flag::Yellow | Flag::None => {}
        }
        // A plain yellow without sector information covers the whole track.
        let yellow = if self.flag == Flag::Yellow && self.sector_yellow == 0 {
            0b111
        } else {
            self.sector_yellow
        };
        if yellow != 0 && blink(400) {
            for i in 0..NUM_LEDS {
                if yellow & (1 << self.sector_of_pixel(i)) != 0 {
                    add(&mut strip[i], YELLOW, 1.0);
                }
            }
        }
    }

    fn draw_sectors(&self, strip: &mut Strip) {
        for i in 0..NUM_LEDS {
            let sector = self.sector_of_pixel(i);
            // The first pixel of a sector stays dark to separate sectors.
            if i > 0 && self.sector_of_pixel(i - 1) != sector {
                continue;
            }
            let (rgb, gain) = status_colour(self.sectors[sector], 0.5);
            add(&mut strip[i], rgb, gain);
        }
        // The whole lap: the pixels either side of the start/finish line.
        let (rgb, gain) = status_colour(self.lap_status, 1.0);
        if self.lap_status != SectorStatus::None {
            add(&mut strip[0], rgb, gain);
            add(&mut strip[NUM_LEDS - 1], rgb, gain);
        }
    }
}

fn frame_mode(payload: &Payload) -> Mode {
    match payload {
        Payload::Position => Mode::Position,
        Payload::Field(_) => Mode::Field,
        Payload::Flags { .. } => Mode::Flags,
        Payload::Sectors { .. } => Mode::Sectors,
        Payload::Revs(_) => Mode::Revs,
    }
}

const YELLOW: [u8; 3] = [255, 190, 0];

/// Timing screen colours. Not-yet-driven sectors show as a faint white.
fn status_colour(status: SectorStatus, gain: f32) -> ([u8; 3], f32) {
    match status {
        SectorStatus::None => ([255, 255, 255], 0.08),
        SectorStatus::Purple => ([170, 0, 255], gain),
        SectorStatus::Green => ([0, 220, 40], gain),
        SectorStatus::Yellow => (YELLOW, gain),
        SectorStatus::Red => ([255, 0, 0], gain),
    }
}

/// Rev-light colour at `level` (0.0 ..= 1.0): green, through yellow, to red.
fn rev_colour(level: f32) -> [u8; 3] {
    const GREEN: [u8; 3] = [0, 255, 0];
    const RED: [u8; 3] = [255, 0, 0];
    let mix = |a: [u8; 3], b: [u8; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t + 0.5) as u8)
    };
    if level < 0.6 {
        GREEN
    } else if level < 0.85 {
        mix(GREEN, YELLOW, (level - 0.6) / 0.25)
    } else {
        mix(YELLOW, RED, (level - 0.85) / 0.15)
    }
}

/// The player's comet in rev-light colours. The head, at the car, shows the current rev
/// level; the trail grows with the revs and runs back through the colours to green, like
/// the lights of a rev bar lighting up one after the other.
fn rev_comet(strip: &mut Strip, pos: f32, level: f32, gain: f32) {
    let n = NUM_LEDS as f32;
    let level = level.clamp(0.0, 1.0);
    let trail = TAIL_PIXELS + level * (REV_TRAIL_PIXELS - TAIL_PIXELS);
    let x = pos * n - 0.5;
    for (i, pixel) in strip.iter_mut().enumerate() {
        let d = x - i as f32;
        // Shortest distance on the ring: positive when the pixel is behind the car.
        let d = d - n * floor(d / n + 0.5);
        let (w, at) = if d >= 0.0 {
            let along = 1.0 - d / trail;
            (along, level * along)
        } else {
            (1.0 + d / AHEAD_PIXELS, level)
        };
        if w > 0.0 {
            add(pixel, rev_colour(at), w * w * gain);
        }
    }
}

fn fill(strip: &mut Strip, rgb: [u8; 3], gain: f32) {
    for pixel in strip.iter_mut() {
        add(pixel, rgb, gain);
    }
}

/// Add `rgb` at `gain` (0.0 ..= 1.0 of full scale) to a pixel, saturating.
fn add(pixel: &mut RGB8, rgb: [u8; 3], gain: f32) {
    let scale = gain.clamp(0.0, 1.0);
    let level = |channel: u8| (channel as f32 * scale + 0.5) as u8;
    pixel.r = pixel.r.saturating_add(level(rgb[0]));
    pixel.g = pixel.g.saturating_add(level(rgb[1]));
    pixel.b = pixel.b.saturating_add(level(rgb[2]));
}

/// Draw a soft dot at lap fraction `pos`: full brightness at the dot, falling
/// off over `tail` pixels behind it (in the direction of travel) and `ahead`
/// pixels in front of it. Brightness follows a squared curve: perceived
/// brightness is non-linear, so a squared fade looks like an even fade.
fn splat(strip: &mut Strip, pos: f32, rgb: [u8; 3], gain: f32, tail: f32, ahead: f32) {
    let n = NUM_LEDS as f32;
    // Pixel units, with pixel i centred on i.
    let x = pos * n - 0.5;
    for (i, pixel) in strip.iter_mut().enumerate() {
        let d = x - i as f32;
        // Shortest distance on the ring: positive when the pixel is behind the dot.
        let d = d - n * floor(d / n + 0.5);
        let w = if d >= 0.0 { 1.0 - d / tail } else { 1.0 + d / ahead };
        if w > 0.0 {
            add(pixel, rgb, w * w * gain);
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    use crate::telemetry::Car;

    fn strip() -> Strip {
        [RGB8::default(); NUM_LEDS]
    }

    fn lit(strip: &Strip) -> Vec<usize> {
        (0..NUM_LEDS).filter(|i| strip[*i] != RGB8::default()).collect()
    }

    /// Moving the dot a tiny bit must only change pixels a tiny bit (no jumps),
    /// including across the start/finish line.
    #[test]
    fn comet_moves_continuously_across_the_line() {
        let mut previous = strip();
        splat(&mut previous, 0.9990, PLAYER_RGB, 1.0, TAIL_PIXELS, AHEAD_PIXELS);
        let mut worst = 0i32;
        let mut p = 0.9990_f32;
        for _ in 0..40 {
            p = crate::tracker::wrap(p + 0.0005);
            let mut now = strip();
            splat(&mut now, p, PLAYER_RGB, 1.0, TAIL_PIXELS, AHEAD_PIXELS);
            for i in 0..NUM_LEDS {
                worst = worst.max((now[i].g as i32 - previous[i].g as i32).abs());
            }
            previous = now;
        }
        // 0.0005 of a lap is 0.0155 px; the steepest slope of the squared fade
        // is 2 / ahead (2 per px) = 0.031 px * 2 * 255 = 8 levels at full scale,
        // about 1.3 levels once scaled to MAX_BRIGHTNESS.
        assert!(worst <= 9, "pixel jumped by {worst}");
    }

    #[test]
    fn brightest_pixel_follows_the_position() {
        for i in 0..NUM_LEDS {
            let mut s = strip();
            splat(&mut s, (i as f32 + 0.5) / NUM_LEDS as f32, PLAYER_RGB, 1.0, TAIL_PIXELS, AHEAD_PIXELS);
            assert_eq!(s[i].g, 255, "pixel {i} at its centre");
        }
    }

    fn frame(payload: Payload) -> Frame {
        Frame {
            seq: 0,
            in_pit: false,
            track_len_m: 4000,
            lap_pct: 0.5,
            speed_kmh: 0.0,
            lap: 1,
            sector: 0,
            sector_count: 3,
            sector2_start: None,
            sector3_start: None,
            payload,
        }
    }

    #[test]
    fn field_draws_each_car_in_its_colour_and_drops_missing_cars() {
        let mut scene = Scene::new();
        let mut cars = heapless::Vec::new();
        cars.push(Car { id: 1, lap_pct: 3.5 / 31.0, rgb: [255, 0, 0] }).unwrap(); // centre of pixel 3
        cars.push(Car { id: 2, lap_pct: 28.5 / 31.0, rgb: [0, 0, 255] }).unwrap();
        scene.apply(&frame(Payload::Field(cars)), 0);
        let mut s = strip();
        scene.draw(&mut s, 0);
        assert_eq!(s[3].r, MAX_BRIGHTNESS);
        assert!(s[28].b > 0);

        let mut cars = heapless::Vec::new();
        cars.push(Car { id: 2, lap_pct: 0.9, rgb: [0, 0, 255] }).unwrap();
        scene.apply(&frame(Payload::Field(cars)), 16);
        let mut s = strip();
        scene.draw(&mut s, 16);
        assert_eq!(s[3].r, 0, "car 1 left the track");
    }

    #[test]
    fn sectors_use_timing_colours_with_dark_separators() {
        let mut scene = Scene::new();
        scene.apply(
            &frame(Payload::Sectors {
                sectors: [SectorStatus::Purple, SectorStatus::Green, SectorStatus::Red],
                lap: SectorStatus::None,
            }),
            0,
        );
        let mut s = strip();
        scene.draw(&mut s, 0);
        // Sector 1 spans pixels 0..10, then a dark separator pixel opens sector 2.
        assert!(s[2].r > 0 && s[2].b > 0 && s[2].g == 0, "purple");
        assert_eq!(s[10], RGB8::default(), "separator");
        assert!(s[12].g > 0 && s[12].r == 0, "green");
        assert!(s[25].r > 0 && s[25].g == 0, "red");
    }

    #[test]
    fn revs_comet_grows_and_turns_from_green_to_red() {
        let drawn = |level: u8| {
            let mut scene = Scene::new();
            scene.rev = level as f32 / 255.0; // already settled
            scene.apply(&frame(Payload::Revs(level)), 0);
            scene.rev = level as f32 / 255.0;
            let mut s = strip();
            scene.draw(&mut s, 0);
            s
        };
        // frame() puts the car at 0.5, i.e. the head is near pixel 15.
        let idle = drawn(0);
        let limiter = drawn(255);
        assert!(idle.iter().all(|p| p.r == 0), "idle is green only");
        assert!(lit(&limiter).len() > lit(&idle).len(), "trail grows with the revs");
        let head = limiter[15]; // frame() puts the car at 0.5: the centre of pixel 15
        assert!(head.r == MAX_BRIGHTNESS && head.g == 0, "head is red at the limiter: {head:?}");
        assert!(limiter.iter().any(|p| p.g > 0 && p.r == 0), "trail end is still green");
        assert!(limiter.iter().any(|p| p.g > 0 && p.r > 0), "and yellow in between");
    }

    #[test]
    fn yellow_flag_without_sector_info_blinks_the_whole_strip() {
        let mut scene = Scene::new();
        scene.apply(&frame(Payload::Flags { flag: Flag::Yellow, sector_yellow: 0 }), 0);
        let mut on = strip();
        scene.draw(&mut on, 0);
        let mut off = strip();
        scene.draw(&mut off, 400);
        assert!(lit(&on).len() >= NUM_LEDS - 1);
        assert!(lit(&off).len() <= 4, "only the player comet remains");
    }

    /// A brightness between two output levels must come out as the right average over time,
    /// and black must stay black.
    #[test]
    fn dithering_averages_to_the_exact_level() {
        let mut scene = Scene::new();
        let frames = 2000;
        let mut total = 0u32;
        for _ in 0..frames {
            let mut s = strip();
            s[5].g = 128; // 128 / 255 * 40 = 20.078 levels
            scene.quantise(&mut s);
            assert!(s[5].g == 20 || s[5].g == 21);
            assert_eq!(s[6], RGB8::default());
            total += s[5].g as u32;
        }
        let average = total as f32 / frames as f32;
        assert!((average - 20.078).abs() < 0.01, "average {average}");
    }
}
