//! Remaining time of one active phase, from a known duration and/or numbers read
//! off the screen.
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Countdown {
    start: Option<Instant>,
    ends: Option<Instant>,
    total: f32,
    /// Last number accepted from the screen.
    shown: Option<f32>,
    /// Number waiting to be seen again, how often it has been, and when first.
    candidate: Option<(f32, u32, Instant)>,
    warned: bool,
}

fn secs(s: f32) -> Duration {
    Duration::from_secs_f32(s.clamp(0.0, 36_000.0))
}

impl Countdown {
    /// The active phase starts. `expect` = duration in seconds, if known.
    pub fn begin(&mut self, now: Instant, expect: Option<f32>) {
        *self = Self::default();
        self.start = Some(now);
        if let Some(e) = expect.filter(|e| *e > 0.0) {
            self.ends = Some(now + secs(e));
            self.total = e;
        }
    }

    pub fn running(&self) -> bool {
        self.start.is_some()
    }

    /// The active phase ended; returns how long it lasted.
    pub fn end(&mut self, now: Instant) -> Option<f32> {
        let t = self.start.map(|s| (now - s).as_secs_f32());
        *self = Self::default();
        t
    }

    /// Feeds a number read from the screen. The clock is synced when the number changes,
    /// because that is the moment it is exact. A number that would jump the countdown
    /// upwards is probably a misread and needs more confirmation.
    ///
    /// `cut` is for the numbers on skill slots: the game drops the fraction there, so
    /// "2" is on from 2.99 down to 2.00 and "0.4" from 0.49 to 0.40. A new number then
    /// means one step more is left than it says.
    pub fn reading(&mut self, now: Instant, v: f32, cut: bool) {
        let Some(start) = self.start else { return };
        if self.shown == Some(v) {
            self.candidate = None;
            return;
        }
        let (count, first) = match self.candidate {
            Some((c, n, at)) if c == v => (n + 1, at),
            _ => (1, now),
        };
        self.candidate = Some((v, count, first));
        let step = if !cut {
            0.0
        } else if v >= 1.0 {
            1.0
        } else {
            0.1
        };
        let left = self.remaining(now);
        // Once our own estimate has run out, any number the game still shows is news.
        let close = left.map_or(true, |l| (l - v).abs() < 1.5);
        let jump = self.shown.is_some() && left.is_some_and(|l| v > l + 2.0);
        // Tenths change every scan, so they can't be required to repeat.
        let need = if jump {
            6
        } else if self.shown.is_none() || close {
            1
        } else {
            2
        };
        if count < need {
            return;
        }
        self.candidate = None;
        // The number changed when it was first seen, not when it was believed.
        if self.shown.is_none() || jump {
            self.total = (first - start).as_secs_f32() + v;
        }
        // Renewed: it may warn again.
        if jump {
            self.warned = false;
        }
        // The first number may have been on for a while already: take the middle.
        let extra = if self.shown.is_none() { step / 2.0 } else { step };
        if self.shown.is_none() || jump {
            self.total += extra;
        }
        self.shown = Some(v);
        self.ends = Some(first + secs(v + extra));
    }

    /// The screen no longer shows how long it still lasts: it was renewed for longer.
    pub fn forget(&mut self) {
        *self = Self { start: self.start, ..Self::default() };
    }

    /// Seconds left; None if unknown or the estimate has run out.
    pub fn remaining(&self, now: Instant) -> Option<f32> {
        let left = self.ends?.saturating_duration_since(now).as_secs_f32();
        (left > 0.0).then_some(left)
    }

    /// Share of the time left, 1 -> 0.
    pub fn progress(&self, now: Instant) -> Option<f32> {
        self.remaining(now).map(|r| (r / self.total.max(0.1)).clamp(0.0, 1.0))
    }

    /// At most `before` seconds are left, also once the estimate has run out. Like `warn`,
    /// never for phases shorter than that.
    pub fn due(&self, now: Instant, before: f32) -> bool {
        before > 0.0 && self.total > before && self.ends.is_some_and(|e| e.saturating_duration_since(now).as_secs_f32() <= before)
    }

    /// True once per phase, when `before` seconds are left. Phases that are shorter
    /// than that don't warn.
    pub fn warn(&mut self, now: Instant, before: f32) -> bool {
        if before <= 0.0 || self.warned || self.total <= before {
            return false;
        }
        let due = self.remaining(now).is_some_and(|r| r <= before);
        self.warned |= due;
        due
    }
}

