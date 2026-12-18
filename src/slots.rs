//! Finds skill slots in a screenshot, so the user doesn't have to hit exact pixels.
use crate::model::Rect;

/// A BGRA picture.
#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub px: &'a [u8],
    pub w: i32,
    pub h: i32,
}

impl Image<'_> {
    fn light(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return 0;
        }
        let i = ((y * self.w + x) * 4) as usize;
        self.px[i].max(self.px[i + 1]).max(self.px[i + 2])
    }
}

const MIN: i32 = 20;
const MAX: i32 = 100;

/// The slot around a point: a square picture with a black line on all four sides.
pub fn snap(img: Image, cx: i32, cy: i32) -> Option<Rect> {
    // Work in a window around the point; sums along rows and columns make each guess cheap.
    let n = MAX * 2 + 4;
    let (ox, oy) = (cx - MAX - 2, cy - MAX - 2);
    let at = |x: i32, y: i32| img.light(ox + x, oy + y) as i32;
    let size = (n + 1) as usize;
    let idx = |x: i32, y: i32| y as usize * size + x as usize;
    // Each cell says "black line here, picture next to it" for one of the four sides.
    let mut sums = vec![vec![0i32; size * size]; 4];
    let edge = |line: i32, inside: i32| (line < 45) as i32 * (1 + 2 * (inside > line + 25) as i32);
    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let here = at(x, y);
            let v = [edge(here, at(x + 1, y)), edge(here, at(x - 1, y)), edge(here, at(x, y + 1)), edge(here, at(x, y - 1))];
            for (side, v) in v.into_iter().enumerate() {
                // left / right lines run down, top / bottom lines run across
                let before = if side < 2 { idx(x, y - 1) } else { idx(x - 1, y) };
                sums[side][idx(x, y)] = sums[side][before] + v;
            }
        }
    }
    let (px, py) = (MAX + 2, MAX + 2);
    let mut best: Option<(i32, Rect)> = None;
    for s in MIN..=MAX {
        for y in (py - s + 1).max(2)..=py.min(n - s - 3) {
            for x in (px - s + 1).max(2)..=px.min(n - s - 3) {
                let down = |side: usize, x: i32| sums[side][idx(x, y + s - 1)] - sums[side][idx(x, y - 1)];
                let across = |side: usize, y: i32| sums[side][idx(x + s - 1, y)] - sums[side][idx(x - 1, y)];
                let sides = [down(0, x - 1), down(1, x + s), across(2, y - 1), across(3, y + s)];
                // Full marks are 3 per pixel; every side needs an unbroken line and some picture.
                let worst = sides.iter().min().unwrap() * 100 / (3 * s);
                let mean = sides.iter().sum::<i32>() * 100 / (12 * s);
                if worst < 48 || mean < 62 {
                    continue;
                }
                // Slots that touch: several together are framed too, but a slot's own
                // line runs right through the middle of that.
                let line = |v: i32| v * 100 / (3 * s) >= 48;
                let inner = (s / 4)..=(s * 3 / 4);
                let split = inner.clone().any(|d| line(down(0, x + d)) || line(down(1, x + d)) || line(across(2, y + d)) || line(across(3, y + d)));
                if split {
                    continue;
                }
                // Same quality: prefer the larger one, since icons can contain framed parts.
                let score = mean * 4 + worst + s;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, Rect { x: ox + x, y: oy + y, w: s, h: s }));
                }
            }
        }
    }
    // An empty slot is a frame around nothing.
    let r = best?.1;
    let lit = (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).filter(|p| img.light(p.0, p.1) > 30);
    (lit.count() as i32 * 10 > r.w * r.h * 3).then_some(r)
}

/// All slots of the same size on a straight line from `first` to `last`.
/// Gaps between blocks of slots don't matter, and empty slots are left out.
pub fn line(img: Image, first: Rect, last: Rect) -> Vec<Rect> {
    let centre = |r: Rect| ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32);
    let ((x0, y0), (x1, y1)) = (centre(first), centre(last));
    let steps = (((x1 - x0).abs().max((y1 - y0).abs())) / (first.w as f32 / 3.0)).ceil().max(1.0) as i32;
    let mut out = vec![first];
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let Some(r) = snap(img, (x0 + (x1 - x0) * t) as i32, (y0 + (y1 - y0) * t) as i32) else { continue };
        let same_size = (r.w - first.w).abs() <= 2;
        let seen = out.iter().any(|o| (o.x - r.x).abs() < r.w / 2 && (o.y - r.y).abs() < r.h / 2);
        if same_size && !seen {
            out.push(Rect { w: first.w, h: first.h, ..r });
        }
    }
    out
}

