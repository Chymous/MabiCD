//! Finds the boss's health bar in a picture, and the debuff icons in the row above it.
//! The bar is opaque with a dark outline. Every icon has an opaque dark frame; their order
//! changes all the time, so an icon is searched for along the whole row.
use crate::{detect::pixel_changed, model::Rect, slots::Image};

/// Shortest bar, in pixels.
const MIN_BAR: i32 = 200;

fn light(img: &Image, x: i32, y: i32) -> i32 {
    let i = ((y * img.w + x) * 4) as usize;
    img.px[i].max(img.px[i + 1]).max(img.px[i + 2]) as i32
}

/// The longest unbroken dark line in a row: (start, length).
fn dark_run(img: &Image, y: i32) -> (i32, i32) {
    let (mut best, mut start) = ((0, 0), 0);
    for x in 0..=img.w {
        if x == img.w || light(img, x, y) > 62 {
            if x - start > best.1 {
                best = (start, x - start);
            }
            start = x + 1;
        }
    }
    best
}

/// The longest stretch of a row that is clearly darker than the row `inward` from it, which
/// lies in the bar's filling: (start, length). Small breaks don't matter. The step stays
/// visible in a scaled interface, where the thin outline itself is blurred.
fn edge_run(img: &Image, y: i32, inward: i32) -> (i32, i32) {
    let (mut best, mut start, mut last) = ((0, 0), None, 0);
    for x in 0..img.w {
        let here = light(img, x, y);
        if here < 115 && light(img, x, y + inward) > here + 18 {
            let from = *start.get_or_insert(x);
            last = x;
            if x - from + 1 > best.1 {
                best = (from, x - from + 1);
            }
        } else if x - last > 3 {
            start = None;
        }
    }
    best
}

/// A row of the bar's filling: one or two plain colours, brighter than its outline.
fn plain(img: &Image, x: i32, w: i32, y: i32, outline: i32) -> bool {
    let (mut jumps, mut sum) = (0, 0);
    for x in x + 4..x + w - 4 {
        jumps += ((light(img, x, y) - light(img, x - 1, y)).abs() > 8) as i32;
        sum += light(img, x, y);
    }
    jumps * 50 <= w && sum / (w - 8) > outline + 18
}

/// From the outline to where the filling is plain, above the text.
const IN: i32 = 5;

/// The boss's health bar, outline included. None = no boss on screen, or it is covered.
pub fn find_bar(img: &Image) -> Option<Rect> {
    // The outline is nearly black in the game's normal size. In a scaled interface it is
    // blurred, and only the step to the filling is left.
    bar_between(img, |y| dark_run(img, y), |y| dark_run(img, y)).or_else(|| bar_between(img, |y| edge_run(img, y, IN), |y| edge_run(img, y, -IN)))
}

/// A bar whose top and bottom line are found by the given functions: (start, length).
fn bar_between(img: &Image, top: impl Fn(i32) -> (i32, i32), bottom: impl Fn(i32) -> (i32, i32)) -> Option<Rect> {
    let bottoms: Vec<(i32, i32)> = (0..img.h).map(|y| if y >= 20 { bottom(y) } else { (0, 0) }).collect();
    for y in 0..img.h - 20 {
        let (x, w) = top(y);
        if w < MIN_BAR {
            continue;
        }
        for b in y + 20..img.h.min(y + 90) {
            // Dark scenery beside the bar can make either line look longer than it is.
            let (bx, bw) = bottoms[b as usize];
            let (x0, x1) = (x.max(bx), (x + w).min(bx + bw));
            let both = x1 - x0;
            // It is about 13 times as wide as high.
            let shape = (b - y + 1) * 1000 / both.max(1);
            if both < MIN_BAR || both * 100 < w.max(bw) * 88 || !(64..=92).contains(&shape) {
                continue;
            }
            let dark = |y: i32| (x0..x1).map(|x| light(img, x, y)).sum::<i32>() / both;
            // The filling has the same colours at the top and at the bottom.
            let changed = (x0 + 4..x1 - 4).filter(|&x| (light(img, x, y + IN + 1) - light(img, x, b - IN)).abs() > 40).count() as i32;
            if changed * 10 > both {
                continue;
            }
            if (IN..IN + 2).all(|d| plain(img, x0, both, y + d, dark(y))) && plain(img, x0, both, b - IN, dark(b)) {
                // Over a black background the outline seems to begin early: take its inner rows.
                let y = (y..y + IN).take_while(|&r| r == y || dark(r) < 45).last().unwrap_or(y);
                let b = (b - IN..=b).rev().take_while(|&r| r == b || dark(r) < 45).last().unwrap_or(b);
                return Some(Rect { x: x0, y, w: both, h: b - y + 1 });
            }
        }
    }
    None
}

