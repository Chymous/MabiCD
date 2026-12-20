//! The panel above the boss's health bar: which debuffs are missing or about to run out.
//! It goes where the bar goes, and is not there without one.
use crate::{
    boss,
    engine::create_window,
    item::text_image,
    model::Rect,
    render,
    surface::Surface,
    win,
};
use std::ptr;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const FONT: &str = "Segoe UI Semibold";
/// Height of a line at size 1, and the space around things.
const LINE: f32 = 26.0;
const GAP: i32 = 6;
/// Orange-red for missing, amber for about to run out; 0xRRGGBB.
const MISSING: u32 = 0xE8604C;
const ENDING: u32 = 0xF0B840;

/// One debuff in the panel.
#[derive(Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    /// Its picture, BGRA, and the size of that.
    pub icon: Vec<u8>,
    pub size: (i32, i32),
    /// Seconds left; None = missing.
    pub left: Option<u32>,
}

/// Where the panel's bottom middle goes: right above the strip with the boss's icons. Only
/// that strip is read, so the panel is never taken for a part of it.
pub fn anchor(bar: Rect, up: i32) -> (i32, i32) {
    (bar.x + bar.w / 2, boss::strip_top(bar) - 4 - up)
}

/// A piece of text, cut to its width: (coverage 0-255, width).
fn text(s: &str, h: i32) -> (Vec<u8>, i32) {
    let w = (s.chars().count() as i32 + 2) * h;
    let t = text_image(s, FONT, 0.58, w, h);
    let px = t.bytes();
    let used = |x: i32| (0..h).any(|y| px[((y * w + x) * 4 + 1) as usize] > 0);
    let Some(x0) = (0..w).find(|x| used(*x)) else { return (vec![], 0) };
    let x1 = (x0..w).rev().find(|x| used(*x)).unwrap_or(x0) + 1;
    let cut = (0..h).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| px[((y * w + x) * 4 + 1) as usize]).collect();
    (cut, x1 - x0)
}

/// Puts things of the given widths on lines at most `max` wide: the line of each.
fn wrap(widths: &[i32], max: i32) -> Vec<usize> {
    let (mut line, mut x) = (0, 0);
    widths
        .iter()
        .map(|w| {
            if x > 0 && x + w > max {
                (line, x) = (line + 1, 0);
            }
            x += w + GAP;
            line
        })
        .collect()
}

/// The panel's picture, premultiplied BGRA, and its size.
pub fn picture(entries: &[Entry], size: f32, max_w: i32) -> (Vec<u8>, i32, i32) {
    let h = (LINE * size).round() as i32;
    let (pad, pic) = (h / 5, h - h / 5 * 2);
    struct Chip<'a> {
        entry: Option<&'a Entry>,
        text: (Vec<u8>, i32),
        w: i32,
    }
    let mut chips = vec![];
    if entries.iter().any(|e| e.left.is_none()) {
        let t = text("Missing", h);
        chips.push(Chip { entry: None, w: t.1 + pad * 4, text: t });
    }
    for e in entries {
        let t = text(&e.left.map_or(e.name.clone(), |s| format!("{}  {s}", e.name)), h);
        chips.push(Chip { entry: Some(e), w: pad * 4 + pic + t.1, text: t });
    }
    let widths: Vec<i32> = chips.iter().map(|c| c.w).collect();
    let lines = wrap(&widths, max_w);
    let count = lines.last().map_or(0, |l| l + 1);
    let line_w = |l: usize| {
        let v: Vec<i32> = widths.iter().zip(&lines).filter(|x| *x.1 == l).map(|x| *x.0).collect();
        v.iter().sum::<i32>() + GAP * (v.len() as i32 - 1)
    };
    let w = (0..count).map(line_w).max().unwrap_or(1).max(1);
    let full_h = (count as i32 * (h + GAP) - GAP).max(1);
    let mut out = vec![0u8; (w * full_h * 4) as usize];
    let (mut x, mut last) = (0, usize::MAX);
    for (c, &l) in chips.iter().zip(&lines) {
        if l != last {
            (x, last) = ((w - line_w(l)) / 2, l);
        }
        let y = l as i32 * (h + GAP);
        let color = if c.entry.is_some_and(|e| e.left.is_some()) { ENDING } else { MISSING };
        let bgr = |c: u32| [c & 255, c >> 8 & 255, c >> 16 & 255];
        let mut put = |px: i32, py: i32, c: [u32; 3], a: u32| {
            let i = (((y + py) * w + x + px) * 4) as usize;
            for k in 0..3 {
                out[i + k] = ((c[k] * a + out[i + k] as u32 * (255 - a)) / 255) as u8;
            }
            out[i + 3] = (a + out[i + 3] as u32 * (255 - a) / 255) as u8;
        };
        // A dark plate with the corners taken off; the word "Missing" has a coloured one.
        for py in 0..h {
            for px in 0..c.w {
                let corner = px.min(c.w - 1 - px) + py.min(h - 1 - py) < 2;
                if !corner {
                    match c.entry {
                        None => put(px, py, bgr(MISSING), 235),
                        Some(_) if py >= h - 2 => put(px, py, bgr(color), 255),
                        Some(_) => put(px, py, [20, 16, 16], 215),
                    }
                }
            }
        }
        let mut tx = pad * 2;
        if let Some(e) = c.entry {
            let icon = render::resize(&e.icon, e.size.0, e.size.1, pic, pic);
            for (i, p) in icon.chunks_exact(4).enumerate() {
                put(pad + i as i32 % pic, pad - 1 + i as i32 / pic, [p[0] as u32, p[1] as u32, p[2] as u32], 255);
            }
            tx = pad * 2 + pic + pad / 2;
        }
        let ink = if c.entry.is_some_and(|e| e.left.is_some()) { bgr(ENDING) } else { [255; 3] };
        for (i, a) in c.text.0.iter().enumerate() {
            let i = i as i32;
            put(tx + i % c.text.1, i / c.text.1, ink, *a as u32);
        }
        x += c.w + GAP;
    }
    (out, w, full_h)
}

