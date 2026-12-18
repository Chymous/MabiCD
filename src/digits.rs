//! Reads the countdown number in a slot. No OCR library: Mabinogi always draws the same
//! digit with the same pixels, black outline included, so they are simply looked up.
//! That works on any icon, light or dark. A scaled interface is handled by scaling the
//! digits the same way.
use crate::model::decode_bytes;
use std::cell::Cell;

/// Numbers can be wider than their slot, so this many pixels around it are read too.
pub const MARGIN: i32 = 6;

/// The number is white, so the weakest channel tells it from coloured icon art.
fn white(p: &[u8]) -> u8 {
    p[0].min(p[1]).min(p[2])
}

/// Mabinogi's digits, 11 pixels high at normal interface size.
const PIXELS: &str = include_str!("../assets/digit_pixels.json");
const HEIGHT: i32 = 11;
/// Interface scales to try; the one that worked last is tried first.
const SCALES: [f32; 9] = [1.0, 1.25, 1.333, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0];

#[derive(serde::Deserialize)]
struct PixelFile {
    digit: char,
    w: i32,
    px: String,
}

/// A digit as the list of pixels that matter: its strokes and the outline next to them.
struct Exact {
    digit: char,
    /// Extent of the strokes.
    w: i32,
    h: i32,
    /// x, y, brightness; the brightest first, to fail fast.
    points: Vec<(i32, i32, i32)>,
}

impl Exact {
    fn load(scale: f32) -> Vec<Exact> {
        let files: Vec<PixelFile> = serde_json::from_str(PIXELS).unwrap_or_default();
        files.into_iter().filter_map(|f| Self::new(&f, scale)).collect()
    }

    fn new(f: &PixelFile, scale: f32) -> Option<Exact> {
        let px = decode_bytes(&f.px, (f.w * HEIGHT) as usize)?;
        // Pictures have one pixel of outline left and right.
        let orig = |x: i32, y: i32| {
            let inside = x >= 0 && y >= 0 && x < f.w && y < HEIGHT;
            if inside { px[(y * f.w + x) as usize] as f32 } else { 0.0 }
        };
        let (w, h) = (((f.w - 2) as f32 * scale).round() as i32, (HEIGHT as f32 * scale).round() as i32);
        let at = |x: i32, y: i32| {
            let (fx, fy) = ((x as f32 + 0.5) / scale + 0.5, (y as f32 + 0.5) / scale - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let (x0, y0) = (x0 as i32, y0 as i32);
            let top = orig(x0, y0) * (1.0 - tx) + orig(x0 + 1, y0) * tx;
            let bottom = orig(x0, y0 + 1) * (1.0 - tx) + orig(x0 + 1, y0 + 1) * tx;
            (top * (1.0 - ty) + bottom * ty).round() as i32
        };
        let mut points = vec![];
        for y in -1..=h {
            for x in -1..=w {
                if (0..9).any(|i| at(x + i % 3 - 1, y + i / 3 - 1) > 0) {
                    points.push((x, y, at(x, y)));
                }
            }
        }
        points.sort_by_key(|p| -p.2);
        Some(Exact { digit: f.digit, w, h, points })
    }

    /// Average difference with the digit's top left stroke pixel at (x, y); None if too much.
    fn score(&self, img: &[u8], w: i32, h: i32, x: i32, y: i32, allowed: i32) -> Option<i32> {
        let limit = allowed * self.points.len() as i32;
        let mut sum = 0;
        for (dx, dy, v) in &self.points {
            let (px, py) = (x + dx, y + dy);
            let have = if px < 0 || py < 0 || px >= w || py >= h { 0 } else { img[(py * w + px) as usize] as i32 };
            sum += (have - v).abs();
            if sum > limit {
                return None;
            }
        }
        Some(sum / self.points.len() as i32)
    }
}

/// Looks for a number pixel by pixel. The picture is the slot plus `MARGIN`.
fn find_exact(known: &[Exact], scale: f32, cur: &[u8], w: i32, h: i32) -> Option<f32> {
    // Resampling blurs the pixels a little, depending on where the number lands.
    let (allowed, seed) = if scale == 1.0 { (16, 200) } else { (36, 150) };
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let img: Vec<u8> = cur.chunks_exact(4).take((w * h) as usize).map(white).collect();
    if img.len() < (w * h) as usize {
        return None;
    }
    // (score, x, y, width, digit)
    let mut hits: Vec<(i32, i32, i32, i32, char)> = vec![];
    for e in known {
        for y in 0..=h - e.h {
            for x in 0..=w - e.w {
                let first = e.points[0];
                if img[((y + first.1) * w + x + first.0) as usize] < seed {
                    continue;
                }
                if let Some(s) = e.score(&img, w, h, x, y, allowed) {
                    hits.push((s, x, y, e.w, e.digit));
                }
            }
        }
    }
    hits.sort();
    let mut row: Vec<(i32, i32, i32, i32, char)> = vec![];
    for hit in hits {
        let free = row.iter().all(|r| (r.2 - hit.2).abs() <= px(1) - 1 && (hit.1 >= r.1 + r.3 || hit.1 + hit.3 <= r.1));
        if free {
            row.push(hit);
        }
    }
    row.sort_by_key(|r| r.1);
    let (first, last) = (row.first()?, row.last()?);
    let mut text = String::new();
    for (i, r) in row.iter().enumerate() {
        if i > 0 {
            let end = row[i - 1].1 + row[i - 1].3;
            let gap = r.1 - end;
            let dot = (end..r.1).any(|x| (r.2 + px(8)..r.2 + px(11)).any(|y| img[(y * w + x) as usize] >= seed));
            match gap {
                g if g >= px(5) && g <= px(10) && dot && row.len() == 2 => text.push('.'),
                g if g <= px(5) => {}
                _ => return None, // something between them was not recognised
            }
        }
        text.push(r.4);
    }
    // "0%" and key labels are digits too, but the countdown is alone in the middle.
    let off = (first.1 + last.1 + last.3 - w).abs();
    if off > px(6) || row.len() > 4 {
        return None;
    }
    text.parse().ok()
}

pub struct Reader {
    sizes: Vec<Vec<Exact>>,
    /// Index of the interface scale in use, and of the next one to try.
    scale: Cell<usize>,
    next: Cell<usize>,
}

impl Default for Reader {
    fn default() -> Self {
        Self { sizes: SCALES.iter().map(|s| Exact::load(*s)).collect(), scale: Cell::new(0), next: Cell::new(0) }
    }
}

impl Reader {
    /// The countdown shown in the slot, if any.
    pub fn read(&self, cur: &[u8], w: i32, h: i32) -> Option<f32> {
        // The scale in use, plus one other per call, so a wrong one is corrected quickly
        // without trying everything on every scan.
        let other = self.next.get();
        self.next.set((other + 1) % SCALES.len());
        [self.scale.get(), other].into_iter().find_map(|i| {
            let v = find_exact(&self.sizes[i], SCALES[i], cur, w, h)?;
            self.scale.set(i);
            Some(v)
        })
    }

