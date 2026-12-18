//! Grabs many small areas with few screen copies. Each copy waits for the next
//! monitor refresh whatever its size, so one copy per slot would be slow.
use crate::{model::Rect, surface::Surface};

/// Up to about this many pixels a copy costs the same as a tiny one.
const CHEAP: i64 = 400_000;

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

/// Joins areas as long as the joined rectangle stays cheap. Returns the rectangles
/// and, for each area, which one holds it.
fn join(areas: &[Rect]) -> (Vec<Rect>, Vec<usize>) {
    let mut groups: Vec<(Rect, Vec<usize>)> = areas.iter().enumerate().map(|(i, r)| (*r, vec![i])).collect();
    loop {
        let mut best: Option<(i64, usize, usize)> = None;
        for a in 0..groups.len() {
            for b in a + 1..groups.len() {
                let u = union(groups[a].0, groups[b].0);
                let size = u.w as i64 * u.h as i64;
                if size <= CHEAP && best.is_none_or(|x| size < x.0) {
                    best = Some((size, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { break };
        let (r, members) = groups.remove(b);
        groups[a].0 = union(groups[a].0, r);
        groups[a].1.extend(members);
    }
    let mut home = vec![0; areas.len()];
    for (g, (_, members)) in groups.iter().enumerate() {
        members.iter().for_each(|m| home[*m] = g);
    }
    (groups.into_iter().map(|g| g.0).collect(), home)
}

#[derive(Default)]
pub struct Grabber {
    areas: Vec<Rect>,
    rects: Vec<Rect>,
    home: Vec<usize>,
    shots: Vec<Surface>,
    ok: Vec<bool>,
}

impl Grabber {
    /// Copies all areas (screen coordinates) from the screen.
    pub fn grab(&mut self, areas: &[Rect]) {
        if self.areas != areas {
            (self.rects, self.home) = join(areas);
            self.areas = areas.to_vec();
            self.shots = self.rects.iter().map(|r| Surface::new(r.w, r.h)).collect();
        }
        self.ok = self.shots.iter_mut().zip(&self.rects).map(|(s, r)| s.grab(r.x, r.y)).collect();
    }

    /// Puts area `i` of the last grab into `out`. False if it could not be copied.
    pub fn read(&self, i: usize, out: &mut Surface) -> bool {
        let (g, a) = (self.home[i], self.areas[i]);
        if self.ok[g] {
            out.copy_from(&self.shots[g], a.x - self.rects[g].x, a.y - self.rects[g].y);
        }
        self.ok[g]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_one_copy_and_far_areas_are_not_joined() {
        let mut v: Vec<Rect> = (0..12).map(|i| Rect { x: 500 + i * 42, y: 10, w: 40, h: 40 }).collect();
        v.push(Rect { x: 2300, y: 1300, w: 80, h: 20 });
        let (rects, home) = join(&v);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[home[0]], Rect { x: 500, y: 10, w: 11 * 42 + 40, h: 40 });
        assert_eq!(rects[home[12]], v[12]);
        assert!(join(&[]).0.is_empty());
    }
}