pub struct Panel {
    pub hwnd: HWND,
    out: Surface,
    drawn: Option<(Vec<Entry>, f32, i32)>,
    at: (i32, i32),
    visible: bool,
}

impl Panel {
    pub fn new() -> Self {
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        Self { hwnd: unsafe { create_window(ex, "MabiCD overlay") }, out: Surface::new(1, 1), drawn: None, at: (0, 0), visible: false }
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.visible) {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Shows the entries with the bottom middle of the panel at `at`.
    pub fn show(&mut self, entries: Vec<Entry>, size: f32, max_w: i32, at: (i32, i32)) {
        if entries.is_empty() {
            return self.hide();
        }
        // The bar's edges are found a pixel or so off now and then: don't tremble with it.
        let moved = (at.0 - self.at.0).abs() > 24 || (at.1 - self.at.1).abs() > 5 || !self.visible;
        let key = (entries, size, max_w);
        let changed = self.drawn.as_ref() != Some(&key);
        if moved {
            self.at = at;
        }
        if changed {
            let (px, w, h) = picture(&key.0, size, max_w);
            if (self.out.w, self.out.h) != (w, h) {
                self.out = Surface::new(w, h);
            }
            self.out.bytes_mut().copy_from_slice(&px);
            self.drawn = Some(key);
        }
        if moved || changed {
            unsafe {
                let dst = POINT { x: self.at.0 - self.out.w / 2, y: self.at.1 - self.out.h };
                let (size, src) = (SIZE { cx: self.out.w, cy: self.out.h }, POINT { x: 0, y: 0 });
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                UpdateLayeredWindow(self.hwnd, ptr::null_mut(), &dst, &size, self.out.dc, &src, 0, &blend, ULW_ALPHA);
            }
        }
        if !std::mem::replace(&mut self.visible, true) {
            unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    /// Like `Item::keep_above`.
    pub fn keep_above(&self, game: HWND) -> bool {
        let lost = self.visible && win::in_front(game, self.hwnd);
        if lost {
            win::raise(self.hwnd);
        }
        lost
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{boss::tests as b, slots::Image};

    #[test]
    fn lines_are_filled_in_order() {
        assert_eq!(wrap(&[50, 50, 50], 106), [0, 0, 1]);
        assert_eq!(wrap(&[200, 10], 100), [0, 1], "too wide ones get their own line");
    }

    /// The panel can be in the picture that is read, when overlays aren't hidden from it.
    #[test]
    fn the_panel_does_not_disturb_what_is_read() {
        let shot = b::boss();
        let extra = 110;
        let h = b::H + extra;
        let mut px = vec![90u8; (b::W * extra * 4) as usize];
        px.extend(&shot);
        let bar = boss::find_bar(&Image { px: &px, w: b::W, h }).expect("the bar");
        let icons = boss::icons(&Image { px: &px, w: b::W, h }, bar);
        assert_eq!(icons.len(), 12);
        let names = ["Deathmark", "Mir", "Whale", "Purrling", "Kart Balloon", "Increased Damage Taken", "Fateweaver", "Cwn Annwn", "Wand Down", "X"];
        for size in [0.8, 0.85, 1.0, 1.5] {
            for n in 1..=names.len() {
                let entries: Vec<Entry> = names[..n]
                    .iter()
                    .enumerate()
                    .map(|(i, s)| Entry { name: s.to_string(), icon: b::cut(&shot, Rect { y: icons[i].y - extra, ..icons[i] }), size: (14, 14), left: (i % 4 == 3).then_some(7) })
                    .collect();
                let (p, w, ph) = picture(&entries, size, bar.w);
                let (x0, y0) = anchor(bar, 0);
                let (x0, y0) = (x0 - w / 2, y0 - ph);
                let mut with = px.clone();
                for y in 0..ph {
                    for x in 0..w {
                        let (tx, ty) = (x0 + x, y0 + y);
                        if ty < 0 || tx < 0 || tx >= b::W {
                            continue;
                        }
                        let (i, j) = (((ty * b::W + tx) * 4) as usize, ((y * w + x) * 4) as usize);
                        let a = p[j + 3] as u32;
                        for k in 0..3 {
                            with[i + k] = (p[j + k] as u32 + with[i + k] as u32 * (255 - a) / 255) as u8;
                        }
                    }
                }
                let img = Image { px: &with, w: b::W, h };
                assert_eq!(boss::find_bar(&img), Some(bar), "{n} entries at size {size}");
                assert_eq!(boss::icons(&img, bar), icons, "{n} entries at size {size}");
            }
        }
    }

    /// Development aid: MABI_BOSS=<600x160 RGB frames, ten a second, from 980,1140>
    /// MABI_FULL=<2560x1440 RGB frames> MABI_PROFILE=<json> MABI_OUT=<folder>
    /// cargo test --release panel_on_video -- --ignored --nocapture
    #[test]
    #[ignore]
    fn panel_on_video() {
        use crate::{item::Item, model::Profile};
        use std::time::{Duration, Instant};
        let env = |n: &str| std::env::var(n).unwrap();
        let bgra = |f: &[u8]| -> Vec<u8> { f.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect() };
        let p: Profile = serde_json::from_str(&std::fs::read_to_string(env("MABI_PROFILE")).unwrap()).unwrap();
        let mut items: Vec<Item> = p.trackers.into_iter().filter(|t| t.boss).map(|t| Item::new(t, false)).collect();
        let start = Instant::now();
        let (mut last, mut had, mut shows) = (vec![], None, crate::item::BarShows::default());
        for (i, f) in std::fs::read(env("MABI_BOSS")).unwrap().chunks_exact(600 * 160 * 3).enumerate().step_by(2) {
            let (px, now) = (bgra(f), start + Duration::from_millis(i as u64 * 100));
            for it in &mut items {
                it.feed_boss(&px, now);
            }
            shows.update(&mut items, now);
            let bar = boss::find_bar(&Image { px: &px, w: 600, h: 160 }).is_some();
            if had != Some(bar) {
                had = Some(bar);
                eprintln!("{:6.1}s  bar {}", i as f32 / 10.0, if bar { "there" } else { "not there" });
            }
            let e: Vec<Entry> = items.iter().filter_map(|it| it.boss_entry(now)).collect();
            let names: Vec<String> = e.iter().map(|e| format!("{}{}", e.name, if e.left.is_some() { " (ending)" } else { "" })).collect();
            if names != last {
                eprintln!("{:6.1}s  panel: {}", i as f32 / 10.0, if names.is_empty() { "nothing".into() } else { names.join(", ") });
                last = names;
            }
            if let (true, Some(b)) = ([200, 360].contains(&i), items.iter().map(|i| i.boss_bar).next()) {
                let (px, w, h) = picture(&e, 1.0, b.w);
                let (x, y) = anchor(b, 0);
                std::fs::write(format!("{}/panel{i}_{w}_{h}_{}_{}.bgra", env("MABI_OUT"), x - w / 2, y - h), px).unwrap();
            }
        }
        // Anything else on the screen that is taken for a boss's bar?
        for (k, f) in std::fs::read(env("MABI_FULL")).unwrap().chunks_exact(2560 * 1440 * 3).enumerate() {
            let full = bgra(f);
            let mut found = std::collections::BTreeSet::new();
            for y0 in (0..=1280).step_by(40) {
                for x0 in (0..=1960).step_by(70) {
                    let px: Vec<u8> = (y0..y0 + 160).flat_map(|y| full[(y * 2560 + x0) * 4..][..2400].iter().copied()).collect();
                    if let Some(b) = boss::find_bar(&Image { px: &px, w: 600, h: 160 }) {
                        found.insert((x0 as i32 + b.x, y0 as i32 + b.y, b.w, b.h));
                    }
                }
            }
            eprintln!("full frame {k}: {found:?}");
        }
    }
}