/// Where the strip with the icons begins, above the bar. Measured from the bar's bottom,
/// which is found more exactly than its top: 77 pixels for a bar of 521 x 41.
pub fn strip_top(bar: Rect) -> i32 {
    let f = (bar.w as f32 / 521.0).max(bar.h as f32 / 47.0);
    bar.y + bar.h - (77.0 * f).round() as i32
}

/// The part of the picture the icons are in.
fn row_area(img: &Image, bar: Rect) -> Rect {
    let y = strip_top(bar).clamp(0, bar.y);
    Rect { x: bar.x, y, w: bar.w.min(img.w - bar.x), h: bar.y - y }
}

/// The longest line of framed pictures of one size in `a`.
fn rows_of_icons(img: &Image, a: Rect, black: i32, score: &impl Fn(i32, i32, i32, i32, i32) -> i32) -> Vec<Rect> {
    let mut best: Vec<Rect> = vec![];
    for s in 10..=30 {
        let mut hits: Vec<(i32, Rect)> = vec![];
        for y in a.y..=a.y + a.h - s {
            for x in a.x..=a.x + a.w - s {
                // Most places fail on the corners alone.
                if light(img, x, y) >= black && light(img, x + s - 1, y + s - 1) >= black {
                    continue;
                }
                let v = score(x, y, s, 88, black);
                if v > 0 {
                    hits.push((v, Rect { x, y, w: s, h: s }));
                }
            }
        }
        hits.sort_by_key(|h| -h.0);
        let mut kept: Vec<Rect> = vec![];
        for (_, r) in hits {
            if kept.iter().all(|k| (k.x - r.x).abs() >= s || (k.y - r.y).abs() >= s) {
                kept.push(r);
            }
        }
        // They sit on one line; anything else is a lookalike.
        let on_line = |y: i32| kept.iter().filter(|r| r.y == y).count();
        let Some(y) = kept.iter().map(|r| r.y).max_by_key(|y| on_line(*y)) else { continue };
        kept.retain(|r| r.y == y);
        if kept.len() > best.len() || (kept.len() == best.len() && !best.is_empty() && s > best[0].w) {
            best = kept;
        }
    }
    best
}

/// Every debuff icon above the bar, from left to right: the picture inside its light rim.
pub fn icons(img: &Image, bar: Rect) -> Vec<Rect> {
    let a = row_area(img, bar);
    // Share of a square's outline that is dark; 0 if below `least` or nothing is inside.
    let score = |x: i32, y: i32, s: i32, least: i32, black: i32| {
        let edge = (0..s).flat_map(|i| [(x + i, y), (x + i, y + s - 1), (x, y + i), (x + s - 1, y + i)]);
        let dark = edge.filter(|p| light(img, p.0, p.1) < black).count() as i32 * 100 / (4 * s);
        if dark < least {
            return 0;
        }
        let inside = (y + 1..y + s - 1).flat_map(|y| (x + 1..x + s - 1).map(move |x| (x, y)));
        let lit = inside.filter(|p| light(img, p.0, p.1) > 90).count() as i32;
        if lit * 4 >= (s - 2) * (s - 2) { dark } else { 0 }
    };
    let mut best: Vec<Rect> = vec![];
    // A scaled interface blurs the frames, so they are not as dark there.
    for black in [62, 95] {
        if best.is_empty() {
            best = rows_of_icons(img, a, black, &score);
        }
    }
    // Some pictures spill over their frame. The icons are evenly spaced, so it is known
    // where those must be.
    let Some(&first) = best.first() else { return best };
    let pitch = (first.w as f32 * 18.0 / 14.0).round() as i32;
    let start = a.x + (first.x - a.x) % pitch;
    for x in (start..=a.x + a.w - first.w).step_by(pitch as usize) {
        let free = best.iter().all(|r| (r.x - x).abs() >= first.w);
        if free && score(x, first.y, first.w, 60, 80) > 0 {
            best.push(Rect { x, ..first });
        }
    }
    best.sort_by_key(|r| r.x);
    best
}

