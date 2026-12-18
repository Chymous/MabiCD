//! Turns a slot image into a premultiplied BGRA overlay. No OS calls.
use crate::model::Sweep;

/// Transparent margin holding the border, so showing one never shifts the icon.
pub const PAD: i32 = 4;
/// Height of the name line under the icon.
pub const LABEL: i32 = 18;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub scale: f32,
    pub opacity: f32,
    pub grey: bool,
    /// 0 = untouched, 1 = black.
    pub dim: f32,
    /// 0xRRGGBB
    pub border: Option<u32>,
    /// White blend, 0-255.
    pub flash: u8,
    /// Colour (0xRRGGBB) blended over the icon, 0-255.
    pub tint: Option<(u32, u8)>,
    /// Width of the name line; 0 = no name.
    pub name_w: i32,
    /// Dotted outline: the overlay can be moved.
    pub edit: bool,
    pub sweep: Sweep,
    /// Share of the time left, for the sweep.
    pub progress: Option<f32>,
    pub text_color: u32,
}

pub fn parse_color(s: &str, default: u32) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map_or(default, |c| c & 0xFF_FFFF)
}

pub fn icon_size(w: i32, h: i32, scale: f32) -> (i32, i32) {
    let f = |v: i32| ((v as f32 * scale).round() as i32).clamp(4, 2048);
    (f(w), f(h))
}

pub fn size(w: i32, h: i32, l: &Look) -> (i32, i32) {
    let (iw, ih) = icon_size(w, h, l.scale);
    let (tw, th) = (iw + PAD * 2, ih + PAD * 2);
    if l.name_w > 0 {
        (tw.max(l.name_w), th + LABEL)
    } else {
        (tw, th)
    }
}

/// Where the icon with its margin starts; a name can be wider than the icon.
pub fn icon_left(w: i32, h: i32, l: &Look) -> i32 {
    (size(w, h, l).0 - icon_size(w, h, l.scale).0 - PAD * 2) / 2
}

/// Bilinear copy of a BGRA picture at another size.
pub fn resize(src: &[u8], w: i32, h: i32, nw: i32, nh: i32) -> Vec<u8> {
    let axis = |n: i32, src_n: i32| -> Vec<(usize, usize, u32)> {
        (0..n).map(|i| sample(i, n, src_n)).collect()
    };
    let (xs, ys) = (axis(nw, w), axis(nh, h));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for &(y0, y1, fy) in &ys {
        for &(x0, x1, fx) in &xs {
            for c in 0..3 {
                let at = |x: usize, y: usize| src[(y * w as usize + x) * 4 + c] as u32;
                let top = at(x0, y0) * (256 - fx) + at(x1, y0) * fx;
                let bot = at(x0, y1) * (256 - fx) + at(x1, y1) * fx;
                out.push(((top * (256 - fy) + bot * fy) >> 16) as u8);
            }
            out.push(255);
        }
    }
    out
}

/// Where pixel `i` of `n` falls among `src_n`: two neighbours and the share (0-256) of
/// the second. Pixel centres are aligned.
fn sample(i: i32, n: i32, src_n: i32) -> (usize, usize, u32) {
    let p = ((i as f32 + 0.5) * src_n as f32 / n as f32 - 0.5).clamp(0.0, (src_n - 1) as f32);
    let lo = p as usize;
    (lo, (lo + 1).min(src_n as usize - 1), ((p - lo as f32) * 256.0) as u32)
}

fn put(out: &mut [u8], tw: i32, x: i32, y: i32, bgr: [u32; 3], a: u32) {
    let i = ((y * tw + x) * 4) as usize;
    for c in 0..3 {
        out[i + c] = (bgr[c] * a / 255) as u8;
    }
    out[i + 3] = a as u8;
}

