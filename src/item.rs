//! One tracker at runtime: its capture buffer, detector, countdown and overlay window.
use crate::{
    boss,
    detect::{classify, diff_percent, Detector},
    digits::{Reader, MARGIN},
    engine::create_window,
    grabber::Grabber,
    model::{decode_bytes, decode_rgb, encode_rgb, Content, Display, Rect, Show, State, Tracker},
    render::{self, Look},
    slots::Image,
    surface::Surface,
    timer::{self, Countdown},
    win::{self, wide},
};
use std::{
    ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

/// Everything that affects the drawn image besides the source pixels.
#[derive(PartialEq)]
struct DrawKey {
    look: Look,
    label: String,
    text: String,
    text_size: f32,
    font: String,
    at: (i32, i32),
}

/// What to draw this frame.
pub struct View {
    pub look: Look,
    label: String,
    text: String,
    /// Temporary enlargement around the middle.
    zoom: f32,
}

/// Where a tracker is in its cycle, as far as its looks are concerned.
pub struct Phase {
    pub active: bool,
    pub known: bool,
    pub remaining: Option<f32>,
    pub progress: Option<f32>,
    /// 1 -> 0 while flashing.
    pub flash: f32,
    /// Seconds since it became ready, if that was seen.
    pub ended_for: Option<f32>,
    /// 0 -> 1 -> 0 while flashing for being missing.
    pub blink: f32,
    /// Missing, or about to run out: shown in the alarm colour.
    pub alarm: bool,
    /// Count like the numbers on the game's slots: they drop the fraction.
    pub like_game: bool,
}

/// Look, countdown text and zoom. Also used by the preview in the settings window.
pub fn style(d: &Display, p: &Phase) -> (Look, String, f32) {
    let fresh = d.border_s <= 0.0 || p.ended_for.is_some_and(|s| s < d.border_s);
    let ready = p.known && !p.active && fresh;
    let pulse = p.remaining.filter(|r| d.pulse_s > 0.0 && *r <= d.pulse_s);
    let beat = pulse.map_or(0.0, |r| (r * std::f32::consts::TAU).cos() * 0.5 + 0.5);
    let look = Look {
        scale: d.scale.clamp(0.25, 12.0),
        opacity: d.opacity,
        grey: d.grey && p.active,
        dim: if p.active { d.dim } else { 0.0 },
        border: if p.alarm {
            Some(render::parse_color(&d.missing_color, 0xE03030))
        } else {
            (p.flash > 0.0 || (d.border && ready)).then(|| render::parse_color(&d.border_color, 0x86C67C))
        },
        flash: (200.0 * p.flash) as u8,
        tint: (p.blink > 0.0).then(|| (render::parse_color(&d.missing_color, 0xE03030), (170.0 * p.blink) as u8)),
        name_w: 0,
        edit: false,
        sweep: d.sweep,
        // Steps of half a percent: finer ones can't be seen but would cost redraws.
        progress: p.progress.map(|p| (p * 200.0).round() / 200.0),
        text_color: render::parse_color(&d.text_color, 0xFFFFFF),
    };
    let text = p.remaining.filter(|_| d.text).map(|r| timer::format(r, d.tenths_below, p.like_game)).unwrap_or_default();
    (look, text, 1.0 + 0.14 * beat)
}

/// 0 -> 1 -> 0, about once a second, in steps so it only redraws when it shows.
pub fn blink(now: Instant) -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let t = now.saturating_duration_since(*START.get_or_init(Instant::now)).as_secs_f32();
    let v = 0.5 - 0.5 * (t * std::f32::consts::TAU / 0.9).cos();
    (v * 12.0).round() / 12.0
}

/// How long a buff must look gone before it counts, while its ended look isn't known.
const BUFF_GONE_MS: u64 = 3000;

/// The whole buff window: the line is searched for in its column, and the time read at
/// its right.
fn strip_area(r: Rect, s: Rect) -> Rect {
    Rect { x: s.x, y: s.y, w: s.w.max(r.x - s.x + r.w), h: s.h.max(r.h) }
}

fn strip_for(cfg: &Tracker) -> Surface {
    let a = cfg.search.map_or(Rect { x: 0, y: 0, w: 1, h: 1 }, |s| strip_area(cfg.region, s));
    Surface::new(a.w, a.h)
}

/// How long a debuff must be gone from the boss before it counts as missing.
const DEBUFF_GONE_MS: u64 = 600;
/// Solid and without a number of seconds for this long: it was renewed. Near its end an
/// icon fades in and out, once every 0.6 seconds.
const RENEWED_MS: u64 = 1500;
/// An icon that isn't found by its colours is looked for by brightness this often.
const ALIKE_MS: u64 = 1000;
/// It must look the same this much later to become the stored picture.
const LEARN_MS: u64 = 400;
/// From this many seconds on, icons fade.
const FADES_FROM: f32 = 9.0;
/// How solid an icon is at most while it fades.
const FADING: f32 = 0.75;
/// Without a health bar for this long, there is no boss and so nothing is missing.
const NO_BOSS_MS: u64 = 1000;
/// Debuffs are looked for this often; a search along the whole row costs about 1 ms.
const BOSS_SCAN_MS: u64 = 200;

thread_local!(static TIME: crate::buff_time::TimeReader = crate::buff_time::TimeReader::default());

/// A new look must stay this long to be learned.
const STEADY_MS: u64 = 3000;

/// A line of the buff window and a little.
const LINE: i32 = 30;
/// Letters of buff names are at least this bright; the window behind them is darker.
const INK: u8 = 110;

/// Rows `near` +- `reach` of `img` that a `w` x `h` picture can be at; nearest first.
fn rows_near(img_h: i32, h: i32, near: i32, reach: i32) -> Vec<i32> {
    let mut ys: Vec<i32> = ((near - reach).max(0)..=(near + reach).min(img_h - h)).collect();
    ys.sort_by_key(|y| (y - near).abs());
    ys
}

/// Where in `img` a `w` x `h` picture fits best, near row `near`: (percent of pixels
/// that differ, x, y). Of equal fits, the nearest wins.
pub fn find(img: &Surface, tpl: &[u8], w: i32, h: i32, tol: u8, xs: (i32, i32), near: i32, reach: i32) -> (f32, i32, i32) {
    let px = img.bytes();
    // Past the icon only the name's letters count: the game shows through the window.
    let used = |tx: usize, ty: i32| tx < h as usize || tpl[((ty * w) as usize + tx) * 4..][..3].iter().any(|v| *v >= INK);
    let n = (0..h).map(|ty| (0..w as usize).filter(|&tx| used(tx, ty)).count() as u32).sum::<u32>().max(1);
    let mut best = (u32::MAX, 0, 0);
    for y in rows_near(img.h, h, near, reach) {
        for x in xs.0.max(0)..=xs.1.min(img.w - w) {
            let mut bad = 0;
            'rows: for ty in 0..h {
                let row = (((y + ty) * img.w + x) * 4) as usize;
                for tx in 0..w as usize {
                    if !used(tx, ty) {
                        continue;
                    }
                    let (a, b) = (&px[row + tx * 4..row + tx * 4 + 4], &tpl[((ty * w) as usize + tx) * 4..][..4]);
                    bad += crate::detect::pixel_changed(a, b, tol) as u32;
                    if bad >= best.0 {
                        break 'rows;
                    }
                }
            }
            if bad < best.0 {
                best = (bad, x, y);
            }
        }
    }
    (if best.0 == u32::MAX { 100.0 } else { best.0 as f32 * 100.0 / n as f32 }, best.1, best.2)
}

/// Where in `img` the same icon is, also greyed out or brighter: (likeness, x, y).
fn most_alike(img: &Surface, tpl: &[u8], w: i32, h: i32, xs: (i32, i32), near: i32, reach: i32) -> (f32, i32, i32) {
    let mut cut = Surface::new(w, h);
    let mut best = (f32::MIN, 0, 0);
    for y in rows_near(img.h, h, near, reach) {
        for x in xs.0.max(0)..=xs.1.min(img.w - w) {
            cut.copy_from(img, x, y);
            let s = same_shape(cut.bytes(), tpl);
            if s > best.0 {
                best = (s, x, y);
            }
        }
    }
    best
}

