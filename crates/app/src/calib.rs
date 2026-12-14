//! Calibration of a slider or an encoder that controls a level: where the range starts and ends, and whether
//! the control feels linear or follows an audio-style (logarithmic) taper.
//!
//! A control's position is 0.0 to 1.0 (the slider's travel, or how far an encoder has been turned in its own
//! range). The level is what it controls, also 0.0 to 1.0 of that thing's full range.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calib {
    /// Level at the bottom of the travel, in percent.
    pub min: u8,
    /// Level at the top of the travel, in percent.
    pub max: u8,
    /// An audio taper: the low end is spread out and the top is squeezed, like a volume knob.
    pub log: bool,
}

impl Default for Calib {
    fn default() -> Self {
        Calib { min: 0, max: 100, log: false }
    }
}

/// How steep the logarithmic taper is. At the middle of the travel the level is about 12 percent.
const K: f32 = 4.0;

fn taper(x: f32) -> f32 {
    ((K * x).exp() - 1.0) / (K.exp() - 1.0)
}

fn untaper(y: f32) -> f32 {
    (1.0 + y * (K.exp() - 1.0)).ln() / K
}

impl Calib {
    /// A calibration kept in a sane shape: both ends within 0 to 100, the top never below the bottom.
    pub fn new(min: u8, max: u8, log: bool) -> Calib {
        let min = min.min(100);
        Calib { min, max: max.clamp(min, 100), log }
    }

    pub fn is_default(&self) -> bool {
        *self == Calib::default()
    }

    /// The level for a position.
    pub fn level(&self, position: f32) -> f32 {
        let x = position.clamp(0.0, 1.0);
        let shaped = if self.log { taper(x) } else { x };
        let (lo, hi) = (self.min as f32 / 100.0, self.max as f32 / 100.0);
        lo + (hi - lo) * shaped
    }

    /// The position that gives a level. A level outside the range gives the nearest end.
    pub fn position(&self, level: f32) -> f32 {
        let (lo, hi) = (self.min as f32 / 100.0, self.max as f32 / 100.0);
        if hi <= lo {
            return 0.0;
        }
        let shaped = ((level - lo) / (hi - lo)).clamp(0.0, 1.0);
        if self.log {
            untaper(shaped)
        } else {
            shaped
        }
    }

    /// Where an encoder ends up after `delta` of its travel, starting from the level `current`.
    /// With the default calibration this is just `current + delta` kept between 0 and 1.
    pub fn step(&self, current: f32, delta: f32) -> f32 {
        if self.is_default() {
            return (current + delta).clamp(0.0, 1.0);
        }
        // `delta` is a change of level, so a click moves a linear range by the same amount however wide it is;
        // in travel it is that much of the calibrated span.
        let span = (self.max - self.min) as f32 / 100.0;
        if span <= 0.0 {
            return self.min as f32 / 100.0;
        }
        self.level(self.position(current) + delta / span)
    }
}

/// What a slider's own readings mean: where its travel really ends, and how to straighten its response. A
/// logarithmic (audio) pot reads low for most of its travel; a positive bend lifts the middle to undo that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Travel {
    pub min: u16,
    pub max: u16,
    /// -100 to 100; 0 leaves the readings as they are.
    pub bend: i8,
    /// The readings at 0, 25, 50, 75 and 100 percent of the travel, once taught. They replace the three above and
    /// straighten any shape of pot.
    pub taught: Option<[u16; POINTS]>,
    /// Shape the result as an S: fine at both ends, quicker through the middle. Applied after any correction.
    pub s_curve: bool,
}

/// How many places along the travel a slider is taught at.
pub const POINTS: usize = 5;

/// The position, 0.0 to 1.0, of a reading between the taught ones. The readings may rise or fall.
fn between(points: &[u16; POINTS], raw: u16) -> f32 {
    let rising = points[POINTS - 1] > points[0];
    let past = |a: u16, b: u16| if rising { a >= b } else { a <= b };
    if past(points[0], raw) {
        return 0.0;
    }
    for i in 1..POINTS {
        let (lo, hi) = (points[i - 1] as f32, points[i] as f32);
        if past(points[i], raw) && hi != lo {
            return ((i - 1) as f32 + (raw as f32 - lo) / (hi - lo)) / (POINTS - 1) as f32;
        }
    }
    1.0
}

/// Checks readings taken along the travel: each must have moved on from the one before, all the same way.
pub fn check_taught(readings: &[u16]) -> Result<(), &'static str> {
    let steps: Vec<i32> = readings.windows(2).map(|w| w[1] as i32 - w[0] as i32).collect();
    if steps.iter().all(|&s| s >= 3) || steps.iter().all(|&s| s <= -3) {
        Ok(())
    } else {
        Err("The reading did not move on from the step before.")
    }
}

impl Default for Travel {
    fn default() -> Self {
        Travel { min: 0, max: 1023, bend: 0, taught: None, s_curve: false }
    }
}

impl Travel {
    pub fn new(min: u16, max: u16, bend: i32) -> Travel {
        let min = min.min(1013);
        Travel { min, max: max.clamp(min + 10, 1023), bend: bend.clamp(-100, 100) as i8, taught: None, s_curve: false }
    }

    /// The position, 0.0 to 1.0, for a raw reading.
    pub fn position(&self, raw: u16) -> f32 {
        let p = self.corrected(raw);
        if self.s_curve {
            p * p * (3.0 - 2.0 * p)
        } else {
            p
        }
    }