/// Looks for a slot picture anywhere in the image, nearest to `near` first on a tie.
/// Returns its place; the size differs if the game's interface is scaled.
pub fn locate(img: Image, pic: Image, near: (i32, i32)) -> Option<Rect> {
    if let Some((_, r)) = locate_at(img, pic, near, 14) {
        return Some(r);
    }
    let mut best: Option<(i32, Rect)> = None;
    for scale in [1.25f32, 1.333, 1.5, 2.0, 0.8, 0.75, 0.667, 0.5] {
        let (w, h) = ((pic.w as f32 * scale).round() as i32, (pic.h as f32 * scale).round() as i32);
        if w < MIN || h < MIN {
            continue;
        }
        let px = crate::render::resize(pic.px, pic.w, pic.h, w, h);
        if let Some(hit) = locate_at(img, Image { px: &px, w, h }, near, 30) {
            if best.is_none_or(|b| hit.0 < b.0) {
                best = Some(hit);
            }
        }
    }
    best.map(|b| b.1)
}

/// Also returns how different it is, comparable between picture sizes.
fn locate_at(img: Image, pic: Image, near: (i32, i32), allowed: i32) -> Option<(i32, Rect)> {
    if pic.w > img.w || pic.h > img.h {
        return None;
    }
    // A coarse set of points decides quickly that a place is wrong.
    let mut points = vec![];
    let step = (pic.w / 12).max(1);
    for y in (step / 2..pic.h).step_by(step as usize) {
        for x in (step / 2..pic.w).step_by(step as usize) {
            let i = ((y * pic.w + x) * 4) as usize;
            points.push((x, y, [pic.px[i] as i32, pic.px[i + 1] as i32, pic.px[i + 2] as i32]));
        }
    }
    // A picture without detail would match everywhere.
    let mean = points.iter().map(|p| p.2[1]).sum::<i32>() / points.len() as i32;
    if points.iter().map(|p| (p.2[1] - mean).abs()).sum::<i32>() < 12 * points.len() as i32 {
        return None;
    }
    // Scattered order, so a partly similar place fails early too.
    let n = points.len();
    let order: Vec<usize> = (0..n).map(|i| i * 61 % n).collect();
    let distinct = order.iter().collect::<std::collections::HashSet<_>>().len() == n;
    let limit = allowed * 3 * n as i32;
    let mut best: Option<(i32, Rect)> = None;
    for y in 0..=img.h - pic.h {
        'place: for x in 0..=img.w - pic.w {
            let mut sum = 0;
            for k in 0..n {
                let (dx, dy, c) = &points[if distinct { order[k] } else { k }];
                let i = (((y + dy) * img.w + x + dx) * 4) as usize;
                sum += (0..3).map(|j| (img.px[i + j] as i32 - c[j]).abs()).sum::<i32>();
                if sum > limit {
                    continue 'place;
                }
            }
            let far = ((x - near.0).abs() + (y - near.1).abs()) / 50;
            if best.is_none_or(|b| sum + far < b.0) {
                best = Some((sum + far, Rect { x, y, w: pic.w, h: pic.h }));
            }
        }
    }
    best.map(|b| (b.0 * 100 / n as i32, b.1))
}

/// One line of the game's buff window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BuffRow {
    /// The small icon at its left, in the picture's coordinates.
    pub icon: Rect,
    /// The icon and the start of the name: what tells it from buffs with the same icon.
    pub line: Rect,
    /// Its name is white (running), not grey.
    pub running: bool,
}

/// How much of a buff's name is compared, in pixels.
pub const NAME_W: i32 = 66;

