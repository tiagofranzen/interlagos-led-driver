//! Smooth motion for a position on the lap (0.0 ..= 1.0, wrapping).
//!
//! Packets arrive about 60 times a second with some WiFi jitter, which is far
//! too coarse and uneven to show directly. A `Tracker` runs on its own clock
//! (the render loop) and combines two things:
//!
//! * dead reckoning: the target keeps moving at the last known velocity between
//!   packets, so the display does not wait for the next sample;
//! * easing: the shown position follows the target with a short time constant,
//!   which hides jitter and the small jump when a new sample corrects the
//!   prediction.
//!
//! All differences are taken on the circle, so crossing the line (1.0 -> 0.0)
//! causes no jump.

/// Time constant of the easing, in seconds. Dead reckoning cancels the lag it
/// would otherwise add, so this can be long enough to hide jitter.
const TAU_S: f32 = 0.05;
/// Stop extrapolating this long after the last sample.
const MAX_EXTRAPOLATE_S: f32 = 0.25;
/// A jump bigger than this fraction of a lap is a teleport (pit, reset): snap.
const SNAP_DISTANCE: f32 = 0.1;
/// Weight of each new velocity measurement (cars without a speed value).
const VELOCITY_BLEND: f32 = 0.15;
/// Highest believable speed in laps per second (a lap in 10 s).
const MAX_VELOCITY: f32 = 0.1;
/// Same reading for this long means the car has stopped.
const STOPPED_AFTER_S: f32 = 0.15;

pub fn floor(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i > x {
        i - 1.0
    } else {
        i
    }
}

/// Bring `x` into 0.0 ..< 1.0.
pub fn wrap(x: f32) -> f32 {
    x - floor(x)
}

/// Shortest signed distance on the circle, -0.5 ..< 0.5.
pub fn wrap_delta(d: f32) -> f32 {
    d - floor(d + 0.5)
}

#[derive(Clone, Copy)]
pub struct Tracker {
    shown: f32,
    target: f32,
    /// Laps per second.
    velocity: f32,
    last_sample: f32,
    since_sample_s: f32,
    since_change_s: f32,
    seen: bool,
}

impl Tracker {
    pub const fn new() -> Self {
        Self {
            shown: 0.0,
            target: 0.0,
            velocity: 0.0,
            last_sample: 0.0,
            since_sample_s: 0.0,
            since_change_s: 0.0,
            seen: false,
        }
    }

    /// Position to draw, 0.0 ..< 1.0.
    pub fn position(&self) -> f32 {
        self.shown
    }

    /// Feed a new sample. `elapsed_s` is the time since the previous sample of
    /// this tracker. `velocity` is the known speed in laps per second, if the
    /// sender provides one; otherwise it is estimated from the samples.
    pub fn sample(&mut self, lap_pct: f32, elapsed_s: f32, velocity: Option<f32>) {
        let lap_pct = wrap(lap_pct.clamp(0.0, 1.0));
        if !self.seen {
            *self = Self::new();
            self.shown = lap_pct;
            self.target = lap_pct;
            self.last_sample = lap_pct;
            self.seen = true;
            return;
        }
        self.since_sample_s = 0.0;
        let delta = wrap_delta(lap_pct - self.last_sample);
        if delta.abs() > SNAP_DISTANCE {
            self.shown = lap_pct;
            self.target = lap_pct;
            self.velocity = 0.0;
            self.since_change_s = 0.0;
        } else if let Some(v) = velocity {
            self.target = lap_pct;
            self.velocity = v.clamp(0.0, MAX_VELOCITY);
        } else if delta == 0.0 {
            // The source repeats its last value between its own updates: not a
            // new measurement. Only a long run of repeats means "stopped".
            self.since_change_s += elapsed_s;
            if self.since_change_s > STOPPED_AFTER_S {
                self.velocity = 0.0;
                self.target = lap_pct;
            }
        } else {
            self.target = lap_pct;
            self.since_change_s = 0.0;
            if elapsed_s > 0.005 {
                let measured = (delta / elapsed_s).clamp(0.0, MAX_VELOCITY);
                self.velocity += (measured - self.velocity) * VELOCITY_BLEND;
            }
        }
        self.last_sample = lap_pct;
    }

    /// Advance by `dt_s` seconds; call once per rendered frame.
    pub fn step(&mut self, dt_s: f32) {
        self.since_sample_s += dt_s;
        if self.since_sample_s < MAX_EXTRAPOLATE_S {
            self.target = wrap(self.target + self.velocity * dt_s);
        }
        let blend = dt_s / (TAU_S + dt_s);
        self.shown = wrap(self.shown + wrap_delta(self.target - self.shown) * blend);
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    /// Drive a car at constant speed, sample it at 60 Hz with jittery arrival
    /// times, render at 100 Hz and measure how evenly the shown position moves.
    #[test]
    fn motion_is_smooth_despite_jittery_samples_and_lap_wrap() {
        let speed = 0.0186_f32; // laps per second, about 290 km/h on 4309 m
        let render_dt = 0.01_f32;
        let mut t = Tracker::new();
        let mut truth = 0.97_f32;
        let mut next_sample = 0.0_f32;
        let mut clock = 0.0_f32;
        let mut prev_sample_t = 0.0_f32;
        let mut shown = Vec::new();
        let mut seed = 12345u32;
        let mut jitter = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 16) as f32 / 65536.0 - 0.5) * 0.012 // +-6 ms
        };
        let mut arrival = 0.0 + jitter();
        for _ in 0..600 {
            clock += render_dt;
            truth = wrap(truth + speed * render_dt);
            if clock >= arrival {
                t.sample(truth, clock - prev_sample_t, None);
                prev_sample_t = clock;
                next_sample += 1.0 / 60.0;
                arrival = next_sample + jitter();
            }
            t.step(render_dt);
            shown.push(t.position());
        }
        // After settling, per-frame movement stays close to the true step.
        let steps: Vec<f32> = shown.windows(2).skip(100).map(|w| wrap_delta(w[1] - w[0])).collect();
        let true_step = speed * render_dt;
        let worst = steps.iter().map(|s| (s - true_step).abs()).fold(0.0, f32::max);
        assert!(steps.iter().all(|s| *s > 0.0), "never moves backwards");
        assert!(worst < true_step * 0.5, "worst deviation {worst} vs step {true_step}");
    }

    #[test]
    fn large_jumps_snap_and_small_ones_do_not() {
        let mut t = Tracker::new();
        t.sample(0.2, 0.0, None);
        t.sample(0.8, 0.016, None);
        assert!((t.position() - 0.8).abs() < 1e-6, "teleport snaps");
        t.sample(0.801, 0.016, None);
        assert!((t.position() - 0.8).abs() < 1e-6, "small correction eases in");
    }

    #[test]
    fn stops_extrapolating_without_samples() {
        let mut t = Tracker::new();
        t.sample(0.5, 0.0, Some(0.02));
        t.sample(0.5, 0.016, Some(0.02));
        for _ in 0..200 {
            t.step(0.01);
        }
        // Two seconds later it has coasted at most MAX_EXTRAPOLATE_S worth.
        assert!(t.position() < 0.5 + 0.02 * (MAX_EXTRAPOLATE_S + 0.1));
    }
}