    /// The position with the pot's own shape undone, before any shaping that was asked for.
    fn corrected(&self, raw: u16) -> f32 {
        if let Some(points) = &self.taught {
            return between(points, raw);
        }
        let x = (raw.saturating_sub(self.min) as f32 / (self.max - self.min).max(1) as f32).clamp(0.0, 1.0);
        x.powf(2f32.powf(-(self.bend as f32) / 50.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} vs {b}");
    }

    #[test]
    fn travel_trims_the_ends_and_bends_the_middle() {
        assert_eq!(Travel::default().position(0), 0.0);
        close(Travel::default().position(1023), 1.0);
        let t = Travel::new(100, 900, 0);
        close(t.position(50), 0.0);
        close(t.position(500), 0.5);
        close(t.position(1000), 1.0);
        let lifted = Travel::new(0, 1023, 50);
        assert!(lifted.position(256) > 0.45, "{}", lifted.position(256));
        assert!(Travel::new(0, 1023, -50).position(512) < 0.3);
    }

    #[test]
    fn a_taught_log_pot_comes_out_straight() {
        // An audio taper: slow at first, fast at the end.
        let t = Travel { taught: Some([0, 60, 150, 480, 1023]), ..Travel::default() };
        for (raw, at) in [(0, 0.0), (60, 0.25), (150, 0.5), (480, 0.75), (1023, 1.0), (105, 0.375)] {
            close(t.position(raw), at);
        }
        // Slow at both ends, which a single bend cannot undo.
        let s = Travel { taught: Some([10, 80, 512, 940, 1010]), ..Travel::default() };
        close(s.position(80), 0.25);
        close(s.position(940), 0.75);
        // Wired the other way round.
        let r = Travel { taught: Some([1000, 800, 500, 200, 20]), ..Travel::default() };
        close(r.position(1023), 0.0);
        close(r.position(800), 0.25);
        close(r.position(0), 1.0);
        assert!(check_taught(&[0, 60, 150]).is_ok() && check_taught(&[900, 500, 100]).is_ok());
        assert!(check_taught(&[0, 60, 61]).is_err() && check_taught(&[0, 60, 20]).is_err());
    }

    #[test]
    fn an_s_curve_is_fine_at_both_ends_and_applies_after_teaching() {
        let t = Travel { s_curve: true, ..Travel::default() };
        close(t.position(0), 0.0);
        close(t.position(1023), 1.0);
        assert!(t.position(102) < 0.05 && t.position(921) > 0.95);
        let taught = Travel { taught: Some([0, 60, 150, 480, 1023]), s_curve: true, ..Travel::default() };
        close(taught.position(150), 0.5);
        close(taught.position(60), 0.15625);
    }

    #[test]
    fn the_default_changes_nothing() {
        let c = Calib::default();
        assert!(c.is_default());
        for x in [0.0, 0.25, 0.5, 1.0] {
            close(c.level(x), x);
            close(c.position(x), x);
        }
        close(c.step(0.5, 0.1), 0.6);
        close(c.step(0.95, 0.1), 1.0);
        close(c.step(0.05, -0.1), 0.0);
    }

    #[test]
    fn minimum_and_maximum_squeeze_the_range() {
        let c = Calib::new(20, 80, false);
        close(c.level(0.0), 0.2);
        close(c.level(1.0), 0.8);
        close(c.level(0.5), 0.5);
        close(c.position(0.2), 0.0);
        close(c.position(0.8), 1.0);
        close(c.position(0.0), 0.0);
        close(c.position(1.0), 1.0);
    }

    #[test]
    fn log_is_an_audio_taper() {
        let c = Calib { min: 0, max: 100, log: true };
        close(c.level(0.0), 0.0);
        close(c.level(1.0), 1.0);
        let mid = c.level(0.5);
        assert!((0.08..0.16).contains(&mid), "{mid}");
        for x in [0.0, 0.1, 0.37, 0.5, 0.9, 1.0] {
            close(c.position(c.level(x)), x);
        }
        // Rising all the way.
        let mut last = -1.0;
        for i in 0..=20 {
            let l = c.level(i as f32 / 20.0);
            assert!(l > last, "not rising at {i}");
            last = l;
        }
    }

    #[test]
    fn log_with_a_range_combines_both() {
        let c = Calib::new(10, 60, true);
        close(c.level(0.0), 0.1);
        close(c.level(1.0), 0.6);
        close(c.position(0.1), 0.0);
        close(c.position(0.6), 1.0);
    }

    #[test]
    fn encoders_step_in_the_controls_own_travel() {
        // With a taper each click is the same distance of travel, so it moves the level less at the bottom.
        let c = Calib { min: 0, max: 100, log: true };
        let low = c.step(0.02, 0.05) - 0.02;
        let high = c.step(0.8, 0.05) - 0.8;
        assert!(low < high, "{low} {high}");
        // Stops at the limits.
        close(Calib::new(0, 50, false).step(0.5, 0.1), 0.5);
        close(Calib::new(30, 100, false).step(0.3, -0.1), 0.3);
        // A linear range still moves by the click size.
        close(Calib::new(20, 80, false).step(0.5, 0.05), 0.55);
        // A level that was set elsewhere and lies outside the range is pulled to the nearest end first.
        close(Calib::new(0, 50, false).step(0.9, -0.1), 0.4);
    }

    #[test]
    fn nonsense_is_kept_in_range() {
        let c = Calib::new(90, 20, false);
        assert_eq!((c.min, c.max), (90, 90));
        assert_eq!(Calib::new(200, 250, true), Calib { min: 100, max: 100, log: true });
        close(Calib::new(50, 50, false).position(0.7), 0.0);
    }
}