    /// Like `read`, but tries every scale right away. For single pictures.
    pub fn read_once(&self, cur: &[u8], w: i32, h: i32) -> Option<f32> {
        (0..SCALES.len()).find_map(|_| self.read(cur, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bgra(rgb: &[u8]) -> Vec<u8> {
        rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect()
    }

    /// Recorded in game: the slot with its margin on cooldown. The last two frames show
    /// other windows lying over the game.
    #[test]
    fn reads_mabinogi() {
        const DATA: &[u8] = include_bytes!("../tests/data/mabinogi_countdown.rgb");
        const SHOWN: [i32; 25] = [
            364, 360, 356, 352, 348, 340, 336, 332, 328, 324, 320, 316, 312, 308, 304, 300, 296, 292, 288, 284, 280,
            276, 272, 268, 264,
        ];
        let frames = &DATA[29 * 28 * 3..];
        let r = Reader::default();
        let got: Vec<_> = frames.chunks_exact(41 * 40 * 3).map(|f| r.read_once(&bgra(f), 41, 40)).collect();
        let want: Vec<_> = SHOWN.iter().map(|v| Some(*v as f32)).chain([None, None]).collect();
        assert_eq!(got, want);
    }

    const SIDE: i32 = 40 + MARGIN * 2;

    /// A real skill icon, dark above `bright_from`, with the number drawn as the game does.
    fn slot(icon_x: i32, text: &str, bright_from: i32) -> Vec<u8> {
        let bars = bgra(include_bytes!("../tests/data/skill_bars.rgb"));
        let mut out = [0, 0, 0, 255].repeat((SIDE * SIDE) as usize);
        for y in 0..40 {
            for x in 0..40 {
                let from = (((y + 12) * 1190 + x + icon_x) * 4) as usize;
                let to = (((y + MARGIN) * SIDE + x + MARGIN) * 4) as usize;
                for c in 0..3 {
                    out[to + c] = if y < bright_from { bars[from + c] / 3 } else { bars[from + c] };
                }
            }
        }
        let all = Exact::load(1.0);
        let digits: Vec<&Exact> = text.chars().map(|c| all.iter().find(|e| e.digit == c).unwrap()).collect();
        let width = digits.iter().map(|d| d.w + 3).sum::<i32>() - 3;
        // All outlines first, then the strokes, as neighbouring outlines overlap.
        for strokes in [false, true] {
            let mut x0 = (SIDE - width) / 2;
            for d in &digits {
                for (dx, dy, v) in d.points.iter().filter(|p| (p.2 > 0) == strokes) {
                    let i = (((MARGIN + 18 + dy) * SIDE + x0 + dx) * 4) as usize;
                    out[i..i + 3].fill(*v as u8);
                }
                x0 += d.w + 3;
            }
        }
        out
    }

    #[test]
    fn reads_on_any_icon_however_dark_it_is() {
        let r = Reader::default();
        for icon in [90, 134, 190, 234, 278, 422, 466, 510] {
            for bright_from in [0, 10, 20, 30, 40] {
                for n in (1..600).step_by(13).chain([8, 11, 77, 100]) {
                    let got = r.read(&slot(icon, &n.to_string(), bright_from), SIDE, SIDE);
                    assert_eq!(got, Some(n as f32), "icon {icon}, bright from {bright_from}");
                }
                assert_eq!(r.read_once(&slot(icon, "", bright_from), SIDE, SIDE), None, "icon {icon} has no number");
            }
        }
    }

    #[test]
    fn percent_is_not_a_countdown() {
        // A skill showing "0%", from the same screenshot.
        let bars = bgra(include_bytes!("../tests/data/skill_bars.rgb"));
        let cut: Vec<u8> = (6..58).flat_map(|y| bars[(y * 1190 + 372) * 4..(y * 1190 + 424) * 4].to_vec()).collect();
        assert_eq!(Reader::default().read_once(&cut, SIDE, SIDE), None);
    }

    #[test]
    fn reads_a_scaled_interface() {
        for scale in [1.25, 1.5, 2.0] {
            let n = (SIDE as f32 * scale) as i32;
            let r = Reader::default();
            let good = (1..400)
                .step_by(7)
                .filter(|v| {
                    let big = crate::render::resize(&slot(234, &v.to_string(), 20), SIDE, SIDE, n, n);
                    r.read_once(&big, n, n) == Some(*v as f32)
                })
                .count();
            assert!(good >= 54, "{scale}: only {good} of 57");
        }
    }
}