/// Looks for an icon anywhere above the bar: (percent of its pixels that differ, x, y).
/// Places that differ by more than `limit` percent are not looked at closely.
pub fn find_icon(img: &Image, bar: Rect, icon: &Image, tol: u8, limit: f32) -> Option<(f32, i32, i32)> {
    let a = row_area(img, bar);
    let n = icon.w * icon.h;
    let mut best = ((n as f32 * limit / 100.0).ceil() as i32, None);
    // Rows from the middle outwards: the dark top and bottom rows tell the least.
    let mut rows: Vec<i32> = (0..icon.h).collect();
    rows.sort_by_key(|y| (y - icon.h / 2).abs());
    for y in a.y..=a.y + a.h - icon.h {
        'place: for x in a.x..=a.x + a.w - icon.w {
            let mut bad = 0;
            for &ty in &rows {
                let (p, q) = (((y + ty) * img.w + x) as usize * 4, (ty * icon.w) as usize * 4);
                for i in (0..icon.w as usize * 4).step_by(4) {
                    bad += pixel_changed(&img.px[p + i..], &icon.px[q + i..], tol) as i32;
                }
                if bad >= best.0 {
                    continue 'place;
                }
            }
            best = (bad, Some((x, y)));
        }
    }
    best.1.map(|(x, y)| (best.0 as f32 * 100.0 / n as f32, x, y))
}

/// Brightness of a pixel, as the eye sees it. Compressed pictures keep it, unlike colour.
fn luma(p: &[u8]) -> f32 {
    p[0] as f32 * 0.114 + p[1] as f32 * 0.587 + p[2] as f32 * 0.299
}

/// Looks for an icon by its brightness only, for a stored picture whose colours are off:
/// (likeness, contrast compared with the picture, x, y). Within `near` pixels of a place, or
/// anywhere above the bar. Different debuffs are at most 0.7 alike, the same one 0.99.
pub fn find_alike(img: &Image, bar: Rect, icon: &Image, near: Option<(i32, i32)>) -> Option<(f32, f32, i32, i32)> {
    let a = row_area(img, bar);
    let n = (icon.w * icon.h) as f32;
    let mut t: Vec<f32> = icon.px.chunks_exact(4).map(luma).collect();
    let mean = t.iter().sum::<f32>() / n;
    t.iter_mut().for_each(|v| *v -= mean);
    let tt = t.iter().map(|v| v * v).sum::<f32>();
    if tt < 1.0 || a.h < icon.h {
        return None;
    }
    let grey: Vec<f32> = (a.y..a.y + a.h).flat_map(|y| img.px[((y * img.w + a.x) * 4) as usize..][..(a.w * 4) as usize].chunks_exact(4).map(luma)).collect();
    let (xs, ys) = match near {
        Some((x, y)) => (x - 1..=x + 1, y - 1..=y + 1),
        None => (a.x..=a.x + a.w - icon.w, a.y..=a.y + a.h - icon.h),
    };
    let mut best: Option<(f32, f32, i32, i32)> = None;
    for y in ys.filter(|y| *y >= a.y && y + icon.h <= a.y + a.h) {
        for x in xs.clone().filter(|x| *x >= a.x && x + icon.w <= a.x + a.w) {
            let (mut s, mut ss, mut st) = (0.0, 0.0, 0.0);
            for ty in 0..icon.h {
                let row = &grey[((y - a.y + ty) * a.w + x - a.x) as usize..][..icon.w as usize];
                for (v, t) in row.iter().zip(&t[(ty * icon.w) as usize..]) {
                    (s, ss, st) = (s + v, ss + v * v, st + v * t);
                }
            }
            // Plain ground has next to no contrast, and rounding errors would look alike.
            let vv = ss - s * s / n;
            let like = if (0.36..2.25).contains(&(vv / tt)) { st / (vv * tt).sqrt() } else { 0.0 };
            if like >= ALIKE && best.is_none_or(|b| like > b.0) {
                best = Some((like, (vv / tt).sqrt(), x, y));
            }
        }
    }
    best
}