/// Finds out whether the boss's bar shows debuffs at all, and tells the trackers. Until it
/// has, "everything is missing" would be wrong on bosses like Zebach.
#[derive(Default)]
pub struct BarShows {
    yes: bool,
    looked: Option<Instant>,
    /// Looks in a row with an icon, tracked or not.
    hits: u32,
}

impl BarShows {
    pub fn update(&mut self, items: &mut [Item], now: Instant) -> bool {
        let here = |i: &Item| i.cfg.boss && i.cfg.enabled && i.boss_here(now);
        if !items.iter().any(here) {
            *self = Self::default();
        } else if !self.yes {
            self.yes = items.iter().any(|i| here(i) && i.active());
            // One that isn't tracked counts too. Looking for any icon costs more, so not often.
            if !self.yes && self.looked.is_none_or(|t| now - t >= Duration::from_secs(1)) {
                self.looked = Some(now);
                let any = items.iter().find(|i| here(i)).is_some_and(|i| {
                    let img = Image { px: i.strip.bytes(), w: i.strip.w, h: i.strip.h };
                    boss::find_bar(&img).is_some_and(|b| !boss::icons(&img, b).is_empty())
                });
                self.hits = if any { self.hits + 1 } else { 0 };
                self.yes = self.hits >= 2;
            }
        }
        items.iter_mut().filter(|i| i.cfg.boss).for_each(|i| i.boss_shows = self.yes);
        self.yes
    }
}

/// The seconds written under an icon of the boss's row, whose picture is `s` wide.
fn seconds_below(img: &Image, x: i32, y: i32, s: i32) -> Option<f32> {
    use crate::buff_time::LINE_H;
    // In the game's normal size, the picture is 14 wide and the text's line 15 below its top.
    const SIZE: i32 = 14;
    let f = s as f32 / SIZE as f32;
    let px = |v: i32| (v as f32 * f).round() as i32;
    let (x0, y0, w, h) = (x - px(2), y + px(15), px(SIZE + 4), px(LINE_H));
    if x0 < 0 || x0 + w > img.w || y0 + h > img.h {
        return None;
    }
    let cut: Vec<u8> = (y0..y0 + h).flat_map(|y| img.px[((y * img.w + x0) * 4) as usize..][..(w * 4) as usize].iter().copied()).collect();
    let cut = if s == SIZE { cut } else { render::resize(&cut, w, h, SIZE + 4, LINE_H) };
    TIME.with(|t| t.read_plain(&cut, SIZE + 4, 0, 0, SIZE + 4))
}

fn chosen_picture(cfg: &Tracker) -> Option<Vec<u8>> {
    (!cfg.display.picture.is_empty()).then(|| cfg.shown_picture()).flatten()
}