/// `out` must be `size()` * 4 bytes. `text` is an optional white-on-black image of the
/// icon's size holding the countdown, `name` one of the full width and `LABEL` height.
pub fn draw(src: &[u8], w: i32, h: i32, l: &Look, text: Option<&[u8]>, name: Option<&[u8]>, out: &mut [u8]) {
    let (iw, ih) = icon_size(w, h, l.scale);
    let (tw, th) = size(w, h, l);
    let left = icon_left(w, h, l);
    let alpha = (l.opacity.clamp(0.05, 1.0) * 255.0) as u32;
    out.fill(0);

    let pic = resize(src, w, h, iw, ih);
    let keep = 256 - (l.dim.clamp(0.0, 1.0) * 256.0) as u32;
    let bar = (ih / 8).clamp(3, 12);
    for dy in 0..ih {
        for dx in 0..iw {
            let i = ((dy * iw + dx) * 4) as usize;
            let mut p = [pic[i] as u32, pic[i + 1] as u32, pic[i + 2] as u32];
            if l.grey {
                p = [(p[0] * 29 + p[1] * 150 + p[2] * 77) >> 8; 3];
            }
            p = p.map(|v| v * keep / 256);
            match (l.sweep, l.progress) {
                (Sweep::Radial, Some(t)) if in_wedge(dx, dy, iw, ih, t) => p = p.map(|v| v * 2 / 5),
                (Sweep::Bar, Some(t)) if dy >= ih - bar => {
                    p = if (dx as f32) < t * iw as f32 { [0x64, 0xAE, 0xD4] } else { [0x18, 0x18, 0x18] };
                }
                _ => {}
            }
            let f = l.flash as u32;
            p = p.map(|v| v + (255 - v) * f / 255);
            if let Some((c, a)) = l.tint {
                let (a, bgr) = (a as u32, [c & 255, c >> 8 & 255, c >> 16 & 255]);
                p = [0, 1, 2].map(|k| (p[k] * (255 - a) + bgr[k] * a) / 255);
            }
            if let Some(t) = text {
                p = blend_text(p, t, dx, dy, iw, ih, l.text_color);
            }
            put(out, tw, left + dx + PAD, dy + PAD, p, alpha);
        }
    }
    let (bw, bh) = (iw + PAD * 2, ih + PAD * 2);
    for y in 0..bh {
        for x in 0..bw {
            let d = x.min(y).min(bw - 1 - x).min(bh - 1 - y);
            match l.border {
                Some(c) if (1..PAD).contains(&d) => {
                    put(out, tw, left + x, y, [c & 255, c >> 8 & 255, c >> 16 & 255], alpha);
                }
                _ if l.edit && d == 0 => {
                    let light = (x + y) % 8 < 4;
                    put(out, tw, left + x, y, if light { [235; 3] } else { [20; 3] }, 255);
                }
                _ => {}
            }
        }
    }
    if let Some(n) = name {
        for y in 0..LABEL {
            for x in 0..tw {
                let (a, edge) = (cover(n, x, y, tw, LABEL), outline(n, x, y, tw, LABEL));
                if edge > 0 {
                    // Light text over its own dark outline, transparent elsewhere.
                    put(out, tw, x, th - LABEL + y, [a * 255 / edge; 3], edge * alpha / 255);
                }
            }
        }
    }
}

/// The part still to wait for: it shrinks clockwise, starting at 12 o'clock.
fn in_wedge(x: i32, y: i32, w: i32, h: i32, left: f32) -> bool {
    let (cx, cy) = (x as f32 + 0.5 - w as f32 / 2.0, y as f32 + 0.5 - h as f32 / 2.0);
    let turn = cx.atan2(-cy) / std::f32::consts::TAU; // 0 = up, clockwise, -0.5..0.5
    let turn = if turn < 0.0 { turn + 1.0 } else { turn };
    turn >= 1.0 - left
}

/// Text coverage at a point, 0-255.
fn cover(t: &[u8], x: i32, y: i32, w: i32, h: i32) -> u32 {
    if x < 0 || y < 0 || x >= w || y >= h {
        0
    } else {
        t[((y * w + x) * 4 + 1) as usize] as u32
    }
}