/// "12", "3", "1:05", and "0.4" if `tenths_below` is more than the time left.
/// Without tenths it counts up: 1 until the very end. `like_game` counts like the
/// game's skill slots instead: the fraction dropped, and tenths below 1 second.
pub fn format(s: f32, tenths_below: f32, like_game: bool) -> String {
    if like_game {
        return if s < tenths_below.clamp(1.0, 10.0) {
            format!("{:.1}", ((s * 10.0).floor() / 10.0).max(0.0))
        } else if s >= 100.0 {
            let t = s.floor() as u32;
            format!("{}:{:02}", t / 60, t % 60)
        } else {
            format!("{}", s.floor())
        };
    }
    if s < tenths_below.min(10.0) {
        format!("{:.1}", (s * 10.0).ceil() / 10.0)
    } else if s > 99.0 {
        let t = s.ceil() as u32;
        format!("{}:{:02}", t / 60, t % 60)
    } else {
        format!("{}", s.ceil())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, s: f32) -> Instant {
        t0 + secs(s)
    }

    #[test]
    fn known_duration_counts_down_and_warns_once() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.begin(t, Some(10.0));
        assert!((c.remaining(at(t, 4.0)).unwrap() - 6.0).abs() < 0.01);
        assert!((c.progress(at(t, 5.0)).unwrap() - 0.5).abs() < 0.01);
        assert!(!c.warn(at(t, 6.0), 3.0));
        assert!(c.warn(at(t, 7.1), 3.0));
        assert!(!c.warn(at(t, 7.2), 3.0));
        assert_eq!(c.remaining(at(t, 11.0)), None);
        assert!((c.end(at(t, 11.0)).unwrap() - 11.0).abs() < 0.01);
    }

    #[test]
    fn short_phase_does_not_warn() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.begin(t, Some(2.0));
        assert!(!c.warn(at(t, 0.1), 3.0));
    }

    #[test]
    fn screen_numbers_sync_the_clock() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.begin(t, None);
        c.reading(at(t, 0.2), 8.0, false);
        assert!((c.remaining(at(t, 0.2)).unwrap() - 8.0).abs() < 0.01);
        // 7 appears a little early; the clock follows it, from when it was first seen
        c.reading(at(t, 1.0), 7.0, false);
        assert!((c.remaining(at(t, 1.05)).unwrap() - 6.95).abs() < 0.01);
    }

    #[test]
    fn misread_upwards_is_ignored() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.begin(t, None);
        for i in 0..2 {
            c.reading(at(t, i as f32 * 0.05), 5.0, false);
        }
        for i in 2..5 {
            c.reading(at(t, i as f32 * 0.05), 55.0, false);
        }
        assert!(c.remaining(at(t, 0.3)).unwrap() < 5.0);
    }

    #[test]
    fn text() {
        assert_eq!(format(12.1, 0.0, false), "13");
        assert_eq!(format(1.0, 0.0, false), "1");
        assert_eq!(format(0.42, 0.0, false), "1");
        assert_eq!(format(0.42, 1.0, false), "0.5");
        assert_eq!(format(2.42, 3.0, false), "2.5");
        assert_eq!(format(125.0, 0.0, false), "2:05");
        // Like the game's slots.
        assert_eq!(format(2.99, 0.0, true), "2");
        assert_eq!(format(1.0, 0.0, true), "1");
        assert_eq!(format(0.99, 0.0, true), "0.9");
        assert_eq!(format(0.04, 0.0, true), "0.0");
        assert_eq!(format(2.5, 3.0, true), "2.5");
    }

    /// What the game showed for Charging Strike (about 3.4 s), read every 110 ms:
    /// 3, then 2 at 3.0 left, 1 at 2.0, then tenths. Ours must show the same numbers.
    #[test]
    fn slot_numbers_drop_the_fraction() {
        let t = Instant::now();
        let total = 3.4_f32;
        let shown = |left: f32| if left >= 1.0 { left.floor() } else { (left * 10.0).floor() / 10.0 };
        let mut c = Countdown::default();
        c.begin(t, None);
        let mut worst = 0.0_f32;
        let mut k = 0;
        while (k as f32) * 0.11 < total {
            let at_ = at(t, k as f32 * 0.11);
            let left = total - k as f32 * 0.11;
            // Like the engine: the number changed half a scan ago, on average.
            c.reading(at_ - secs(0.055), shown(left), true);
            // After the first change the clock is synced; right at a change it may be
            // a scan early or late.
            if k as f32 * 0.11 > 0.6 {
                let ours = c.remaining(at_).unwrap();
                worst = worst.max((ours - left).abs());
                let near_change = (left - left.round()).abs() < 0.06 || left < 1.0;
                if !near_change {
                    assert_eq!(format(ours, 0.0, true), format(left, 0.0, true), "at {left:.2}s left");
                }
            }
            k += 1;
        }
        assert!(worst < 0.12, "off by {worst}");
    }
}

#[cfg(test)]
#[test]
fn buff_readings_every_second_warn_on_time() {
    let t0 = Instant::now();
    let mut c = Countdown::default();
    c.begin(t0, None);
    let mut warned_at = None;
    for step in 0..700 {
        let now = t0 + Duration::from_millis(step * 100);
        let shown = 65 - (step / 10) as i32;
        if shown < 0 { break; }
        c.reading(now - Duration::from_millis(50), shown as f32, false);
        if warned_at.is_none() && c.warn(now, 30.0) {
            warned_at = Some(shown);
        }
    }
    assert_eq!(warned_at, Some(30));
}

#[cfg(test)]
#[test]
fn a_renewed_buff_warns_again() {
    let t0 = Instant::now();
    let mut c = Countdown::default();
    c.begin(t0, None);
    let mut warnings = vec![];
    // 40 s left, renewed at 25 s back to 60 s.
    let (mut shown, mut renewed) = (40, false);
    for step in 0..900u64 {
        let now = t0 + Duration::from_millis(step * 100);
        if step % 10 == 0 && step > 0 {
            shown = if shown == 25 && !renewed { renewed = true; 60 } else { shown - 1 };
        }
        if shown < 0 { break; }
        c.reading(now, shown as f32, false);
        if c.warn(now, 30.0) {
            warnings.push(shown);
        }
    }
    assert_eq!(warnings, [30, 30]);
}
