//! Image diff + debounced state machine. No OS calls, so it is fully testable.
use crate::model::{Detect, State};

pub fn pixel_changed(a: &[u8], b: &[u8], tol: u8) -> bool {
    (0..3).any(|i| a[i].abs_diff(b[i]) > tol)
}

/// Percentage of pixels whose largest channel change exceeds `tol`, not counting
/// pixels where `mask` is non-zero. Images are BGRA.
pub fn diff_percent(cur: &[u8], base: &[u8], mask: Option<&[u8]>, tol: u8) -> f32 {
    let (mut n, mut changed) = (0u32, 0u32);
    for (i, (a, b)) in cur.chunks_exact(4).zip(base.chunks_exact(4)).enumerate() {
        if mask.is_some_and(|m| m.get(i).is_some_and(|v| *v != 0)) {
            continue;
        }
        n += 1;
        changed += pixel_changed(a, b, tol) as u32;
    }
    if n == 0 {
        0.0
    } else {
        changed as f32 * 100.0 / n as f32
    }
}

/// None = outside the tolerance band (slot covered), so no opinion.
pub fn classify(diff: f32, d: &Detect) -> Option<State> {
    if diff < d.min_percent {
        Some(State::Match)
    } else if diff <= d.max_percent {
        Some(State::Differ)
    } else {
        None
    }
}

#[derive(Default)]
pub struct Detector {
    pub state: Option<State>,
    pending: Option<State>,
    count: u32,
}

impl Detector {
    /// Feeds one scan; returns the new state on a confirmed change. Settling into the
    /// very first state isn't a change, so starting the app never fires alerts.
    pub fn update(&mut self, seen: Option<State>, confirm: u32) -> Option<State> {
        if seen.is_none() || seen == self.state {
            self.pending = None;
            self.count = 0;
            return None;
        }
        if seen != self.pending {
            self.pending = seen;
            self.count = 0;
        }
        self.count += 1;
        if self.count < confirm.max(1) {
            return None;
        }
        self.pending = None;
        self.count = 0;
        let first = self.state.is_none();
        self.state = seen;
        if first {
            None
        } else {
            seen
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use State::*;

    #[test]
    fn diff_counts_pixels_over_tolerance() {
        let base = [100u8; 16];
        let mut cur = base;
        cur[0] = 120; // within tolerance
        cur[4] = 140; // over
        cur[15] = 0; // alpha is ignored
        assert_eq!(diff_percent(&cur, &base, None, 30), 25.0);
    }

    #[test]
    fn masked_pixels_do_not_count() {
        let base = [100u8; 16];
        let mut cur = base;
        cur[4] = 200;
        assert_eq!(diff_percent(&cur, &base, Some(&[0, 1, 0, 0]), 30), 0.0);
        assert_eq!(diff_percent(&cur, &base, Some(&[1, 0, 1, 1]), 30), 100.0);
        assert_eq!(diff_percent(&cur, &base, Some(&[1; 4]), 30), 0.0);
    }

    #[test]
    fn band() {
        let d = Detect { min_percent: 5.0, max_percent: 80.0, ..Default::default() };
        assert_eq!(classify(4.9, &d), Some(Match));
        assert_eq!(classify(5.0, &d), Some(Differ));
        assert_eq!(classify(81.0, &d), None);
    }

    #[test]
    fn full_cycle_fires_once_each_way_and_ignores_blips() {
        let mut d = Detector::default();
        let seq = [Match, Match, Differ, Match, Differ, Differ, Differ, Match, Match, Match];
        let fired: Vec<_> = seq.iter().filter_map(|s| d.update(Some(*s), 2)).collect();
        assert_eq!(fired, [Differ, Match]);
    }

    #[test]
    fn covered_slot_keeps_state() {
        let mut d = Detector::default();
        d.update(Some(Differ), 1);
        assert_eq!(d.update(None, 1), None);
        assert_eq!(d.state, Some(Differ));
    }
}