/// Coverage of the text made one pixel fatter.
fn outline(t: &[u8], x: i32, y: i32, w: i32, h: i32) -> u32 {
    (0..9).map(|i| cover(t, x + i % 3 - 1, y + i / 3 - 1, w, h)).max().unwrap_or(0)
}

/// Coloured text with a dark outline, so it is readable on any icon.
fn blend_text(p: [u32; 3], t: &[u8], x: i32, y: i32, w: i32, h: i32, color: u32) -> [u32; 3] {
    let edge = outline(t, x, y, w, h);
    if edge == 0 {
        return p;
    }
    let (a, bgr) = (cover(t, x, y, w, h), [color & 255, color >> 8 & 255, color >> 16 & 255]);
    let mut out = [0; 3];
    for c in 0..3 {
        let under = p[c] * (255 - edge) / 255;
        out[c] = (under * (255 - a) + bgr[c] * a) / 255;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const L: Look = Look {
        scale: 2.0,
        opacity: 1.0,
        grey: false,
        dim: 0.0,
        border: None,
        flash: 0,
        tint: None,
        name_w: 0,
        edit: false,
        sweep: Sweep::None,
        progress: None,
        text_color: 0xFFFFFF,
    };

    fn run(l: &Look, text: Option<&[u8]>) -> (Vec<u8>, i32) {
        let src = [10u8, 20, 30, 0].repeat(100);
        let (w, h) = size(10, 10, l);
        let mut out = vec![9; (w * h * 4) as usize];
        draw(&src, 10, 10, l, text, None, &mut out);
        (out, w)
    }
    fn px(o: &(Vec<u8>, i32), x: i32, y: i32) -> &[u8] {
        let i = ((y * o.1 + x) * 4) as usize;
        &o.0[i..i + 4]
    }

    #[test]
    fn scales_and_keeps_margin_transparent() {
        let o = run(&L, None);
        assert_eq!(o.1, 28);
        assert_eq!(px(&o, 4, 4), [10, 20, 30, 255]);
        assert_eq!(px(&o, 0, 0), [0; 4]);
    }

    #[test]
    fn opacity_is_premultiplied() {
        let o = run(&Look { opacity: 0.5, ..L }, None);
        assert_eq!(px(&o, 5, 5), [4, 9, 14, 127]);
    }

    #[test]
    fn border_outline_and_centred_icon() {
        let o = run(&Look { border: Some(0x112233), edit: true, name_w: 60, ..L }, None);
        assert_eq!(o.1, 60);
        assert_eq!(px(&o, 16, 0), [235, 235, 235, 255]); // dotted outline
        assert_eq!(px(&o, 17, 1), [0x33, 0x22, 0x11, 255]);
        assert_eq!(px(&o, 20, 4), [10, 20, 30, 255]);
        assert_eq!(px(&o, 5, 5), [0; 4]);
        assert_eq!(px(&o, 30, 28 + LABEL - 1), [0; 4]);
    }

    #[test]
    fn radial_sweep_clears_clockwise() {
        // a quarter done: only the top right quarter is clear
        let o = run(&Look { sweep: Sweep::Radial, progress: Some(0.75), ..L }, None);
        assert_eq!(px(&o, 22, 6), [10, 20, 30, 255]);
        assert_eq!(px(&o, 22, 22), [4, 8, 12, 255]);
        assert_eq!(px(&o, 6, 6), [4, 8, 12, 255]);
    }

    #[test]
    fn text_is_coloured_and_outlined() {
        let mut t = vec![0u8; 20 * 20 * 4];
        let i = (10 * 20 + 10) * 4;
        t[i..i + 4].fill(255);
        let o = run(&Look { text_color: 0xFF0000, ..L }, Some(&t));
        assert_eq!(px(&o, 14, 14), [0, 0, 255, 255]);
        assert_eq!(px(&o, 15, 14), [0, 0, 0, 255]);
        assert_eq!(px(&o, 17, 14), [10, 20, 30, 255]);
    }
}