/// Likeness from which it is the same icon.
const ALIKE: f32 = 0.88;

/// In its last 10 seconds an icon fades out and in. Looks for a see-through one along row
/// `y`: (how solid it is, 0-1, and x). What is behind it is taken from just above it.
pub fn find_faded(img: &Image, bar: Rect, icon: &Image, y: i32) -> Option<(f32, i32)> {
    let at = |x: i32, y: i32, c: usize| img.px[((y * img.w + x) * 4) as usize + c] as f32;
    let mut best: Option<(f32, f32, i32)> = None;
    // The bar's outline may be found a row higher or lower, depending on what is behind it.
    let rows = (y - 1..=y + 1).filter(|y| *y >= 3 && y + icon.h <= img.h);
    for (y, x) in rows.flat_map(|y| (bar.x..=(bar.x + bar.w).min(img.w) - icon.w).map(move |x| (y, x))) {
        let (mut pt, mut tt, mut pp) = (0.0, 0.0, 0.0);
        for ty in 0..icon.h {
            for tx in 0..icon.w {
                for c in 0..3 {
                    let back = at(x + tx, y - 3, c);
                    let p = at(x + tx, y + ty, c) - back;
                    let t = icon.px[((ty * icon.w + tx) * 4) as usize + c] as f32 - back;
                    (pt, tt, pp) = (pt + p * t, tt + t * t, pp + p * p);
                }
            }
        }
        if tt < 1.0 || pp < 1.0 {
            continue;
        }
        let solid = pt / tt;
        // What is left unexplained, as a share of what is there.
        let rest = 1.0 - pt * pt / (tt * pp);
        if (0.1..=1.1).contains(&solid) && best.is_none_or(|b| rest < b.0) {
            best = Some((rest, solid, x));
        }
    }
    best.filter(|b| b.0 < FADED_REST).map(|b| (b.1, b.2))
}