/// How much two pictures share their shape, whatever their brightness: 1 = the same
/// icon (also greyed out), about 0 = something else. BGRA.
fn same_shape(a: &[u8], b: &[u8]) -> f32 {
    let grey = |p: &[u8]| p.chunks_exact(4).map(|c| (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0).collect::<Vec<_>>();
    let (a, b) = (grey(a), grey(b));
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (ma, mb) = (mean(&a), mean(&b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(&b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma) * (x - ma);
        bb += (y - mb) * (y - mb);
    }
    if aa < 1.0 || bb < 1.0 { 0.0 } else { ab / (aa * bb).sqrt() }
}

/// What two pictures say. `off` = difference from the ended look, if there is one.
fn picture_state(on: f32, off: Option<f32>, d: &crate::model::Detect) -> Option<State> {
    match off {
        _ if on < d.min_percent => Some(State::Match),
        Some(off) if off < d.min_percent => Some(State::Differ),
        // Looks like neither: something lies over it, or it blinks.
        Some(_) => None,
        None => classify(on, d),
    }
}

/// What a slot's number says about a cooldown. None = keep the current state.
fn number_state(number: Option<f32>, looks_ready: bool, active: bool, remaining: Option<f32>) -> Option<State> {
    match number {
        Some(_) => Some(State::Differ),
        // The number vanished but the skill isn't back either: a game window covers the
        // slot, or it is the last moment. The clock knows when it should be done.
        None if active && !looks_ready && remaining.is_some() => None,
        None => Some(State::Match),
    }
}

pub struct Item {
    pub cfg: Tracker,
    pub hwnd: HWND,
    pub det: Detector,
    pub diff: f32,
    pub flash: Option<Instant>,
    pub timer: Countdown,
    /// This active phase looks like a screen change, not a real cooldown.
    pub suspect: bool,
    /// When the slot was last hidden from view; what happened then is unknown.
    pub unseen: Option<Instant>,
    /// This active phase began or passed partly out of view, so its length is unknown.
    pub partial: bool,
    /// Countdown number seen in the last scan.
    pub number: Option<f32>,
    /// A picture was taken by itself and should be saved.
    pub new_baseline: bool,
    /// Scans in a row without a number.
    clear_scans: u32,
    /// When the active phase last ended.
    ended: Option<Instant>,
    base: Option<Vec<u8>>,
    /// Buffs: the look once it ran out.
    ended_look: Option<Vec<u8>>,
    /// Last picture and how many scans in a row it stayed the same, to learn `ended`.
    previous: Vec<u8>,
    steady: u32,
    /// A buff first looked gone at this moment.
    gone_since: Option<Instant>,
    /// The boss's health bar was last seen at this moment.
    boss_seen: Option<Instant>,
    boss_scanned: Option<Instant>,
    /// This boss's bar has shown debuffs. Some bosses' bars never do.
    pub boss_shows: bool,
    /// Where the boss's bar is, in profile coordinates.
    pub boss_bar: Rect,
    /// The row of the icons, from the top of the bar, and when this debuff was last in it.
    boss_row: Option<(i32, Instant)>,
    /// Last search by brightness, and where that found it.
    alike_at: Option<Instant>,
    alike: Option<(i32, i32, Instant)>,
    /// When it last showed seconds or faded.
    ending: Option<Instant>,
    /// Buffs searched for in the buff window: that window's column around the icon.
    strip: Surface,
    /// The last time read, as logged.
    pub logged_number: Option<f32>,
    /// Where the time text ends on its line, once found.
    time_right: Option<i32>,
    /// Why the last buff-window scan decided what it did, for the log.
    pub why: &'static str,
    /// A look not known yet, and since when it has stayed the same.
    candidate: Option<(Vec<u8>, Instant)>,
    /// Picture shown instead of the slot's own.
    shown: Option<Vec<u8>>,
    /// Last spoken reminder.
    pub last_nag: Option<Instant>,
    mask: Option<Vec<u8>>,
    grab: Surface,
    /// The slot with its margin, only filled when numbers are read.
    wide: Surface,
    out: Surface,
    last_px: Vec<u8>,
    last_key: Option<DrawKey>,
    visible: bool,
}

impl Item {
    pub fn new(cfg: Tracker, hide_from_capture: bool) -> Self {
        let r = cfg.region;
        let hwnd = unsafe {
            create_window(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                "MabiCD overlay",
            )
        };
        win::set_hidden_from_capture(hwnd, hide_from_capture);
        Self {
            base: decode_rgb(&cfg.baseline, r),
            ended_look: decode_rgb(&cfg.ended_picture, r),
            previous: vec![],
            steady: 0,
            gone_since: None,
            boss_seen: None,
            boss_scanned: None,
            boss_shows: false,
            boss_bar: Rect::default(),
            boss_row: None,
            alike_at: None,
            alike: None,
            ending: None,
            shown: chosen_picture(&cfg),
            strip: strip_for(&cfg),
            candidate: None,
            why: "",
            logged_number: None,
            time_right: None,
            last_nag: None,
            mask: decode_bytes(&cfg.mask, (r.w * r.h) as usize),
            cfg,
            grab: Surface::new(r.w, r.h),
            wide: Surface::new(r.w + MARGIN * 2, r.h + MARGIN * 2),
            hwnd,
            out: Surface::new(1, 1),
            det: Detector::default(),
            diff: 0.0,
            flash: None,
            timer: Countdown::default(),
            suspect: false,
            unseen: None,
            partial: false,
            number: None,
            new_baseline: false,
            clear_scans: 0,
            ended: None,
            last_px: vec![],
            last_key: None,
            visible: false,
        }
    }

    /// Takes over new settings. What was detected so far is kept unless it no longer applies.
    pub fn update(&mut self, cfg: Tracker) {
        let r = cfg.region;
        let (size, old) = ((r.w, r.h), self.cfg.region);
        if size != (old.w, old.h) {
            self.grab = Surface::new(r.w, r.h);
            self.wide = Surface::new(r.w + MARGIN * 2, r.h + MARGIN * 2);
        }
        if cfg.search != self.cfg.search || size != (old.w, old.h) {
            self.strip = strip_for(&cfg);
        }
        if r != old || cfg.search != self.cfg.search || cfg.boss != self.cfg.boss || cfg.baseline != self.cfg.baseline || cfg.mask != self.cfg.mask || cfg.ended_picture != self.cfg.ended_picture || cfg.by_number() != self.cfg.by_number() || cfg.kind != self.cfg.kind {
            self.base = decode_rgb(&cfg.baseline, r);
            self.ended_look = decode_rgb(&cfg.ended_picture, r);
            self.mask = decode_bytes(&cfg.mask, (r.w * r.h) as usize);
            self.reset();
        }
        if cfg.display.picture != self.cfg.display.picture || (cfg.display.picture_w, cfg.display.picture_h) != (self.cfg.display.picture_w, self.cfg.display.picture_h) {
            self.shown = chosen_picture(&cfg);
            self.last_key = None;
        }
        self.cfg = cfg;
    }

    /// Forgets the detected state, so whatever comes next fires no alert.
    pub fn reset(&mut self) {
        self.det = Detector::default();
        self.timer = Countdown::default();
        self.flash = None;
        self.suspect = false;
        self.partial = false;
        self.number = None;
        self.ended = None;
        self.gone_since = None;
        (self.boss_row, self.ending, self.alike) = (None, None, None);
    }

    /// The active phase ended and is worth pointing out.
    pub fn finished(&mut self, now: Instant) {
        self.flash = Some(now);
        self.ended = Some(now);
    }

    /// The ready picture, BGRA.
    pub fn picture(&self) -> Option<&[u8]> {
        self.base.as_deref()
    }

    pub fn has_baseline(&self) -> bool {
        self.base.is_some()
    }

    pub fn set_baseline(&mut self, px: &[u8]) {
        self.cfg.baseline = encode_rgb(px);
        self.base = decode_rgb(&self.cfg.baseline, self.cfg.region);
        self.reset();
    }

    /// A buff without a known ended look must look gone for a while first: icons blink
    /// before they run out.
    fn wait_for_buff_end(&mut self, seen: Option<State>, now: Instant) -> Option<State> {
        if self.cfg.kind != crate::model::Kind::Buff || self.ended_look.is_some() || seen != Some(State::Differ) {
            self.gone_since = None;
            return seen;
        }
        let since = *self.gone_since.get_or_insert(now);
        (now - since >= Duration::from_millis(BUFF_GONE_MS) || !self.active()).then_some(State::Differ)
    }

    /// Once a buff has been gone and its slot has stayed the same for a moment, that look
    /// is remembered as the ended one.
    fn learn_ended_look(&mut self) {
        let px = self.grab.bytes();
        let same = self.previous.len() == px.len() && crate::detect::diff_percent(px, &self.previous, None, 20) < 2.0;
        self.steady = if same { self.steady + 1 } else { 0 };
        self.previous.clear();
        self.previous.extend_from_slice(px);
        let gone = self.cfg.kind == crate::model::Kind::Buff && self.det.state == Some(State::Differ);
        let same_icon = self.base.as_ref().is_some_and(|b| same_shape(px, b) >= 0.9);
        if gone && self.ended_look.is_none() && self.steady >= 20 && same_icon && self.diff >= self.cfg.detect.min_percent {
            self.set_ended_look(px.to_vec());
        }
    }

    pub fn set_ended_look(&mut self, px: Vec<u8>) {
        self.cfg.ended_picture = encode_rgb(&px);
        self.ended_look = Some(px);
        self.new_baseline = true;
    }

    /// Uses what the slot looks like right now as the picture. False if it shows a
    /// countdown: then the picture is taken later, when the number is gone.
    pub fn recapture(&mut self, offset: (i32, i32), reader: &Reader) -> bool {
        let r = self.cfg.region;
        if !self.wide.grab(r.x + offset.0 - MARGIN, r.y + offset.1 - MARGIN) {
            return false;
        }
        self.grab.copy_from(&self.wide, MARGIN, MARGIN);
        if self.cfg.by_number() && reader.read_once(self.wide.bytes(), self.wide.w, self.wide.h).is_some() {
            self.cfg.baseline.clear();
            self.base = None;
            self.reset();
            return false;
        }
        let px = self.grab.bytes().to_vec();
        self.set_baseline(&px);
        true
    }

    /// Locked overlays let every click through to the game.
    pub fn set_locked(&self, locked: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let t = WS_EX_TRANSPARENT as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if locked { ex | t } else { ex & !t });
        }
    }

    /// Windows sometimes puts a full-screen game in front of topmost windows.
    /// Brings the overlay back if that happened; true if it did.
    pub fn keep_above(&self, game: HWND) -> bool {
        let lost = self.visible && win::in_front(game, self.hwnd);
        if lost {
            win::raise(self.hwnd);
        }
        lost
    }

    pub fn show(&mut self, on: bool) {
        if on != self.visible {
            self.visible = on;
            unsafe { ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
    }

    pub fn active(&self) -> bool {
        self.det.state == Some(self.cfg.kind.active())
    }

    /// Known to be missing (buff) / ready (cooldown).
    pub fn missing(&self) -> bool {
        self.cfg.enabled && self.det.state.is_some() && !self.active()
    }

    fn blinking(&self) -> bool {
        self.cfg.display.missing_flash && self.missing()
    }

    /// The boss's health bar is on screen. A scan may miss it once.
    pub fn boss_here(&self, now: Instant) -> bool {
        self.boss_seen.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(BOSS_SCAN_MS * 2 + 100))
    }

    #[cfg(test)]
    pub fn feed_boss(&mut self, px: &[u8], now: Instant) {
        self.strip.bytes_mut().copy_from_slice(px);
        if self.scan_boss(now).is_some() && !self.active() {
            self.timer.end(now);
        }
        if self.active() && !self.timer.running() {
            self.timer.begin(now, None);
        }
        if let Some(v) = self.number.filter(|_| self.active()) {
            self.timer.reading(now, v + 1.0, false);
        }
    }

    /// For the panel above the boss's bar: missing or about to run out.
    pub fn boss_entry(&self, now: Instant) -> Option<crate::panel::Entry> {
        if !self.cfg.enabled || !self.boss_shows || !self.boss_here(now) {
            return None;
        }
        let ending = self.active() && self.timer.due(now, self.cfg.alert.before_s);
        if !self.missing() && !ending {
            return None;
        }
        let icon = self.shown.clone().or_else(|| self.base.clone())?;
        let left = ending.then(|| self.timer.remaining(now).unwrap_or(0.0) as u32);
        Some(crate::panel::Entry { name: self.cfg.name.clone(), icon, size: self.cfg.shown_size(), left })
    }

    /// Its overlay changes by itself, so it must be redrawn often.
    pub fn animating(&self) -> bool {
        (self.active() && self.timer.running()) || self.blinking()
    }

    /// The area `scan` needs, in profile coordinates.
    pub fn area(&self) -> Rect {
        let r = self.cfg.region;
        if let Some(s) = self.cfg.search {
            return strip_area(r, s);
        }
        let m = if self.cfg.by_number() { MARGIN } else { 0 };
        Rect { x: r.x - m, y: r.y - m, w: r.w + m * 2, h: r.h + m * 2 }
    }

    /// A buff on the Buffs page: finds its line in the buff window's column.
    fn scan_window(&mut self, shots: &Grabber, index: usize, now: Instant) -> Option<State> {
        if self.cfg.boss {
            if self.boss_scanned.is_some_and(|t| now - t < Duration::from_millis(BOSS_SCAN_MS)) {
                return None;
            }
            self.boss_scanned = Some(now);
        }
        if !shots.read(index, &mut self.strip) {
            return None;
        }
        if self.cfg.boss { self.scan_boss(now) } else { self.scan_strip(now) }
    }

    /// A debuff on the boss. The picture of the area the boss's bar shows up in is in `strip`.
    fn scan_boss(&mut self, now: Instant) -> Option<State> {
        let (w, h) = (self.cfg.region.w, self.cfg.region.h);
        let img = Image { px: self.strip.bytes(), w: self.strip.w, h: self.strip.h };
        let icon = self.base.as_ref()?;
        let Some(bar) = boss::find_bar(&img) else {
            // No boss, or something covers its bar for a moment.
            self.why = "no boss";
            if self.boss_seen.is_none_or(|t| now - t >= Duration::from_millis(NO_BOSS_MS)) && self.det.state.is_some() {
                self.reset();
            }
            return None;
        };
        self.boss_seen = Some(now);
        let area = self.cfg.search.unwrap_or_default();
        self.boss_bar = Rect { x: area.x + bar.x, y: area.y + bar.y, ..bar };
        let d = &self.cfg.detect;
        let confirm = d.confirm_scans;
        let icon = Image { px: icon, w, h };
        let solid = boss::find_icon(&img, bar, &icon, d.pixel_tolerance, d.min_percent);
        self.diff = solid.map_or(100.0, |m| m.0);
        let hit = solid.map(|m| (1.0, m.1, m.2)).or_else(|| {
            let (row, at) = self.boss_row?;
            let recent = now - at < Duration::from_millis(RENEWED_MS);
            let y = bar.y + row;
            boss::find_faded(&img, bar, &icon, y).filter(|_| recent).map(|f| (f.0, f.1, y))
        });
        // The stored picture can be off, e.g. taken from a compressed screenshot.
        let hit = hit.or_else(|| {
            let near = self.alike.filter(|a| now - a.2 < Duration::from_millis(ALIKE_MS));
            if near.is_none() && self.alike_at.is_some_and(|t| now - t < Duration::from_millis(ALIKE_MS)) {
                return None;
            }
            if near.is_none() {
                self.alike_at = Some(now);
            }
            let found = boss::find_alike(&img, bar, &icon, near.map(|a| (a.0, a.1)));
            self.alike = found.map(|f| (f.2, f.3, now));
            found.map(|f| (1.0, f.2, f.3))
        });
        // Found, but not exactly: what is on the screen becomes the stored picture.
        let mut learned = None;
        if let Some((_, x, y)) = hit.filter(|h| h.0 >= 0.9 && self.diff > 2.0) {
            let like = boss::find_alike(&img, bar, &icon, Some((x, y))).filter(|f| (f.2, f.3) == (x, y) && (0.85..1.2).contains(&f.1));
            if like.is_some() {
                self.grab.copy_from(&self.strip, x, y);
                let px = self.grab.bytes();
                match &self.candidate {
                    Some((c, since)) if diff_percent(px, c, None, 8) < 1.0 => {
                        if now - *since >= Duration::from_millis(LEARN_MS) {
                            learned = Some(px.to_vec());
                        }
                    }
                    _ => self.candidate = Some((px.to_vec(), now)),
                }
            }
        }
        let seen = match hit {
            Some((strength, x, y)) => {
                // An effect over a solid icon also spoils the exact match; that is no fading.
                let fading = strength < FADING;
                self.why = if fading { "fading" } else { "on the boss" };
                self.gone_since = None;
                self.boss_row = Some((y - bar.y, now));
                let number = seconds_below(&img, x, y, w);
                if number.is_some() || fading {
                    self.ending = Some(now);
                    // Fading without a readable number: the last 10 seconds have begun.
                    self.number = number.or(self.number).or(Some(FADES_FROM));
                } else if self.ending.is_none_or(|t| now - t >= Duration::from_millis(RENEWED_MS)) {
                    self.number = None;
                    self.timer.forget();
                }
                if !fading {
                    self.grab.copy_from(&self.strip, x, y);
                }
                State::Match
            }
            None => {
                self.why = "not on the boss";
                let since = *self.gone_since.get_or_insert(now);
                if now - since < Duration::from_millis(DEBUFF_GONE_MS) {
                    return None;
                }
                State::Differ
            }
        };
        if let Some(px) = learned {
            self.cfg.baseline = encode_rgb(&px);
            self.base = Some(px);
            self.candidate = None;
            self.new_baseline = true;
        }
        self.det.update(Some(seen), confirm)
    }

    /// The buff window picture is in `strip`.
    fn scan_strip(&mut self, now: Instant) -> Option<State> {
        let (d, (w, h)) = (self.cfg.detect.clone(), (self.cfg.region.w, self.cfg.region.h));
        let strip = &self.strip;
        // Where its line was last: lines only move when buffs above them come and go.
        let s = self.cfg.search.unwrap_or_default();
        let last = (self.cfg.region.x - s.x, self.cfg.region.y - s.y);
        let xs = (last.0 - 2, last.0 + 2);
        let on = self.base.as_ref().map(|b| find(strip, b, w, h, d.pixel_tolerance, xs, last.1, strip.h));
        // Greyed icons look much alike, so the ended look is only searched for near its line.
        let off = self.ended_look.as_ref().map(|o| find(strip, o, w, h, d.pixel_tolerance, xs, last.1, 3));
        self.number = None;
        let hit = |m: Option<(f32, i32, i32)>| m.filter(|m| m.0 < d.min_percent);
        let mut seen = match (hit(on), hit(off)) {
            (Some((_, x, y)), _) => {
                self.why = "running look";
                self.grab.copy_from(strip, x, y);
                // The time the game shows, right of the name.
                self.number = TIME.with(|t| t.read_line(strip.bytes(), strip.w, y, x + w, strip.w, &mut self.time_right));
                self.new_baseline |= self.cfg.region.y != s.y + y;
                self.cfg.region.y = s.y + y;
                Some(State::Match)
            }
            (None, Some((_, x, y))) => {
                self.why = "ended look";
                self.grab.copy_from(strip, x, y);
                self.new_baseline |= self.cfg.region.y != s.y + y;
                self.cfg.region.y = s.y + y;
                Some(State::Differ)
            }
            _ => None,
        };
        self.diff = on.map_or(100.0, |m| m.0);
        if seen.is_none() {
            // Neither look: maybe the one not seen yet, the icon blinking, or it is gone.
            let known = self.base.as_ref().or(self.ended_look.as_ref())?;
            let (shape, x, y) = most_alike(strip, known, w, h, xs, last.1, 2);
            if shape >= 0.9 {
                self.grab.copy_from(strip, x, y);
                let px = self.grab.bytes().to_vec();
                // Icons blink before they run out: only a look that stays is learned.
                let steady = match &self.candidate {
                    Some((c, since)) if diff_percent(&px, c, None, d.pixel_tolerance) < 3.0 => now - *since >= Duration::from_millis(STEADY_MS),
                    _ => {
                        self.candidate = Some((px.clone(), now));
                        false
                    }
                };
                self.why = "alike";
                if self.base.is_none() {
                    seen = Some(State::Match);
                    if steady {
                        self.cfg.baseline = encode_rgb(&px);
                        self.base = Some(px);
                        self.new_baseline = true;
                    }
                } else if self.ended_look.is_none() && steady {
                    self.set_ended_look(px);
                    seen = Some(State::Differ);
                }
            } else if most_alike(strip, known, w, h, xs, last.1, LINE).0 < 0.7 && self.window_open(strip) {
                // Not in the window at all, while the window is: running out removed its line.
                self.why = "line gone";
                seen = Some(State::Differ);
            }
        }
        let seen = self.wait_for_buff_end(seen, now);
        self.det.update(seen, d.confirm_scans)
    }

    fn window_open(&self, strip: &Surface) -> bool {
        let (w, h) = (self.cfg.region.w, self.cfg.region.h);
        let cx = self.cfg.region.x - self.cfg.search.unwrap_or_default().x;
        decode_rgb(&self.cfg.anchor, self.cfg.region).is_some_and(|a| most_alike(strip, &a, w, h, (cx - 2, cx + 2), self.cfg.anchor_y, 3).0 >= 0.9)
    }

    /// Moves to the buff window's new place, by finding its line in a new picture of it.
    pub fn move_to_window(&mut self, shot: &Surface, window: Rect) -> bool {
        let (w, h) = (self.cfg.region.w, self.cfg.region.h);
        let looks = [self.base.as_ref(), self.ended_look.as_ref()];
        let best = looks.into_iter().flatten().map(|l| most_alike(shot, l, w, h, (0, shot.w), 0, shot.h)).max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((shape, x, y)) = best.filter(|b| b.0 >= 0.9) else { return false };
        let _ = shape;
        let mut cfg = self.cfg.clone();
        cfg.region = Rect { x: window.x + x, y: window.y + y, w, h };
        cfg.search = Some(window);
        let rows = crate::slots::buff_rows(&crate::slots::Image { px: shot.bytes(), w: shot.w, h: shot.h });
        if let Some(top) = rows.first().filter(|t| t.line.w == w) {
            let mut a = Surface::new(w, h);
            a.copy_from(shot, top.line.x, top.line.y);
            (cfg.anchor, cfg.anchor_y) = (encode_rgb(a.bytes()), top.line.y);
        }
        let (base, ended) = (cfg.baseline.clone(), cfg.ended_picture.clone());
        self.update(cfg);
        (self.cfg.baseline, self.cfg.ended_picture) = (base, ended);
        self.base = decode_rgb(&self.cfg.baseline, self.cfg.region);
        self.ended_look = decode_rgb(&self.cfg.ended_picture, self.cfg.region);
        true
    }

    /// Evaluates the slot from a screen grab; returns the new state if it just changed.
    pub fn scan(&mut self, shots: &Grabber, index: usize, reader: &Reader, now: Instant) -> Option<State> {
        if self.cfg.search.is_some() {
            return self.scan_window(shots, index, now);
        }
        let by_number = self.cfg.by_number();
        if by_number {
            if !shots.read(index, &mut self.wide) {
                return None;
            }
            self.grab.copy_from(&self.wide, MARGIN, MARGIN);
        } else if !shots.read(index, &mut self.grab) {
            return None;
        }
        let d = &self.cfg.detect;
        if let Some(base) = &self.base {
            self.diff = diff_percent(self.grab.bytes(), base, self.mask.as_deref(), d.pixel_tolerance);
        }
        if !by_number {
            self.base.as_ref()?;
            let off = self.ended_look.as_ref().map(|o| diff_percent(self.grab.bytes(), o, self.mask.as_deref(), d.pixel_tolerance));
            let seen = picture_state(self.diff, off, &self.cfg.detect.clone());
            let seen = self.wait_for_buff_end(seen, now);
            self.learn_ended_look();
            return self.det.update(seen, self.cfg.detect.confirm_scans);
        }
        self.number = reader.read(self.wide.bytes(), self.wide.w, self.wide.h);
        self.clear_scans = if self.number.is_some() { 0 } else { self.clear_scans + 1 };
        let looks_ready = self.base.is_none() || self.diff < d.min_percent;
        let seen = number_state(self.number, looks_ready, self.active(), self.timer.remaining(now));
        // Added while on cooldown: take the clean picture as soon as the number is gone.
        if self.base.is_none() && self.clear_scans >= 10 {
            let px = self.grab.bytes();
            self.cfg.baseline = encode_rgb(px);
            self.base = Some(px.to_vec());
            self.new_baseline = true;
        }
        // A number is never seen by mistake, so a cooldown starts at once; it only ends
        // when the number has really gone.
        let confirm = if seen == Some(State::Differ) { 1 } else { d.confirm_scans };
        self.det.update(seen, confirm)
    }

    /// Decides what the overlay looks like now; None = not shown.
    /// `ahead` makes up for the delay between the game and the screen picture.
    pub fn view(&mut self, edit: bool, now: Instant, ahead: Duration) -> Option<View> {
        // Without the boss's health bar there is nothing to say, whatever the settings are.
        if self.cfg.boss && !edit && !(self.boss_shows && self.boss_here(now)) {
            return None;
        }
        let d = &self.cfg.display;
        let active = self.active();
        let total = Duration::from_millis(d.flash_ms);
        let left = self.flash.map_or(Duration::ZERO, |t| total.saturating_sub(now.saturating_duration_since(t)));
        let flashing = !left.is_zero();
        if !flashing {
            self.flash = None;
        }
        let later = now + ahead;
        // From the early warning on it shows and flashes, so it is seen before it is gone.
        let warning = d.warn_flash && active && !self.suspect && self.timer.due(later, self.cfg.alert.before_s);
        let wanted = warning
            || match d.show {
                Show::Always => true,
                Show::Active => active,
                Show::Inactive => self.det.state.is_some() && !active,
            };
        if !(edit || flashing || wanted) {
            return None;
        }
        let alarm = (self.blinking() || warning) && !edit;
        let remaining = self.timer.remaining(later).filter(|_| active && !self.suspect);
        let phase = Phase {
            active,
            known: self.det.state.is_some(),
            remaining,
            progress: self.timer.progress(later).filter(|_| remaining.is_some()),
            flash: if flashing { left.as_secs_f32() / total.as_secs_f32() } else { 0.0 },
            ended_for: self.ended.map(|t| now.saturating_duration_since(t).as_secs_f32()),
            blink: if alarm { blink(now) } else { 0.0 },
            alarm,
            like_game: self.cfg.by_number() || self.cfg.boss,
        };
        let (mut look, text, mut zoom) = style(d, &phase);
        if edit {
            (look.edit, zoom) = (true, 1.0);
        }
        let label = match &self.base {
            None if !self.cfg.by_number() && self.ended_look.is_none() => "no picture".into(),
            _ if d.name => self.cfg.name.clone(),
            _ => String::new(),
        };
        if !label.is_empty() {
            look.name_w = name_width(&label);
        }
        Some(View { look, label, text, zoom })
    }

    /// Icon size without margins, for layout.
    pub fn icon_size(&self, v: &View) -> (i32, i32) {
        let (w, h) = self.cfg.shown_size();
        render::icon_size(w, h, v.look.scale)
    }

    /// Draws at a position (top left of the icon) if anything changed.
    pub fn present(&mut self, v: View, (x, y): (i32, i32)) {
        let (w0, h0) = self.icon_size(&v);
        let look = Look { scale: v.look.scale * v.zoom, ..v.look };
        let (sw, sh) = self.cfg.shown_size();
        let (w1, h1) = render::icon_size(sw, sh, look.scale);
        let key = DrawKey {
            look,
            label: v.label,
            text: v.text,
            text_size: self.cfg.display.text_size,
            font: self.cfg.display.font.clone(),
            at: (x - (w1 - w0) / 2, y - (h1 - h0) / 2),
        };
        if self.last_key.as_ref() != Some(&key) || self.last_px != self.source() {
            self.paint(&key);
            let px = self.source().to_vec();
            self.last_px = px;
            self.last_key = Some(key);
        }
        self.show(true);
    }

    fn source(&self) -> &[u8] {
        match (&self.shown, self.cfg.display.content, &self.base) {
            (Some(s), _, _) => s,
            (_, Content::Icon, Some(b)) => b,
            _ => self.grab.bytes(),
        }
    }

    fn paint(&mut self, key: &DrawKey) {
        let (rw, rh) = if self.shown.is_some() { self.cfg.shown_size() } else { (self.grab.w, self.grab.h) };
        let (w, h) = render::size(rw, rh, &key.look);
        if (self.out.w, self.out.h) != (w, h) {
            self.out = Surface::new(w, h);
        }
        let (iw, ih) = render::icon_size(rw, rh, key.look.scale);
        let text = (!key.text.is_empty()).then(|| text_image(&key.text, &key.font, key.text_size, iw, ih));
        let src = match (&self.shown, self.cfg.display.content, &self.base) {
            (Some(s), _, _) => s,
            (_, Content::Icon, Some(b)) => b,
            _ => self.grab.bytes(),
        };
        let name = (!key.label.is_empty()).then(|| text_image(&key.label, NAME_FONT, NAME_SIZE, w, render::LABEL));
        let (text, name) = (text.as_ref().map(|t| t.bytes()), name.as_ref().map(|t| t.bytes()));
        render::draw(src, rw, rh, &key.look, text, name, self.out.bytes_mut());
        unsafe {
            let left = render::icon_left(rw, rh, &key.look) + render::PAD;
            let dst = POINT { x: key.at.0 - left, y: key.at.1 - render::PAD };
            let (size, src) = (SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(self.hwnd, ptr::null_mut(), &dst, &size, self.out.dc, &src, 0, &blend, ULW_ALPHA);
        }
    }
}

const NAME_FONT: &str = "Segoe UI Semibold";
/// Relative to `render::LABEL`.
const NAME_SIZE: f32 = 0.72;

/// Width needed for a name, with room for its outline.
fn name_width(name: &str) -> i32 {
    const MAX: i32 = 400;
    let s = text_image(name, NAME_FONT, NAME_SIZE, MAX, render::LABEL);
    let used = |x: i32| (0..render::LABEL).any(|y| s.bytes()[((y * MAX + x) * 4) as usize] != 0);
    // The text is centred, so the first used column tells the width.
    (0..MAX / 2).find(|x| used(*x)).map_or(1, |x| MAX - 2 * x + 4)
}

/// White text centred on black, as a coverage image for `render::draw`.
pub fn text_image(text: &str, font: &str, size: f32, w: i32, h: i32) -> Surface {
    let mut s = Surface::new(w, h);
    s.bytes_mut().fill(0);
    unsafe {
        let px = ((h as f32 * size.clamp(0.1, 1.5)) as i32).max(8);
        let f = CreateFontW(
            -px,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            0,
            wide(font).as_ptr(),
        );
        let old = SelectObject(s.dc, f);
        SetBkMode(s.dc, TRANSPARENT as i32);
        SetTextColor(s.dc, 0x00FFFFFF);
        let t = wide(text);
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        DrawTextW(s.dc, t.as_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        GdiFlush();
        SelectObject(s.dc, old);
        DeleteObject(f);
    }
    s
}

impl Drop for Item {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_decides() {
        use State::*;
        assert_eq!(number_state(Some(8.0), true, false, None), Some(Differ), "however bright the icon still is");
        assert_eq!(number_state(None, true, true, Some(3.0)), Some(Match), "reset early");
        assert_eq!(number_state(None, false, true, Some(3.0)), None, "covered by a game window");
        assert_eq!(number_state(None, false, true, None), Some(Match), "covered, but time is up");
        assert_eq!(number_state(None, false, false, None), Some(Match), "only greyed out");
    }

    #[test]
    fn comes_back_in_front_of_the_game() {
        // Empty windows (0x0), so nothing shows up on the screen.
        let game = unsafe { create_window(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, "test game") };
        let mut it = Item::new(Tracker::default(), false);
        win::raise(game);
        assert!(win::in_front(game, it.hwnd));
        assert!(!it.keep_above(game), "a hidden overlay is left alone");
        it.show(true);
        win::raise(game);
        assert!(it.keep_above(game), "it was behind");
        assert!(win::in_front(it.hwnd, game));
        assert!(!it.keep_above(game), "nothing left to do");
        unsafe { DestroyWindow(game) };
    }

    #[test]
    fn ready_border_goes_away() {
        let d = Display::default();
        let border = |active, ended_for| {
            let p = Phase { active, known: true, remaining: None, progress: None, flash: 0.0, ended_for, blink: 0.0, alarm: false, like_game: false };
            style(&d, &p).0.border.is_some()
        };
        assert!(!border(true, None));
        assert!(border(false, Some(1.0)));
        assert!(!border(false, Some(5.1)));
        assert!(!border(false, None), "nothing was used yet");
    }

    /// Recorded in game: Berserker's Fury in the buff list. While active, with the
    /// inventory over it, blinking before it ends, and ended.
    #[test]
    fn buff_list_with_windows_over_it_and_blinking() {
        const DATA: &[u8] = include_bytes!("../tests/data/fury_buff.rgb");
        const LOOKS: [&str; 7] = ["active", "inventory", "inventory", "blink", "blink", "blink", "ended"];
        let frames: Vec<Vec<u8>> = DATA
            .chunks_exact(24 * 16 * 3)
            .map(|f| f.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect())
            .collect();
        let d = crate::model::Detect::default();
        let (on, off) = (&frames[0], &frames[6]);
        let state = |f: &[u8]| {
            let diff = |p: &[u8]| crate::detect::diff_percent(f, p, None, d.pixel_tolerance);
            picture_state(diff(on), Some(diff(off)), &d)
        };
        let got: Vec<_> = frames.iter().map(|f| state(f)).collect();
        use State::*;
        assert_eq!(got, [Some(Match), None, None, None, None, None, Some(Differ)], "{LOOKS:?}");
        // Without the ended look, only one thing can be told: something is different.
        let first_time: Vec<_> = frames.iter().map(|f| picture_state(crate::detect::diff_percent(f, on, None, 30), None, &d)).collect();
        assert_eq!(first_time[3], Some(Differ));
        // Only the greyed icon is taken as the ended look, not a window lying over it.
        assert!(same_shape(off, on) > 0.9);
        assert!(same_shape(&frames[1], on) < 0.5 && same_shape(&frames[2], on) < 0.5);
    }

    /// A buff shown only while missing also shows, flashing, from its early warning on.
    #[test]
    fn flashes_from_the_early_warning() {
        let mut t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, ..Tracker::default() };
        t.region = Rect { x: 0, y: 0, w: 4, h: 4 };
        t.baseline = encode_rgb(&[90u8; 64]);
        t.display.show = Show::Inactive;
        t.alert.before_s = 30.0;
        let mut it = Item::new(t, false);
        let now = Instant::now();
        it.det.update(Some(State::Match), 1);
        it.timer.begin(now, Some(60.0));
        let at = |it: &mut Item, s: u64| it.view(false, now + Duration::from_secs(s), Duration::ZERO).map(|v| v.look.border.is_some());
        assert_eq!(at(&mut it, 10), None, "50 s left: hidden");
        assert_eq!(at(&mut it, 31), Some(true), "29 s left: shown, in the alarm colour");
        it.cfg.display.warn_flash = false;
        assert_eq!(at(&mut it, 31), None, "turned off");
    }

    /// Recorded in game: a boss with twelve debuffs. The order of the icons doesn't matter,
    /// and without a boss nothing is missing.
    #[test]
    fn a_debuff_is_missing_only_while_there_is_a_boss() {
        use crate::boss::{self, tests as b};
        let full = b::boss();
        let bar = boss::find_bar(&b::img(&full)).unwrap();
        let icons = boss::icons(&b::img(&full), bar);
        let mine = icons[6];
        let mut t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, boss: true, ..Tracker::default() };
        (t.region, t.search) = (mine, Some(Rect { x: 0, y: 0, w: b::W, h: b::H }));
        t.baseline = encode_rgb(&b::cut(&full, mine));
        let mut it = Item::new(t, false);
        let mut gone = full.clone();
        b::wipe(&mut gone, mine.x - 2, mine.x + 16);
        // The first two fell off and the rest moved left.
        let mut moved = full.clone();
        for y in 48..82 {
            for x in 28..500 {
                let (to, from) = (((y * b::W + x) * 4) as usize, ((y * b::W + x + 36) * 4) as usize);
                moved.copy_within(from..from + 4, to);
            }
        }
        let none = vec![90u8; full.len()];
        let start = Instant::now();
        let mut run = |px: &[u8], from: u64, to: u64| {
            for ms in (from..to).step_by(100) {
                it.strip.bytes_mut().copy_from_slice(px);
                it.scan_boss(start + Duration::from_millis(ms));
            }
            (it.det.state, it.missing())
        };
        use State::*;
        assert_eq!(run(&none, 0, 2000), (None, false), "no boss yet");
        assert_eq!(run(&full, 2000, 3000), (Some(Match), false));
        assert_eq!(run(&moved, 3000, 5000), (Some(Match), false), "moved along the row");
        assert_eq!(run(&gone, 5000, 5500), (Some(Match), false), "a blink");
        assert_eq!(run(&gone, 5500, 7000), (Some(Differ), true), "gone");
        assert_eq!(run(&full, 7000, 7500), (Some(Match), false), "back");
        assert_eq!(run(&gone, 7500, 9500), (Some(Differ), true));
        assert_eq!(run(&none, 9500, 10000), (Some(Differ), true), "bar covered for a moment");
        assert_eq!(run(&none, 10000, 11500), (None, false), "boss dead");
        assert_eq!(run(&gone, 11500, 13500), (Some(Differ), true), "next boss, not on it yet");
    }

    /// Stored pictures with washed-out colours, as from a compressed screenshot.
    #[test]
    fn a_poor_picture_is_replaced_by_what_is_on_screen() {
        use crate::boss::{self, tests as b};
        let full = b::boss();
        let icons = boss::icons(&b::img(&full), boss::find_bar(&b::img(&full)).unwrap());
        let start = Instant::now();
        for (k, r) in icons.iter().enumerate() {
            let real = b::cut(&full, *r);
            let poor: Vec<u8> = real
                .chunks_exact(4)
                .flat_map(|p| {
                    let y = p[0] as f32 * 0.114 + p[1] as f32 * 0.587 + p[2] as f32 * 0.299;
                    let c = |v: u8| (y + (v as f32 - y) * 0.2) as u8;
                    [c(p[0]), c(p[1]), c(p[2]), 255]
                })
                .collect();
            let mut t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, boss: true, region: *r, ..Tracker::default() };
            (t.search, t.baseline) = (Some(Rect { x: 0, y: 0, w: b::W, h: b::H }), encode_rgb(&poor));
            let mut without = full.clone();
            b::wipe(&mut without, r.x - 2, r.x + 16);
            // Not on the boss: nothing else may be taken for it, or learned.
            let mut it = Item::new(t, false);
            for ms in (0..4000).step_by(200) {
                it.feed_boss(&without, start + Duration::from_millis(ms));
            }
            assert!(it.missing() && it.base.as_deref() == Some(&poor[..]), "icon {k} without it: {} {:?}", it.why, it.det.state);
            for ms in (4000..6400).step_by(200) {
                it.feed_boss(&full, start + Duration::from_millis(ms));
            }
            assert!(it.active() && it.new_baseline, "icon {k}: {} {:?}", it.why, it.det.state);
            assert_eq!(it.base.as_deref(), Some(&real[..]), "icon {k}");
            assert_eq!(it.diff, 0.0, "icon {k} is now found exactly");
        }
    }

    #[test]
    fn a_bar_without_debuffs_says_nothing() {
        use crate::boss::{self, tests as b};
        let full = b::boss();
        let icons = boss::icons(&b::img(&full), boss::find_bar(&b::img(&full)).unwrap());
        let mut empty = full.clone();
        b::wipe(&mut empty, 22, 500);
        let mut not_mine = full.clone();
        b::wipe(&mut not_mine, icons[6].x - 2, icons[6].x + 16);
        let item = || {
            let mut t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, boss: true, ..Tracker::default() };
            (t.region, t.search) = (icons[6], Some(Rect { x: 0, y: 0, w: b::W, h: b::H }));
            t.baseline = encode_rgb(&b::cut(&full, icons[6]));
            t.display.show = Show::Always;
            [Item::new(t, false)]
        };
        let start = Instant::now();
        let run = |items: &mut [Item], s: &mut BarShows, px: &[u8], from: u64, to: u64| {
            let mut now = start;
            for ms in (from..to).step_by(200) {
                now = start + Duration::from_millis(ms);
                items[0].feed_boss(px, now);
                s.update(items, now);
            }
            (items[0].boss_entry(now).is_some(), items[0].view(false, now, Duration::ZERO).is_some())
        };
        let (mut it, mut s) = (item(), BarShows::default());
        assert_eq!(run(&mut it, &mut s, &empty, 0, 20_000), (false, false), "like Zebach: never any debuff");
        assert_eq!(run(&mut it, &mut s, &not_mine, 20_000, 24_000), (true, true), "another debuff is on it, so this one is missing");
        assert_eq!(run(&mut it, &mut s, &empty, 24_000, 26_000), (true, true), "all ran out");
        let none = vec![90u8; full.len()];
        assert_eq!(run(&mut it, &mut s, &none, 26_000, 28_000), (false, false), "boss gone");
        assert_eq!(run(&mut it, &mut s, &empty, 28_000, 34_000), (false, false), "the next boss starts over");
    }

    /// Recorded in game, five frames a second: the last two seconds of a debuff that fades in
    /// and out, next to one without a time. The bar's right part is left out.
    #[test]
    fn a_debuff_fades_counts_down_and_is_gone() {
        const DATA: &[u8] = include_bytes!("../tests/data/boss_debuff_ends.rgb");
        let (part, w, h) = (260usize, 530, 80);
        let frames: Vec<Vec<u8>> = DATA
            .chunks_exact(part * h as usize * 3)
            .map(|f| f.chunks_exact(part * 3).flat_map(|row| (0..w).flat_map(|x| { let p = &row[x.min(part - 1) * 3..]; [p[2], p[1], p[0], 255] })).collect())
            .collect();
        let item = |slot: i32| {
            let r = Rect { x: 16 + 18 * slot, y: 5, w: 14, h: 14 };
            let px: Vec<u8> = (r.y..r.y + r.h).flat_map(|y| frames[0][((y * w as i32 + r.x) * 4) as usize..][..56].to_vec()).collect();
            let t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, boss: true, region: r, search: Some(Rect { x: 0, y: 0, w: w as i32, h }), baseline: encode_rgb(&px), ..Tracker::default() };
            Item::new(t, false)
        };
        let (mut dagger, mut flask) = (item(9), item(10));
        let start = Instant::now();
        let (mut read, mut faded) = (vec![], 0);
        for (i, f) in frames.iter().enumerate() {
            let now = start + Duration::from_millis(i as u64 * 200);
            for it in [&mut dagger, &mut flask] {
                it.strip.bytes_mut().copy_from_slice(f);
                it.scan_boss(now);
            }
            faded += (dagger.why == "fading") as i32;
            if let Some(v) = dagger.number.filter(|v| read.last() != Some(v)) {
                read.push(v);
            }
            let t = 41.6 + i as f32 * 0.2;
            if t < 44.3 && i > 0 {
                assert!(dagger.active(), "{t} s: still on the boss, {}", dagger.why);
            }
            assert!(!flask.missing() && flask.number.is_none(), "{t} s: the other one stays");
        }
        assert_eq!(read, [2.0, 1.0, 0.0]);
        assert!(faded >= 3, "seen fading {faded} times");
        assert!(dagger.missing(), "gone in the end");
        // Renewed before it ran out: it no longer counts down.
        let end = start + Duration::from_secs(10);
        flask.timer.begin(end, None);
        flask.timer.reading(end, 5.0, false);
        (flask.number, flask.ending) = (Some(4.0), Some(end));
        for (ms, left) in [(400, true), (1800, false)] {
            let now = end + Duration::from_millis(ms);
            flask.scan_boss(now);
            assert_eq!((flask.number.is_some(), flask.timer.remaining(now).is_some()), (left, left), "{ms} ms later");
        }
    }

    /// Recorded in game: the top of the buff window while Berserker's Fury runs. Its line
    /// is found, its time read, and the inventory lying over it changes nothing.
    #[test]
    fn finds_its_line_and_reads_the_time() {
        const DATA: &[u8] = include_bytes!("../tests/data/buff_window_frames.rgb");
        let (w, h) = (345, 130);
        let frames: Vec<Vec<u8>> = DATA.chunks_exact((w * h * 3) as usize).map(|f| f.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect()).collect();
        let cut = |f: &[u8], x: i32, y: i32, cw: i32| -> Vec<u8> {
            (y..y + 16).flat_map(|r| f[((r * w + x) * 4) as usize..][..(cw * 4) as usize].to_vec()).collect()
        };
        let mut t = Tracker { kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, ..Tracker::default() };
        t.region = Rect { x: 16, y: 66, w: 82, h: 16 };
        t.search = Some(Rect { x: 0, y: 0, w, h });
        t.baseline = encode_rgb(&cut(&frames[0], 16, 66, 82));
        (t.anchor, t.anchor_y) = (encode_rgb(&cut(&frames[0], 16, 14, 82)), 14);
        let mut it = Item::new(t, false);
        let now = Instant::now();
        let mut seen = |k: usize, s: u64| {
            it.strip.bytes_mut().copy_from_slice(&frames[k]);
            it.scan_strip(now + Duration::from_secs(s));
            (it.det.state, it.number)
        };
        use State::*;
        seen(0, 0);
        assert_eq!(seen(0, 1), (Some(Match), Some(220.0)), "3 min 40 sec");
        assert_eq!(seen(1, 2), (Some(Match), Some(61.0)), "1 min 1 sec");
        assert_eq!(seen(2, 3), (Some(Match), None), "inventory over it");
        assert_eq!(seen(2, 4), (Some(Match), None), "still");
        assert_eq!(seen(3, 5), (Some(Match), Some(60.0)), "1 min 0 sec");
    }
}

