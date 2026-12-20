//! Reads the time left that the buff window shows on a line: "3 min 40 sec", "35 sec".
//! The letters are drawn the same every time, white or red, without an outline, over a
//! see-through window; each glyph is matched to its picture, right to left.
use serde::Deserialize;
use std::collections::HashMap;

/// Height of a line of the buff window; the glyphs are kept at the same height.
pub const LINE_H: i32 = 16;
/// Glyphs may sit a pixel off from where the last one ended.
const SHIFT: [i32; 3] = [-1, 0, 1];
/// Mean difference above which a glyph doesn't fit.
const FIT: f32 = 0.08;
/// Empty columns that must lie left of the time, between it and the buff's name.
const GAP: i32 = 8;

#[derive(Deserialize)]
struct Raw {
    w: i32,
    rows: Vec<String>,
}

struct Glyph {
    text: String,
    w: i32,
    /// Ink 0..1, row by row.
    ink: Vec<f32>,
}

pub struct TimeReader {
    glyphs: Vec<Glyph>,
}

impl Default for TimeReader {
    fn default() -> Self {
        let raw: HashMap<String, Raw> = serde_json::from_str(include_str!("../assets/buff_time_glyphs.json")).expect("glyph pictures");
        let glyphs = raw
            .into_iter()
            .map(|(text, r)| {
                let ink = r.rows.iter().flat_map(|row| row.bytes().map(|b| (b - b'0') as f32 / 9.0)).collect();
                Glyph { text, w: r.w, ink }
            })
            .collect();
        Self { glyphs }
    }
}

/// How much a pixel looks like the letters: white, or the red used near the end.
fn ink(p: &[u8]) -> f32 {
    let (b, g, r) = (p[0] as i32, p[1] as i32, p[2] as i32);
    let white = r.min(g).min(b);
    let red = if r > 120 && g < 110 && b < 110 { r } else { 0 };
    ((white.max(red) - 60) as f32 / 195.0).clamp(0.0, 1.0)
}

impl TimeReader {
    /// Like `read`, but the time may end before `to`: the game can show through the
    /// window's right part. Where it ended last time is tried first.
    pub fn read_line(&self, px: &[u8], w: i32, y: i32, from: i32, to: i32, right: &mut Option<i32>) -> Option<f32> {
        if let Some(r) = right.filter(|r| *r > from && *r <= to) {
            if let Some(v) = self.read(px, w, y, from, r) {
                return Some(v);
            }
        }
        let has_ink = |x: i32| (0..LINE_H).any(|r| ink(&px[(((y + r) * w + x) * 4) as usize..][..4]) >= 0.3);
        if y < 0 || (y + LINE_H) * w * 4 > px.len() as i32 {
            return None;
        }
        // Each place where something ends, right to left, within the window's right part.
        let ends = (from + 1..to).rev().take(90).filter(|&x| has_ink(x - 1) && !has_ink(x)).chain([to]);
        for r in ends.take(8) {
            if let Some(v) = self.read(px, w, y, from, r) {
                *right = Some(r);
                return Some(v);
            }
        }
        None
    }

    /// Seconds left on the line whose top is row `y` of a BGRA picture `w` wide, reading
    /// columns `from..to`. None unless the whole time is understood.
    pub fn read(&self, px: &[u8], w: i32, y: i32, from: i32, to: i32) -> Option<f32> {
        parse(&self.tokens(px, w, y, from, to)?)
    }

    /// A bare number of seconds, as under the icons on a boss: "29". Minutes ("4M") give None.
    pub fn read_plain(&self, px: &[u8], w: i32, y: i32, from: i32, to: i32) -> Option<f32> {
        let t = self.tokens(px, w, y, from, to)?;
        let digits = (1..=2).contains(&t.len()) && t.iter().all(|t| t.len() == 1 && t.as_bytes()[0].is_ascii_digit());
        if digits { t.concat().parse().ok() } else { None }
    }

    fn tokens(&self, px: &[u8], w: i32, y: i32, from: i32, to: i32) -> Option<Vec<&str>> {
        if y < 0 || from < 0 || to > w || (y + LINE_H) * w * 4 > px.len() as i32 {
            return None;
        }
        let cols: Vec<[f32; LINE_H as usize]> = (from..to)
            .map(|x| std::array::from_fn(|r| ink(&px[(((y + r as i32) * w + x) * 4) as usize..][..4])))
            .collect();
        let at = |x: i32, r: usize| cols[(x - from) as usize][r];
        let empty = |x: i32| (0..LINE_H as usize).all(|r| at(x, r) < 0.3);
        let mut x = to;
        let mut found = vec![];
        loop {
            let end = x;
            while x > from && empty(x - 1) {
                x -= 1;
            }
            // A wide gap after the time: what follows is the buff's name.
            if x <= from || (!found.is_empty() && end - x >= GAP) {
                break;
            }
            let mut best: Option<(f32, &Glyph, i32)> = None;
            for g in &self.glyphs {
                for dx in SHIFT {
                    let right = x + dx;
                    if right - g.w < from || right > to {
                        continue;
                    }
                    let mut sum = 0.0;
                    for r in 0..LINE_H as usize {
                        for c in 0..g.w {
                            sum += (at(right - g.w + c, r) - g.ink[r * g.w as usize + c as usize]).abs();
                        }
                    }
                    let s = sum / (g.w * LINE_H) as f32;
                    if best.is_none_or(|b| s < b.0) {
                        best = Some((s, g, dx));
                    }
                }
            }
            match best {
                Some((s, g, dx)) if s <= FIT => {
                    found.push(g.text.as_str());
                    x += dx - g.w;
                }
                _ => break,
            }
        }
        // Something left of what was read, close to it: only part of the time was understood.
        let x = (x..to).find(|&c| !empty(c)).unwrap_or(x);
        if (x - GAP..x).any(|c| c >= from && !empty(c)) {
            return None;
        }
        found.reverse();
        Some(found)
    }
}

fn parse(tokens: &[&str]) -> Option<f32> {
    let (mut secs, mut num, mut any) = (0.0, String::new(), false);
    for t in tokens {
        if t.chars().all(|c| c.is_ascii_digit()) {
            num.push_str(t);
            continue;
        }
        let unit = match *t {
            "sec" => 1.0,
            "min" => 60.0,
            _ => return None,
        };
        secs += num.parse::<f32>().ok()? * unit;
        num.clear();
        any = true;
    }
    (any && num.is_empty()).then_some(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded in game: Berserker's Fury's time, white then red, and twice covered by
    /// the inventory.
    #[test]
    fn reads_the_buff_window_time() {
        const DATA: &[u8] = include_bytes!("../tests/data/buff_times.rgb");
        let want = [Some(220.0), Some(219.0), Some(180.0), Some(121.0), Some(120.0), Some(70.0), Some(44.0), Some(35.0), Some(11.0), Some(5.0), Some(0.0), None, None];
        let r = TimeReader::default();
        let (w, h) = (160, LINE_H);
        for (k, f) in DATA.chunks_exact((w * h * 3) as usize).enumerate() {
            let px: Vec<u8> = f.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            assert_eq!(r.read(&px, w, 0, 0, w), want[k], "frame {k}");
        }
    }

    #[test]
    fn a_time_it_only_partly_knows_is_no_time() {
        assert_eq!(parse(&["3", "min", "40", "sec"]), Some(220.0));
        assert_eq!(parse(&["40"]), None);
        assert_eq!(parse(&["Hour(s)", "27", "min"]), None);
    }
}