/// Another icon leaves far more than this unexplained.
const FADED_REST: f32 = 0.15;

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const W: i32 = 570;
    pub const H: i32 = 150;

    /// Recorded in game: a boss at 10% with twelve debuffs, 570 x 150.
    pub fn boss() -> Vec<u8> {
        let rgb = include_bytes!("../tests/data/boss_bar.rgb");
        rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect()
    }
    pub fn img(px: &[u8]) -> Image<'_> {
        Image { px, w: W, h: H }
    }
    pub fn cut(px: &[u8], r: Rect) -> Vec<u8> {
        (r.y..r.y + r.h).flat_map(|y| px[((y * W + r.x) * 4) as usize..][..(r.w * 4) as usize].to_vec()).collect()
    }
    /// The row without any icons: its background drawn over them.
    pub fn wipe(px: &mut [u8], from: i32, to: i32) {
        for y in 48..82 {
            for x in from..to {
                let i = ((y * W + x) * 4) as usize;
                px[i..i + 3].copy_from_slice(&[140, 64, 20]);
            }
        }
    }

    #[test]
    fn finds_the_bar_and_all_icons() {
        let px = boss();
        let bar = find_bar(&img(&px)).expect("the bar");
        assert!((bar.x - 21).abs() <= 2 && (bar.y - 82).abs() <= 1 && (bar.w - 523).abs() <= 4 && (bar.h - 40).abs() <= 3, "{bar:?}");
        let at: Vec<_> = icons(&img(&px), bar).iter().map(|r| (r.x, r.y, r.w)).collect();
        assert_eq!(at, (0..12).map(|i| (30 + i * 18, 51, 14)).collect::<Vec<_>>());
    }

    #[test]
    fn finds_the_bar_whatever_is_behind_it_and_at_any_health() {
        let full = boss();
        let bar = find_bar(&img(&full)).unwrap();
        for fill in [0, 1, 260, 519] {
            for back in [0u8, 60, 128, 255] {
                let mut px = full.clone();
                for y in 0..H {
                    for x in 0..W {
                        let i = ((y * W + x) * 4) as usize;
                        let inside = (bar.x..bar.x + bar.w).contains(&x) && (bar.y..bar.y + bar.h).contains(&y);
                        if !inside {
                            px[i..i + 3].fill(back);
                        } else if (4..36).contains(&(y - bar.y)) && (2..bar.w - 2).contains(&(x - bar.x)) {
                            px[i..i + 3].copy_from_slice(if x - bar.x < fill { &[0, 0, 180] } else { &[70, 70, 70] });
                        }
                    }
                }
                let got = find_bar(&img(&px));
                assert!(got.is_some_and(|b| (b.y - bar.y).abs() <= 4), "fill {fill}, background {back}: {got:?}");
            }
        }
    }

    #[test]
    fn plain_ground_is_like_no_icon() {
        let px = boss();
        let bar = find_bar(&img(&px)).unwrap();
        let all = icons(&img(&px), bar);
        for light in [0u8, 90, 200, 247, 255] {
            // Nearly even, like snow: one step up or down here and there.
            let ground: Vec<u8> = (0..W * H).flat_map(|i| { let v = light.saturating_sub((i * 7 % 11 == 0) as u8); [v, v, v, 255] }).collect();
            for r in &all {
                let own = cut(&px, *r);
                assert_eq!(find_alike(&img(&ground), bar, &Image { px: &own, w: r.w, h: r.h }, None), None, "ground {light}");
            }
        }
    }

    #[test]
    fn no_bar_where_there_is_none() {
        for v in [0u8, 40, 128, 255] {
            assert_eq!(find_bar(&img(&vec![v; (W * H * 4) as usize])), None);
        }
        let mut px = boss();
        let row = (W * 4) as usize;
        px.drain(..row * 75); // only the bar's lower part and the game below
        px.extend(vec![90; row * 75]);
        let cut: Vec<u8> = px[row * 20..].iter().copied().chain(vec![90; row * 20]).collect();
        assert_eq!(find_bar(&img(&cut)), None);
        let bars = include_bytes!("../tests/data/skill_bars.rgb");
        let bars: Vec<u8> = bars.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        assert_eq!(find_bar(&Image { px: &bars, w: 1190, h: 112 }), None, "skill bars are not a boss");
    }

    #[test]
    fn every_icon_is_found_only_at_its_own_place() {
        let px = boss();
        let bar = find_bar(&img(&px)).unwrap();
        let all = icons(&img(&px), bar);
        for (k, r) in all.iter().enumerate() {
            let own = cut(&px, *r);
            let icon = Image { px: &own, w: r.w, h: r.h };
            let hit = find_icon(&img(&px), bar, &icon, 30, 12.0);
            assert_eq!(hit, Some((0.0, r.x, r.y)), "icon {k}");
            // With it gone, none of the others is taken for it.
            let mut less = px.clone();
            wipe(&mut less, r.x - 2, r.x + r.w + 2);
            assert_eq!(find_icon(&img(&less), bar, &icon, 30, 12.0), None, "icon {k}");
        }
    }

    /// cargo test --release scan_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn scan_cost() {
        let px = boss();
        let bar = find_bar(&img(&px)).unwrap();
        let own = cut(&px, icons(&img(&px), bar)[6]);
        let mut gone = px.clone();
        wipe(&mut gone, 136, 154);
        let icon = Image { px: &own, w: 14, h: 14 };
        for (name, px) in [("present", &px), ("missing", &gone)] {
            let t = std::time::Instant::now();
            for _ in 0..200 {
                let bar = find_bar(&img(px)).unwrap();
                std::hint::black_box(find_icon(&img(px), bar, &icon, 30, 12.0));
            }
            eprintln!("{name}: {:.3} ms per scan", t.elapsed().as_secs_f32() * 5.0);
        }
        let mut empty = px.clone();
        wipe(&mut empty, 22, 500);
        let t = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(find_alike(&img(&gone), bar, &icon, None));
        }
        eprintln!("by brightness: {:.3} ms per scan", t.elapsed().as_secs_f32() * 20.0);
        let t = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(icons(&img(&empty), bar));
        }
        eprintln!("looking for any icon: {:.3} ms per scan", t.elapsed().as_secs_f32() * 20.0);
    }
}