/// Development aid: MABI_FRAMES=<342x385 RGB frames> MABI_TRACKERS=<json> cargo test -- --ignored
#[cfg(test)]
#[test]
#[ignore]
fn replay_frames_from_files() {
    let (Some(f), Some(t)) = (std::env::var_os("MABI_FRAMES"), std::env::var_os("MABI_TRACKERS")) else { return };
    let data = std::fs::read(f).unwrap();
    let trackers: Vec<Tracker> = serde_json::from_str(&std::fs::read_to_string(t).unwrap()).unwrap();
    for t in trackers {
        let s = t.search.unwrap();
        let mut it = Item::new(t.clone(), false);
        let now = Instant::now();
        for (k, fr) in data.chunks_exact((s.w * s.h * 3) as usize).enumerate() {
            let px: Vec<u8> = fr.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            it.strip.bytes_mut()[..px.len()].copy_from_slice(&px);
            it.scan_strip(now + Duration::from_secs(k as u64));
            eprintln!("{} frame {k}: {:?} read {:?} line y {} ({})", t.name, it.det.state, it.number, it.cfg.region.y - s.y, it.why);
        }
    }
}

/// Development aid: MABI_BOSS=<600x160 RGB frames, ten a second> [MABI_SCALE=1.5]
/// cargo test --release replay_boss -- --ignored --nocapture
#[cfg(test)]
#[test]
#[ignore]
fn replay_boss_video() {
    let Some(f) = std::env::var_os("MABI_BOSS") else { return };
    let scale: f32 = std::env::var("MABI_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let (w0, h0) = (600, 160);
    let (w, h) = ((w0 as f32 * scale) as i32, (h0 as f32 * scale) as i32);
    let data = std::fs::read(f).unwrap();
    let frames: Vec<Vec<u8>> = data
        .chunks_exact((w0 * h0 * 3) as usize)
        .step_by(2)
        .map(|f| {
            let px: Vec<u8> = f.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            if scale == 1.0 { px } else { render::resize(&px, w0, h0, w, h) }
        })
        .collect();
    let icons_at = |s: f32| {
        let img = Image { px: &frames[(s * 5.0) as usize], w, h };
        boss::find_bar(&img).map(|b| boss::icons(&img, b)).unwrap_or_default()
    };
    let unseen = frames.iter().filter(|f| boss::find_bar(&Image { px: f, w, h }).is_none()).count();
    let names = ["Sword Down", "Wand Down", "Burning", "Frostfire", "Doll", "Hammer", "Sparkle", "Runner", "Crescent", "Dagger", "Flask", "Sword Plus", "Split Shield"];
    let (all, claw) = (icons_at(24.0), icons_at(47.0));
    eprintln!("scale {scale}: bar not seen in {unseen} of {} frames, {} and {} icons of {:?} px", frames.len(), all.len(), claw.len(), all.first().map(|r| r.w));
    let mut picks: Vec<(&str, f32, Rect)> = names.iter().zip(&all).map(|(n, r)| (*n, 24.0, *r)).collect();
    picks.extend(claw.last().map(|r| ("Claw", 47.0, *r)));
    let start = Instant::now();
    for (name, s, r) in picks {
        let from = &frames[(s * 5.0) as usize];
        let px: Vec<u8> = (r.y..r.y + r.h).flat_map(|y| from[((y * w + r.x) * 4) as usize..][..(r.w * 4) as usize].to_vec()).collect();
        let mut t = Tracker { name: name.into(), kind: crate::model::Kind::Buff, watch: crate::model::Watch::Picture, boss: true, region: r, search: Some(Rect { x: 0, y: 0, w, h }), baseline: encode_rgb(&px), ..Tracker::default() };
        t.alert.before_s = 10.0;
        let mut it = Item::new(t, false);
        let (mut line, mut last, mut read, mut warned) = (String::new(), None, vec![], false);
        for (i, f) in frames.iter().enumerate() {
            let (s, now) = (i as f32 / 5.0, start + Duration::from_millis(i as u64 * 200));
            it.strip.bytes_mut().copy_from_slice(f);
            if it.scan_boss(now).is_some() && !it.active() {
                it.timer.end(now);
            }
            if it.active() && !it.timer.running() {
                it.timer.begin(now, None);
            }
            if let Some(v) = it.number.filter(|_| it.active()) {
                it.timer.reading(now, v + 1.0, false);
                if read.last() != Some(&v) {
                    read.push(v);
                }
            }
            if it.det.state != last {
                last = it.det.state;
                line += &format!("  {s:.1}s {}", match last { None => "no boss", Some(State::Match) => "ON", _ => "MISSING" });
            }
            let due = it.active() && it.timer.due(now, 10.0);
            if due != warned {
                warned = due;
                line += &format!("  {s:.1}s {}", if due { "RUNNING OUT" } else { "(over)" });
            }
        }
        eprintln!("{:<13}{line}{}", it.cfg.name, if read.is_empty() { String::new() } else { format!("\n              read {read:?}") });
    }
}