/// Splits a picture of the buff window into its lines: a column of small framed icons,
/// each followed by the buff's name.
pub fn buff_rows(img: &Image) -> Vec<BuffRow> {
    let hot = |x: i32, y: i32| {
        let i = ((y * img.w + x) * 4) as usize;
        let (b, g, r) = (img.px[i], img.px[i + 1], img.px[i + 2]);
        let (hi, lo) = (b.max(g).max(r), b.min(g).min(r));
        hi - lo > 40 || hi > 150
    };
    // The icon column is the busiest one near the left.
    let cols: Vec<u32> = (0..img.w.min(160)).map(|x| (0..img.h).filter(|&y| hot(x, y)).count() as u32).collect();
    let Some(&top) = cols.iter().max().filter(|m| **m >= 8) else { return vec![] };
    let Some(x0) = cols.iter().position(|c| *c * 2 >= top) else { return vec![] };
    let x1 = (x0..cols.len()).take_while(|&x| cols[x] * 7 >= top).last().unwrap_or(x0);
    let (x0, x1) = (x0 as i32, x1 as i32);
    let side = x1 - x0 + 1;
    if !(10..=32).contains(&side) {
        return vec![];
    }
    let on: Vec<bool> = (0..img.h).map(|y| (x0..=x1).filter(|&x| hot(x, y)).count() >= 2).collect();
    let mut rows = vec![];
    let mut y = 0;
    while y < img.h {
        if !on[y as usize] {
            y += 1;
            continue;
        }
        // A line may have a row or two with little colour in it.
        let (start, mut end, mut gap) = (y, y, 0);
        while y < img.h && gap <= 2 {
            if on[y as usize] {
                (end, gap) = (y, 0);
            } else {
                gap += 1;
            }
            y += 1;
        }
        let h = end - start + 1;
        if h >= side - 4 && h <= side + 6 && start + side <= img.h {
            let icon = Rect { x: x0, y: start, w: side, h: side };
            let text = (x1 + 3..img.w.min(x1 + 160)).flat_map(|x| (start..start + side).map(move |y| (x, y)));
            let running = text.into_iter().any(|(x, y)| {
                let i = ((y * img.w + x) * 4) as usize;
                img.px[i].min(img.px[i + 1]).min(img.px[i + 2]) >= 200
            });
            let line = Rect { w: (side + NAME_W).min(img.w - x0), ..icon };
            rows.push(BuffRow { icon, line, running });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows of skill slots cut from a screenshot: 1190 x 112, RGB.
    fn bars() -> Vec<u8> {
        let rgb = include_bytes!("../tests/data/skill_bars.rgb");
        rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect()
    }
    const W: i32 = 1190;
    const H: i32 = 112;

    #[test]
    fn snaps_to_every_slot_from_anywhere_inside() {
        let px = bars();
        let img = Image { px: &px, w: W, h: H };
        let top = [90, 134, 190, 234, 278, 422, 466, 510];
        let bottom = [2, 46, 90, 134, 190];
        let slots = top.iter().map(|x| (*x, 12)).chain(bottom.iter().map(|x| (*x, 61)));
        let mut wrong = vec![];
        for (x, y) in slots {
            for (dx, dy) in [(20, 20), (5, 6), (34, 33), (6, 32)] {
                let got = snap(img, x + dx, y + dy);
                let ok = got.is_some_and(|r| (r.x - x).abs() <= 1 && (r.y - y).abs() <= 1 && (r.w - 40).abs() <= 1);
                if !ok {
                    wrong.push((x, y, dx, dy, got));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn line_skips_gaps_and_empty_slots() {
        let px = bars();
        let r = |x| Rect { x, y: 12, w: 40, h: 40 };
        let mut xs: Vec<i32> = line(Image { px: &px, w: W, h: H }, r(90), r(510)).iter().map(|r| r.x).collect();
        xs.sort();
        assert_eq!(xs, [90, 134, 190, 234, 278, 378, 422, 466, 510]);
    }

    #[test]
    fn finds_a_moved_slot_also_when_scaled() {
        let px = bars();
        let cut = |x: i32, y: i32| -> Vec<u8> {
            (y..y + 40).flat_map(|y| px[((y * W + x) * 4) as usize..((y * W + x + 40) * 4) as usize].to_vec()).collect()
        };
        let pic = cut(234, 12);
        let pic = Image { px: &pic, w: 40, h: 40 };
        let r = locate(Image { px: &px, w: W, h: H }, pic, (900, 50)).unwrap();
        assert_eq!((r.x, r.y, r.w), (234, 12, 40));
        for f in [1.5f32, 0.75] {
            let (w, h) = ((W as f32 * f) as i32, (H as f32 * f) as i32);
            let big = crate::render::resize(&px, W, H, w, h);
            let r = locate(Image { px: &big, w, h }, pic, (0, 0)).unwrap();
            assert!((r.x as f32 - 234.0 * f).abs() <= 2.0 && (r.w as f32 - 40.0 * f).abs() <= 1.0, "{f}: {r:?}");
        }
    }

    /// Recorded in game: an inventory-like block of slots that touch, 4 x 5, 200 x 230 RGB.
    /// Four slots together also have a frame all round; that is not one slot.
    #[test]
    fn slots_that_touch_are_found_one_by_one() {
        let rgb = include_bytes!("../tests/data/slot_grid.rgb");
        let px: Vec<u8> = rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let img = Image { px: &px, w: 200, h: 230 };
        let mut wrong = vec![];
        for cy in [23, 68, 113, 158, 203] {
            for cx in [33, 78, 123, 168] {
                for (dx, dy) in [(0, 0), (-12, -12), (12, 12), (12, -12)] {
                    let got = snap(img, cx + dx, cy + dy);
                    // The candles fade to black at the frame: no slot is better than a wrong one.
                    if (cx, cy) == (78, 23) && got.is_none() {
                        continue;
                    }
                    if !got.is_some_and(|r| (36..=46).contains(&r.w) && r.x <= cx + dx && r.x + r.w > cx + dx && r.y <= cy + dy && r.y + r.h > cy + dy) {
                        wrong.push((cx + dx, cy + dy, got));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong: {wrong:?}", wrong.len());
    }

    /// Recorded in game: the buff window, five fixed lines (one running) and nine running.
    #[test]
    fn splits_the_buff_window_into_lines() {
        let rgb = include_bytes!("../tests/data/buff_window.rgb");
        let px: Vec<u8> = rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let rows = buff_rows(&Image { px: &px, w: 120, h: 385 });
        let ys: Vec<i32> = rows.iter().map(|r| r.icon.y).collect();
        assert_eq!(ys, [9, 35, 61, 87, 113, 149, 175, 201, 227, 253, 279, 305, 331, 357]);
        assert!(rows.iter().all(|r| (r.icon.x, r.icon.w, r.icon.h) == (13, 16, 16)), "{rows:?}");
        let running: Vec<bool> = rows.iter().map(|r| r.running).collect();
        assert_eq!(running, [false, false, true, false, false, true, true, true, true, true, true, true, true, true]);
    }
}
