//! The always-running part: scans the watched areas, draws the overlays, plays alerts,
//! and owns the tray icon and hotkeys. The settings window is a separate process that
//! edits the same files and tells this one to reload.
use crate::{
    boss,
    detect::{classify, diff_percent, Detector},
    digits::Reader,
    grabber::Grabber,
    hotkey,
    item::{BarShows, Item, View},
    layout,
    model::{self, *},
    panel::{self, Panel},
    picker,
    slots::{self, Image},
    sound,
    surface::Surface,
    win::{self, wide},
};
use std::{cell::RefCell, fs::File, io::Write, mem, path::PathBuf, ptr, thread::sleep, time::Duration, time::Instant};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const WM_TRAY: u32 = WM_APP + 1;
const DRAW_TIMER: usize = 2;
/// Countdowns are redrawn this often while one is showing, so they change on time.
const DRAW_MS: u32 = 16;

/// Commands from hotkeys, menus and the settings window.
pub mod cmd {
    pub const ADD: usize = 1;
    pub const EDIT: usize = 2;
    pub const HIDE: usize = 3;
    pub const PAUSE: usize = 4;
    pub const PROFILE: usize = 5;
    pub const BASELINES: usize = 6;
    pub const SETTINGS: usize = 7;
    pub const QUIT: usize = 8;
    /// These take a tracker id.
    pub const REPICK: usize = 20;
    pub const BASELINE: usize = 21;
    pub const DELETE: usize = 22;
    /// Adds all slots between this one and one the user picks.
    pub const MAP_BAR: usize = 23;
    /// Searches the game for the slots' pictures, after a bar was moved.
    pub const FIND: usize = 24;
    /// Adapts layout and slots to the current window size.
    pub const FIT: usize = 25;
    /// Takes the picture of how a buff looks once it ran out.
    pub const ENDED_LOOK: usize = 26;
    /// Picks a slot whose picture the overlay shows instead of its own.
    pub const SHOW_PICTURE: usize = 27;
    /// Takes a picture of the whole buff window, for the Buffs page.
    pub const BUFF_WINDOW: usize = 28;
    /// Takes a picture of the boss's health bar, for the Boss page. 0 = the user drags a box,
    /// 1 = the same area again.
    pub const BOSS_BAR: usize = 29;
    pub const ADD_ZONE: usize = 30;
    /// Takes a zone id.
    pub const ZONE_BASELINE: usize = 31;
    /// While the settings window is waiting for a key press.
    pub const KEYS_OFF: usize = 40;
    pub const KEYS_ON: usize = 41;
}

fn action_command(key: &str) -> usize {
    match key {
        "add" => cmd::ADD,
        "edit" => cmd::EDIT,
        "hide" => cmd::HIDE,
        "pause" => cmd::PAUSE,
        "profile" => cmd::PROFILE,
        "baselines" => cmd::BASELINES,
        "settings" => cmd::SETTINGS,
        _ => cmd::QUIT,
    }
}

/// Window procedures only queue events; the main loop owns all state and handles
/// them afterwards, so re-entrant window messages can never alias it.
enum Event {
    Tick,
    /// Redraw only: countdowns move between scans.
    Draw,
    Reload,
    Command(usize, u64),
    /// A command from the settings window.
    Settings(usize, u64),
    Tray(bool),
    Down(HWND),
    Move,
    Up,
    Wheel(HWND, i32),
    Right(HWND),
}
thread_local!(static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) });

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ev = match msg {
        WM_TIMER if wp == DRAW_TIMER => {
            let queued = EVENTS.with_borrow(|q| q.iter().any(|e| matches!(e, Event::Draw)));
            if queued {
                return 0;
            }
            Event::Draw
        }
        WM_TIMER => {
            let queued = EVENTS.with_borrow(|q| q.iter().any(|e| matches!(e, Event::Tick)));
            if queued {
                return 0;
            }
            Event::Tick
        }
        win::WM_RELOAD => Event::Reload,
        win::WM_COMMAND_ID => Event::Settings(wp, lp as u64),
        WM_HOTKEY => Event::Command(wp, 0),
        WM_TRAY if lp as u32 == WM_RBUTTONUP => Event::Tray(true),
        WM_TRAY if lp as u32 == WM_LBUTTONUP => Event::Tray(false),
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            Event::Down(hwnd)
        }
        WM_MOUSEMOVE if GetCapture() == hwnd => Event::Move,
        WM_LBUTTONUP => {
            ReleaseCapture();
            Event::Up
        }
        WM_MOUSEWHEEL => Event::Wheel(hwnd, (wp >> 16) as i16 as i32),
        WM_RBUTTONUP => Event::Right(hwnd),
        WM_CLOSE => Event::Command(cmd::QUIT, 0),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    };
    EVENTS.with_borrow_mut(|q| q.push(ev));
    0
}

pub unsafe fn create_window(ex: u32, title: &str) -> HWND {
    let class = wide("MabiCD");
    let inst = GetModuleHandleW(ptr::null());
    let mut wc: WNDCLASSW = mem::zeroed();
    wc.lpfnWndProc = Some(wndproc);
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc); // fails harmlessly after the first time
    let n = ptr::null_mut();
    CreateWindowExW(ex, class.as_ptr(), wide(title).as_ptr(), WS_POPUP, 0, 0, 1, 1, n, n, inst, ptr::null())
}

struct ZoneItem {
    cfg: Zone,
    base: Option<Vec<u8>>,
    grab: Surface,
    det: Detector,
}

enum Target {
    Item(u64),
    Group(u64),
}

struct App {
    main: HWND,
    store: Store,
    log: Option<File>,
    logged: usize,
    started: Instant,
    cfg: AppCfg,
    origin: Option<Rect>,
    items: Vec<Item>,
    groups: Vec<Group>,
    zones: Vec<ZoneItem>,
    boss: BossCfg,
    panel: Panel,
    bar_shows: BarShows,
    /// When it last said that a debuff is missing.
    boss_said: Option<Instant>,
    learned: Learned,
    reader: Reader,
    grabber: Grabber,
    game: Option<HWND>,
    game_checked: Option<Instant>,
    edit: bool,
    hidden: bool,
    paused: bool,
    quit: bool,
    /// When the overlays were last checked to be in front of the game.
    raised: Option<Instant>,
    /// Overlays hidden by the last scan's rules.
    hide: bool,
    /// The fast redraw timer is running.
    drawing: bool,
    from_settings: bool,
    interval: u32,
    /// What is being dragged, and the cursor position minus its position.
    drag: Option<(Target, i32, i32)>,
}

fn cursor() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    p
}

impl App {
    fn log(&mut self, s: &str) {
        // Kept small: it is only there to find out what went wrong.
        if self.logged > 2_000_000 {
            return;
        }
        if let Some(f) = &mut self.log {
            let line = format!("{:9.2} {s}\n", self.started.elapsed().as_secs_f32());
            self.logged += line.len();
            let _ = f.write_all(line.as_bytes());
        }
    }

    fn tray(&self, action: u32, info: &str) {
        unsafe {
            let mut d: NOTIFYICONDATAW = mem::zeroed();
            d.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
            d.hWnd = self.main;
            d.uID = 1;
            d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            d.uCallbackMessage = WM_TRAY;
            d.hIcon = win::app_icon(false);
            let put = |dst: &mut [u16], s: &str| {
                let last = dst.len() - 1;
                dst[..last].iter_mut().zip(s.encode_utf16()).for_each(|(a, b)| *a = b);
            };
            put(&mut d.szTip, &format!("{} - {}", if cfg!(feature = "dev") { "MabiCD TEST" } else { "MabiCD" }, self.cfg.profile));
            if !info.is_empty() {
                d.uFlags |= NIF_INFO;
                d.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
                put(&mut d.szInfoTitle, "MabiCD");
                put(&mut d.szInfo, info);
            }
            Shell_NotifyIconW(action, &d);
            DestroyIcon(d.hIcon);
        }
    }

    fn notify(&mut self, s: &str) {
        self.log(&format!("notify: {s}"));
        self.tray(NIM_MODIFY, s);
    }

    // ---------- files ----------

    fn save(&mut self) {
        let p = Profile {
            origin: self.origin,
            trackers: self.items.iter().map(|i| i.cfg.clone()).collect(),
            groups: self.groups.clone(),
            zones: self.zones.iter().map(|z| z.cfg.clone()).collect(),
            boss: self.boss.clone(),
            ..Default::default()
        };
        if let Err(e) = model::write(&self.store.profile_path(&self.cfg.profile), &p) {
            self.notify(&format!("Could not save the profile: {e}"));
        }
    }

    /// Reads both files. Trackers that are still there keep their state.
    fn load(&mut self) -> Result<(), String> {
        let cfg = self.store.app()?;
        let p = self.store.profile(&cfg.profile)?;
        let keys_changed = cfg.hotkeys != self.cfg.hotkeys;
        self.cfg = cfg;
        self.game_checked = None;
        self.drag = None;
        let mut old = mem::take(&mut self.items);
        for t in p.trackers {
            let item = match old.iter().position(|i| i.cfg.id == t.id) {
                Some(i) => {
                    let mut it = old.swap_remove(i);
                    it.update(t);
                    win::set_hidden_from_capture(it.hwnd, self.cfg.hide_from_capture);
                    it
                }
                None => Item::new(t, self.cfg.hide_from_capture),
            };
            item.set_locked(!self.edit);
            self.items.push(item);
        }
        self.origin = p.origin;
        self.groups = p.groups;
        self.boss = p.boss;
        win::set_hidden_from_capture(self.panel.hwnd, self.cfg.hide_from_capture);
        // Placed freely they can lie over the bar, and would then be read as part of it.
        for i in self.items.iter().filter(|i| i.cfg.boss) {
            win::set_hidden_from_capture(i.hwnd, true);
        }
        self.zones = p
            .zones
            .into_iter()
            .map(|cfg| ZoneItem {
                base: decode_rgb(&cfg.baseline, cfg.region),
                grab: Surface::new(cfg.region.w, cfg.region.h),
                det: Detector::default(),
                cfg,
            })
            .collect();
        if keys_changed {
            self.set_hotkeys(true);
        }
        Ok(())
    }

    fn reload(&mut self) {
        match self.load() {
            Ok(()) => self.tray(NIM_MODIFY, ""),
            Err(e) => self.notify(&format!("Settings not loaded: {e}")),
        }
    }

    fn next_profile(&mut self) {
        let names = self.store.profile_names();
        if names.is_empty() {
            return;
        }
        let i = names.iter().position(|n| *n == self.cfg.profile).map_or(0, |i| (i + 1) % names.len());
        self.switch_profile(names[i].clone());
    }

    fn switch_profile(&mut self, name: String) {
        let old = mem::replace(&mut self.cfg.profile, name);
        if let Err(e) = model::write(&self.store.app_path(), &self.cfg) {
            self.cfg.profile = old;
            return self.notify(&format!("Could not switch profile: {e}"));
        }
        self.reload();
        self.notify(&format!("Profile: {}", self.cfg.profile));
    }

    // ---------- hotkeys ----------

    fn set_hotkeys(&mut self, on: bool) {
        let mut failed = vec![];
        for (key, _, _) in ACTIONS {
            let id = action_command(key);
            unsafe { UnregisterHotKey(self.main, id as i32) };
            let combo = self.cfg.hotkeys.get(key).map_or("", |s| s.as_str());
            if !on || combo.is_empty() {
                continue;
            }
            let ok = hotkey::parse(combo)
                .is_some_and(|(m, vk)| unsafe { RegisterHotKey(self.main, id as i32, m | MOD_NOREPEAT, vk) != 0 });
            if !ok {
                failed.push(combo.to_string());
            }
        }
        if !failed.is_empty() {
            self.notify(&format!("Shortcut already used by another program: {}", failed.join(", ")));
        }
    }

    // ---------- game window ----------

    /// The game window, looked up at most once a second.
    fn find_game(&mut self) -> Option<HWND> {
        if self.cfg.game_window.is_empty() {
            return None;
        }
        let now = Instant::now();
        let stale = self.game_checked.is_none_or(|t| now - t > Duration::from_secs(1));
        if stale {
            self.game = win::find_window(&self.cfg.game_window);
            self.game_checked = Some(now);
        }
        self.game
    }

    /// How far the game window moved since the areas were picked.
    fn offset(&mut self) -> (i32, i32) {
        let now = self.find_game().and_then(win::client_rect);
        match (self.origin, now) {
            (Some(o), Some(n)) => (n.x - o.x, n.y - o.y),
            _ => (0, 0),
        }
    }

    // ---------- scanning ----------

    fn tick(&mut self) {
        if self.paused {
            return;
        }
        let now = Instant::now();
        let game = self.find_game();
        let offset = self.offset();
        let on_screen = |r: Rect| Rect { x: r.x + offset.0, y: r.y + offset.1, ..r };
        let covered = |r: Rect| {
            game.is_some_and(|g| win::covers_game(g, r.x + r.w / 2, r.y + r.h / 2) || win::client_rect(g).is_none())
        };
        let items = self.items.iter().filter(|i| i.cfg.enabled).map(|i| i.area());
        let areas: Vec<Rect> = items.chain(self.zones.iter().map(|z| z.cfg.region)).map(on_screen).collect();
        self.grabber.grab(&areas);
        let first_zone = areas.len() - self.zones.len();

        // Is an inventory-like window open?
        for (i, z) in self.zones.iter_mut().enumerate() {
            let i = first_zone + i;
            if covered(areas[i]) || !self.grabber.read(i, &mut z.grab) {
                continue;
            }
            if let Some(b) = &z.base {
                let d = diff_percent(z.grab.bytes(), b, None, z.cfg.detect.pixel_tolerance);
                z.det.update(classify(d, &z.cfg.detect), z.cfg.detect.confirm_scans);
            }
        }
        let zone_open = self.zones.iter().any(|z| z.det.state == Some(State::Match));

        // Scan first, so changes that hit everything at once can be recognised.
        let mut changes = vec![];
        let mut scanned = vec![false; self.items.len()];
        for (area, (i, it)) in self.items.iter_mut().enumerate().filter(|(_, i)| i.cfg.enabled).enumerate() {
            // A covered slot says nothing about the skill, so it keeps its state.
            // The buff window is wide; what matters is whether this buff's line is covered.
            if zone_open || covered(on_screen(it.cfg.region)) {
                it.unseen = Some(now);
                it.partial |= it.active();
                continue;
            }
            scanned[i] = true;
            if let Some(s) = it.scan(&self.grabber, area, &self.reader, now) {
                changes.push((i, s));
            }
        }
        // Loading screens change every picture at once; numbers can't be fooled like that.
        // A boss can lose all its debuffs at once, and without its bar nothing changes.
        let guarded = |i: &Item| !i.cfg.by_number() && !i.cfg.boss;
        let by_picture = |i: usize| guarded(&self.items[i]);
        let to_differ = changes.iter().filter(|c| c.1 == State::Differ && by_picture(c.0)).count();
        let watched = self.items.iter().filter(|i| i.cfg.enabled && i.has_baseline() && guarded(i)).count();
        let guard = self.cfg.screen_guard && watched >= 3 && to_differ * 10 >= watched * 8;

        let mut notes = vec![];
        let mut dropped = false;
        for (i, s) in changes {
            let it = &mut self.items[i];
            let guard = guard && !it.cfg.by_number() && !it.cfg.boss;
            let a = it.cfg.alert.clone();
            notes.push((false, format!("{} -> {s:?} (diff {:.1}%){} {}", it.cfg.name, it.diff, if guard { " guarded" } else { "" }, it.why)));
            if s == it.cfg.kind.active() {
                it.suspect = guard;
                // Coming back into view already active: nobody knows since when.
                it.partial = it.unseen.is_some_and(|t| now - t < Duration::from_millis(700));
                let expect = match it.cfg.time {
                    _ if it.partial || it.cfg.by_number() => None,
                    TimeSource::Off => None,
                    TimeSource::Fixed => Some(it.cfg.fixed_s),
                    TimeSource::Learned => self.learned.get(&it.cfg.id).copied(),
                };
                it.timer.begin(now, expect);
                continue;
            }
            let lasted = it.timer.end(now);
            let partial = mem::take(&mut it.partial);
            let suspect = mem::take(&mut it.suspect) || (guard && s == State::Differ);
            if suspect {
                continue;
            }
            if let Some(t) = lasted.filter(|t| *t >= 0.5 && !partial) {
                self.learned.insert(it.cfg.id, t);
            }
            if lasted.unwrap_or(0.0) < a.min_active_s {
                continue;
            }
            it.finished(now);
            dropped |= it.cfg.boss;
            if a.end_sound && !sound::play(&a.sound, a.volume) {
                notes.push((true, format!("{}: could not play its sound", it.cfg.name)));
            }
            if a.end_speak {
                let end = if it.cfg.kind == Kind::Cooldown { "ready" } else { "gone" };
                sound::speak(&format!("{} {end}", it.cfg.reminder()), a.volume);
            }
        }

        let mut busy = self.edit;
        let mut save = false;
        let ahead = self.ahead();
        let quiet = self.paused || self.hide;
        for (i, it) in self.items.iter_mut().enumerate() {
            if it.active() && !it.timer.running() {
                // Already active when first seen; only the number on screen can tell the rest.
                it.timer.begin(now, None);
                it.partial = true;
            }
            if let Some(v) = it.number.filter(|_| scanned[i] && it.active() && it.cfg.search.is_some()) {
                if it.logged_number != Some(v) {
                    it.logged_number = Some(v);
                    notes.push((false, format!("{} shows {v}s, countdown at {:.1}s", it.cfg.name, it.timer.remaining(now).unwrap_or(0.0))));
                }
            }
            // The test build logs every number a slot shows, to compare with the game.
            if cfg!(feature = "dev") && scanned[i] && it.cfg.search.is_none() {
                let v = it.number.unwrap_or(-1.0);
                if it.logged_number != Some(v) {
                    it.logged_number = Some(v);
                    let left = it.timer.remaining(now + ahead).map_or("-".into(), |r| format!("{r:.2}"));
                    notes.push((false, format!("{} reads {}, ours {left}, diff {:.1}%, {:?}", it.cfg.name, if v < 0.0 { "nothing".into() } else { v.to_string() }, it.diff, it.det.state)));
                }
            }
            if let Some(v) = it.number.filter(|_| scanned[i] && it.active()) {
                // The number changed somewhere since the last scan: on average half a scan ago.
                let seen = now.checked_sub(Duration::from_millis(self.interval as u64 / 2)).unwrap_or(now);
                // Under a boss's icons "2" is on from 2.99 down to 2.00.
                let left = if it.cfg.boss { v + 1.0 } else { v };
                it.timer.reading(seen, left, it.cfg.by_number());
            }
            save |= mem::take(&mut it.new_baseline);
            let a = &it.cfg.alert;
            if it.cfg.enabled && !it.suspect && it.timer.warn(now + ahead, a.before_s) {
                notes.push((false, format!("{} in {:.1}s", it.cfg.name, it.timer.remaining(now).unwrap_or(0.0))));
                if a.before_sound {
                    sound::play(&a.sound, a.volume);
                }
                if a.before_speak {
                    sound::speak(&format!("{} in {}", it.cfg.reminder(), a.before_s.round()), a.volume);
                }
            }
            let every = Duration::from_secs_f32(it.cfg.alert.repeat_s.max(1.0));
            if it.cfg.alert.repeat_s > 0.0 && it.missing() && !quiet {
                if it.last_nag.map_or(true, |t| now - t >= every) {
                    sound::speak(&it.cfg.reminder(), it.cfg.alert.volume);
                    it.last_nag = Some(now);
                }
            } else if !it.missing() {
                it.last_nag = None;
            }
            busy |= it.flash.is_some() || it.active() || it.animating();
        }
        for (popup, m) in notes {
            if popup {
                self.notify(&m);
            } else {
                self.log(&m);
            }
        }

        if save {
            self.save();
        }

        let unfocused = self.cfg.hide_unfocused && !self.cfg.game_window.is_empty() && {
            let f = unsafe { GetForegroundWindow() };
            game != Some(f) && !win::is_ours(f)
        };
        self.hide = !self.edit && (self.hidden || zone_open || unfocused);
        let shows = self.bar_shows.update(&mut self.items, now);
        self.draw(now, self.hide);
        self.say_missing(now, shows && dropped);
        if let Some(g) = game.filter(|_| !self.hide && self.raised.is_none_or(|t| now - t > Duration::from_secs(1))) {
            self.raised = Some(now);
            let n = self.items.iter().filter(|i| i.keep_above(g)).count() + self.panel.keep_above(g) as usize;
            if n > 0 {
                self.log(&format!("{n} overlays were behind the game, raised"));
            }
        }
        let counting = !self.hide && self.items.iter().any(|i| i.animating());
        if counting != self.drawing {
            self.drawing = counting;
            unsafe {
                if counting {
                    SetTimer(self.main, DRAW_TIMER, DRAW_MS, None);
                } else {
                    KillTimer(self.main, DRAW_TIMER);
                }
            }
        }

        let ms = if busy { self.cfg.scan_ms_active } else { self.cfg.scan_ms_idle }.clamp(15, 2000);
        if ms != self.interval {
            self.interval = ms;
            unsafe { SetTimer(self.main, 1, ms, None) };
        }
    }

    /// Says once that a debuff dropped off the boss. Several within a few seconds are one.
    fn say_missing(&mut self, now: Instant, dropped: bool) {
        let just_said = self.boss_said.is_some_and(|t| now - t < Duration::from_secs(5));
        if !dropped || just_said || !self.boss.speak || self.hide || self.paused {
            return;
        }
        self.boss_said = Some(now);
        let text = self.boss.words.trim().to_string();
        self.log(&format!("says: {text}"));
        sound::speak(&text, self.boss.volume);
    }

    /// The panel above the boss's health bar.
    fn draw_panel(&mut self, now: Instant, hide: bool) {
        if hide || !self.boss.panel {
            return self.panel.hide();
        }
        let o = self.offset();
        let mut entries: Vec<_> = self.items.iter().filter(|i| i.cfg.boss).filter_map(|i| i.boss_entry(now)).collect();
        // Missing ones first, then the ones about to run out, soonest first.
        entries.sort_by_key(|e| e.left.map_or(0, |s| s + 1));
        let Some(bar) = self.items.iter().find(|i| i.cfg.boss && i.boss_here(now)).map(|i| i.boss_bar) else {
            return self.panel.hide();
        };
        let (x, y) = panel::anchor(bar, self.boss.up as i32);
        self.panel.show(entries, self.boss.size.clamp(0.5, 3.0), bar.w.max(300), (x + o.0, y + o.1));
    }

    fn ahead(&self) -> Duration {
        Duration::from_millis(self.cfg.delay_ms.max(0) as u64)
    }

    fn draw(&mut self, now: Instant, hide: bool) {
        let edit = self.edit;
        // Negative compensation shows the times later instead.
        let (now, ahead) = match self.cfg.delay_ms {
            d if d < 0 => (now.checked_sub(Duration::from_millis(-d as u64)).unwrap_or(now), Duration::ZERO),
            _ => (now, self.ahead()),
        };
        self.draw_panel(now, hide);
        let in_panel = self.boss.panel;
        let mut views: Vec<Option<View>> =
            self.items.iter_mut().map(|i| if hide || !i.cfg.enabled || (i.cfg.boss && in_panel) { None } else { i.view(edit, now, ahead) }).collect();
        let mut at: Vec<(i32, i32)> = self.items.iter().map(|i| (i.cfg.display.x, i.cfg.display.y)).collect();
        for g in &self.groups {
            let mut who: Vec<usize> =
                (0..self.items.len()).filter(|i| self.items[*i].cfg.display.group == g.id && views[*i].is_some()).collect();
            if !edit {
                if g.sort {
                    let left = |i: &usize| self.items[*i].timer.remaining(now).unwrap_or(f32::MAX);
                    who.sort_by(|a, b| left(a).total_cmp(&left(b)));
                }
                if g.limit > 0 {
                    who.drain((g.limit as usize).min(who.len())..).for_each(|i| views[i] = None);
                }
            }
            let sizes: Vec<_> = who.iter().map(|i| self.items[*i].icon_size(views[*i].as_ref().unwrap())).collect();
            for (i, p) in who.iter().zip(layout::place(g, &sizes)) {
                at[*i] = p;
            }
        }
        for ((it, v), p) in self.items.iter_mut().zip(views).zip(at) {
            match v {
                Some(v) => it.present(v, p),
                None => it.show(false),
            }
        }
    }

    // ---------- picking areas ----------

    /// Runs `f` with nothing of ours on the screen. When asked by the settings window,
    /// that is put away meanwhile and the game is brought up.
    fn with_clear_view<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.items.iter_mut().for_each(|i| i.show(false));
        self.panel.hide();
        let settings = win::find_window(win::SETTINGS_TITLE).filter(|h| self.from_settings && unsafe { IsIconic(*h) } == 0);
        if let Some(h) = settings {
            unsafe {
                ShowWindow(h, SW_MINIMIZE);
                if let Some(g) = self.find_game().filter(|g| IsIconic(*g) == 0) {
                    SetForegroundWindow(g);
                }
            }
            sleep(Duration::from_millis(350)); // minimise animation
        }
        let out = f(self);
        if let Some(h) = settings {
            unsafe {
                ShowWindow(h, SW_RESTORE);
                SetForegroundWindow(h);
            }
        }
        out
    }

    /// Lets the user pick an area; returned in profile coordinates.
    fn pick(&mut self) -> Option<Rect> {
        self.pick_on_shot().map(|p| p.0)
    }

    /// Also returns the screenshot and where it starts, in profile coordinates.
    fn pick_on_shot(&mut self) -> Option<(Rect, Surface, (i32, i32))> {
        let size = self.cfg.slot_box(self.items.iter().map(|i| &i.cfg));
        let p = self.with_clear_view(|_| picker::pick(size))?;
        let (mut r, px) = (p.rect, p.pixels());
        if px.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]) {
            self.notify("That area captured as pure black. Run the game in borderless or windowed mode.");
            return None;
        }
        if self.origin.is_none() {
            self.origin = self.find_game().and_then(win::client_rect);
        }
        let o = self.offset();
        (r.x, r.y) = (r.x - o.0, r.y - o.1);
        Some((r, p.shot, (p.at.0 - o.0, p.at.1 - o.1)))
    }

    /// Somewhere below the middle of the monitor the slot is on.
    fn default_position(&mut self, region: Rect) -> (i32, i32) {
        let n = self.items.len() as i32;
        let o = self.offset();
        unsafe {
            let mut mi: MONITORINFO = mem::zeroed();
            mi.cbSize = mem::size_of::<MONITORINFO>() as u32;
            let p = POINT { x: region.x + o.0, y: region.y + o.1 };
            GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut mi);
            let m = mi.rcMonitor;
            ((m.left + m.right) / 2 - 300 + n % 5 * 140, (m.top + m.bottom) / 2 + 80 + n / 5 % 3 * 120)
        }
    }

    fn push(&mut self, region: Rect, like: Option<&Tracker>) -> &mut Item {
        let (x, y) = self.default_position(region);
        let mut cfg = like.cloned().unwrap_or_default();
        cfg.id = new_id();
        cfg.name = format!("Skill {}", self.items.len() + 1);
        cfg.region = region;
        cfg.baseline.clear();
        (cfg.display.x, cfg.display.y) = (x, y);
        let it = Item::new(cfg, self.cfg.hide_from_capture);
        it.set_locked(!self.edit);
        self.items.push(it);
        self.items.last_mut().unwrap()
    }

    fn add(&mut self) {
        let Some(region) = self.pick() else { return };
        self.push(region, None);
        self.recapture(|i| !i.has_baseline());
        self.log(&format!("added {region:?}"));
        self.set_edit(true);
        (self.hidden, self.paused) = (false, false);
        self.save();
    }

    /// The user picks the last slot of a bar; the ones between are found by their frames.
    fn map_bar(&mut self, id: u64) {
        let Some(first) = self.items.iter().find(|i| i.cfg.id == id).map(|i| i.cfg.clone()) else { return };
        let Some((last, shot, at)) = self.pick_on_shot() else { return };
        let img = Image { px: shot.bytes(), w: shot.w, h: shot.h };
        let to_shot = |r: Rect| Rect { x: r.x - at.0, y: r.y - at.1, ..r };
        let mut added = 0;
        for r in slots::line(img, to_shot(first.region), to_shot(last)) {
            let r = Rect { x: r.x + at.0, y: r.y + at.1, ..r };
            let taken = self.items.iter().any(|i| {
                let o = i.cfg.region;
                (o.x - r.x).abs() < r.w / 2 && (o.y - r.y).abs() < r.h / 2
            });
            if !taken {
                self.push(r, Some(&first));
                added += 1;
            }
        }
        self.recapture(|i| !i.has_baseline());
        self.set_edit(true);
        self.save();
        self.notify(&format!("Added {added} skill(s)"));
    }

    /// Looks for every skill's picture in the game and corrects its place.
    fn find_slots(&mut self) -> String {
        let Some(area) = self.find_game().and_then(win::client_rect) else {
            return "The game window isn't open. Choose it under Auto-hide.".into();
        };
        let shot = self.with_clear_view(|_| {
            let mut s = Surface::new(area.w, area.h);
            s.grab(area.x, area.y).then_some(s)
        });
        let Some(shot) = shot else { return "Could not take a picture of the game.".into() };
        let img = Image { px: shot.bytes(), w: shot.w, h: shot.h };
        let old = self.origin.unwrap_or(area);
        // Where each picture is now; skills that can't be seen (on cooldown, covered) follow
        // the nearest one that was found, since a bar moves as a whole.
        let places: Vec<Option<Rect>> = self
            .items
            .iter()
            .map(|it| {
                let r = it.cfg.region;
                let px = it.picture().filter(|_| !it.cfg.boss)?;
                slots::locate(img, Image { px, w: r.w, h: r.h }, (r.x - old.x, r.y - old.y))
            })
            .collect();
        let found: Vec<(Rect, Rect)> =
            self.items.iter().zip(&places).filter_map(|(it, p)| Some((it.cfg.region, (*p)?))).collect();
        let mut missing = vec![];
        for (it, place) in self.items.iter_mut().zip(&places) {
            if it.cfg.boss {
                // Not a slot: only its area follows the window.
                let mut cfg = it.cfg.clone();
                let shift = |r: Rect| Rect { x: r.x - old.x + area.x, y: r.y - old.y + area.y, ..r };
                (cfg.region, cfg.search) = (shift(cfg.region), cfg.search.map(shift));
                it.update(cfg);
                continue;
            }
            let r = it.cfg.region;
            let mut cfg = it.cfg.clone();
            match place {
                Some(p) => {
                    cfg.region = Rect { x: p.x + area.x, y: p.y + area.y, ..*p };
                    if (p.w, p.h) != (r.w, r.h) {
                        let mut px = Surface::new(p.w, p.h);
                        px.copy_from(&shot, p.x, p.y);
                        cfg.baseline = encode_rgb(px.bytes());
                        cfg.mask.clear();
                        // Same size on screen as before.
                        cfg.display.scale *= r.h as f32 / p.h as f32;
                    }
                }
                None => {
                    missing.push(it.cfg.name.clone());
                    let near = found.iter().min_by_key(|(o, _)| (o.x - r.x).abs() + (o.y - r.y).abs());
                    cfg.region = match near {
                        Some((o, n)) => {
                            let f = n.w as f32 / o.w as f32;
                            let x = n.x + area.x + ((r.x - o.x) as f32 * f).round() as i32;
                            let y = n.y + area.y + ((r.y - o.y) as f32 * f).round() as i32;
                            let (w, h) = ((r.w as f32 * f).round() as i32, (r.h as f32 * f).round() as i32);
                            if (w, h) != (r.w, r.h) {
                                cfg.baseline.clear(); // taken again when it is ready
                                cfg.mask.clear();
                            }
                            Rect { x, y, w, h }
                        }
                        // Keep it at the same distance from the window's corner.
                        None => Rect { x: r.x - old.x + area.x, y: r.y - old.y + area.y, ..r },
                    };
                }
            }
            it.update(cfg);
        }
        self.origin = Some(area);
        self.save();
        match (found.len(), missing.len()) {
            (n, 0) => format!("Found all {n} skill(s)"),
            (0, _) => "No skill was found. Show the skill bars, with the skills ready, and try again.".into(),
            (n, _) => format!("Found {n}. Moved along with them: {}.", missing.join(", ")),
        }
    }

    /// Adapts everything to the size the game window has now.
    fn fit(&mut self) {
        let now = self.find_game().and_then(win::client_rect);
        let (Some(from), Some(to)) = (self.origin, now) else {
            return self.notify("Open the game first, and choose its window under Auto-hide.");
        };
        let mut p = Profile {
            trackers: self.items.iter().map(|i| i.cfg.clone()).collect(),
            groups: mem::take(&mut self.groups),
            ..Default::default()
        };
        p.fit(from, to);
        for (it, t) in self.items.iter_mut().zip(p.trackers) {
            it.update(t);
        }
        self.groups = p.groups;
        let text = self.find_slots();
        self.notify(&format!("Layout fitted to {}x{}. {text}", to.w, to.h));
    }

    fn recapture(&mut self, which: impl Fn(&Item) -> bool) -> usize {
        let o = self.offset();
        self.with_clear_view(|s| {
            s.items.iter_mut().filter(|i| which(i)).filter_map(|i| i.recapture(o, &s.reader).then_some(())).count()
        })
    }

    fn set_edit(&mut self, on: bool) {
        self.edit = on;
        // The settings window shows whether the layout is being edited.
        unsafe { SetPropW(self.main, wide(win::EDITING).as_ptr(), on as usize as _) };
        if on {
            self.notify("Edit layout: drag overlays, scroll to resize, right-click for options. Finish in the settings window or with the hotkey.");
        }
        self.drag = None;
        self.items.iter().for_each(|i| i.set_locked(!on));
    }

    /// Takes the picture the Boss page lists the debuffs from.
    fn boss_bar(&mut self, again: bool) {
        let known = self.items.iter().filter(|i| i.cfg.boss).find_map(|i| i.cfg.search).or_else(|| {
            let d = std::fs::read(self.store.boss_path()).ok()?;
            let v = |i: usize| Some(i32::from_le_bytes(d.get(i * 4..i * 4 + 4)?.try_into().ok()?));
            Some(Rect { x: v(0)?, y: v(1)?, w: v(2)?, h: v(3)? })
        });
        let (r, shot) = if let Some(r) = known.filter(|r| again && r.w > 0 && r.h > 0) {
            let o = self.offset();
            let shot = self.with_clear_view(|_| {
                let mut s = Surface::new(r.w, r.h);
                s.grab(r.x + o.0, r.y + o.1).then_some(s)
            });
            let Some(shot) = shot else { return self.notify("Could not take a picture of the game.") };
            (r, shot)
        } else {
            let Some((r, full, at)) = self.pick_on_shot() else { return };
            let mut shot = Surface::new(r.w, r.h);
            shot.copy_from(&full, r.x - at.0, r.y - at.1);
            (r, shot)
        };
        let img = Image { px: shot.bytes(), w: shot.w, h: shot.h };
        let Some(bar) = boss::find_bar(&img) else {
            return self.notify("No boss health bar found there. Drag a box around the whole bar, with the debuff icons above it.");
        };
        let n = boss::icons(&img, bar).len();
        let mut file: Vec<u8> = [r.x, r.y, r.w, r.h].iter().flat_map(|v| v.to_le_bytes()).collect();
        file.extend_from_slice(shot.bytes());
        if let Err(e) = std::fs::write(self.store.boss_path(), file) {
            return self.notify(&format!("Could not keep the picture: {e}"));
        }
        // Debuffs already chosen are looked for in the new area.
        for it in self.items.iter_mut().filter(|i| i.cfg.boss) {
            let mut cfg = it.cfg.clone();
            (cfg.search, cfg.region.x, cfg.region.y) = (Some(r), r.x + bar.x, r.y + bar.y);
            it.update(cfg);
        }
        self.save();
        self.notify(&format!("Boss bar found with {n} debuffs. Choose the ones to track in the settings window."));
    }

    // ---------- commands ----------

    fn command(&mut self, c: usize, id: u64) {
        self.run_command(c, id);
        // The settings window shows whether the overlays are hidden.
        unsafe { SetPropW(self.main, wide(win::HIDDEN).as_ptr(), self.hidden as usize as _) };
    }

    fn run_command(&mut self, c: usize, id: u64) {
        match c {
            cmd::ADD => self.add(),
            cmd::EDIT => {
                self.set_edit(!self.edit);
                self.hidden &= !self.edit;
                self.paused &= !self.edit;
            }
            cmd::HIDE => self.hidden = !self.hidden,
            cmd::PAUSE => {
                self.paused = !self.paused;
                for i in &mut self.items {
                    i.show(false);
                    i.reset(); // whatever happens while paused must not fire an alert on resume
                }
                self.panel.hide();
                self.notify(if self.paused { "Combat mode off" } else { "Combat mode on" });
            }
            cmd::PROFILE => self.next_profile(),
            cmd::BASELINES => {
                let n = self.recapture(|i| !i.cfg.boss);
                self.save();
                let later = self.items.iter().filter(|i| !i.cfg.boss).count() - n;
                self.notify(&match later {
                    0 => format!("New pictures of {n} skill(s)"),
                    _ => format!("New pictures of {n} skill(s). {later} on cooldown follow when they are ready."),
                });
            }
            cmd::SETTINGS => self.open_settings(id),
            cmd::QUIT => self.quit = true,
            cmd::REPICK => {
                let Some(region) = self.pick() else { return };
                if let Some(it) = self.items.iter_mut().find(|i| i.cfg.id == id) {
                    it.update(Tracker { region, mask: String::new(), ..it.cfg.clone() });
                    self.recapture(|i| i.cfg.id == id);
                    self.save();
                }
            }
            cmd::BASELINE => {
                self.recapture(|i| i.cfg.id == id);
                self.save();
            }
            cmd::DELETE => {
                self.items.retain(|i| i.cfg.id != id);
                self.save();
            }
            cmd::MAP_BAR => self.map_bar(id),
            cmd::FIND => {
                let text = self.find_slots();
                self.notify(&text);
            }
            cmd::FIT => self.fit(),
            cmd::BUFF_WINDOW => {
                let Some((r, shot, at)) = self.pick_on_shot() else { return };
                if r.w < 40 || r.h < 40 {
                    return self.notify("Drag a box over the whole buff window, from its top left to its bottom right corner.");
                }
                let mut win = Surface::new(r.w, r.h);
                win.copy_from(&shot, r.x - at.0, r.y - at.1);
                let rows = crate::slots::buff_rows(&crate::slots::Image { px: win.bytes(), w: win.w, h: win.h });
                let mut file = Vec::with_capacity(16 + win.bytes().len());
                for v in [r.x, r.y, r.w, r.h] {
                    file.extend_from_slice(&v.to_le_bytes());
                }
                file.extend_from_slice(win.bytes());
                if let Err(e) = std::fs::write(self.store.buff_window_path(), file) {
                    return self.notify(&format!("Could not keep the picture: {e}"));
                }
                // Buffs already chosen follow the window to its new place.
                let mut lost = 0;
                for it in self.items.iter_mut().filter(|i| i.cfg.source() == Source::BuffWindow) {
                    lost += !it.move_to_window(&win, r) as usize;
                }
                self.save();
                let extra = if lost > 0 { format!(" {lost} chosen buffs were not found in it.") } else { String::new() };
                self.notify(&format!("Buff window found: {} lines. Choose the buffs to track in the settings window.{extra}", rows.len()));
            }
            cmd::BOSS_BAR => self.boss_bar(id == 1),
            cmd::SHOW_PICTURE => {
                let Some((r, shot, at)) = self.pick_on_shot() else { return };
                let (x0, y0) = (r.x - at.0, r.y - at.1);
                let mut px = Vec::with_capacity((r.w * r.h * 4) as usize);
                for y in y0..y0 + r.h {
                    let i = ((y * shot.w + x0) * 4) as usize;
                    px.extend_from_slice(&shot.bytes()[i..i + (r.w * 4) as usize]);
                }
                if let Some(it) = self.items.iter_mut().find(|i| i.cfg.id == id) {
                    let mut cfg = it.cfg.clone();
                    (cfg.display.picture, cfg.display.picture_w, cfg.display.picture_h) = (encode_rgb(&px), r.w, r.h);
                    it.update(cfg);
                    self.save();
                }
            }
            cmd::ENDED_LOOK => {
                let o = self.offset();
                self.with_clear_view(|s| {
                    if let Some(it) = s.items.iter_mut().find(|i| i.cfg.id == id) {
                        let r = it.cfg.region;
                        let mut grab = Surface::new(r.w, r.h);
                        if grab.grab(r.x + o.0, r.y + o.1) {
                            it.set_ended_look(grab.bytes().to_vec());
                        }
                    }
                });
                self.save();
            }
            cmd::ADD_ZONE => {
                let Some((region, shot, at)) = self.pick_on_shot() else { return };
                let mut grab = Surface::new(region.w, region.h);
                grab.copy_from(&shot, region.x - at.0, region.y - at.1);
                let px = grab.bytes().to_vec();
                let cfg = Zone {
                    id: new_id(),
                    name: format!("Window {}", self.zones.len() + 1),
                    region,
                    baseline: encode_rgb(&px),
                    ..Default::default()
                };
                self.zones.push(ZoneItem { base: Some(px), grab, det: Detector::default(), cfg });
                self.save();
            }
            cmd::ZONE_BASELINE => {
                let o = self.offset();
                self.with_clear_view(|s| {
                    if let Some(z) = s.zones.iter_mut().find(|z| z.cfg.id == id) {
                        let r = z.cfg.region;
                        if z.grab.grab(r.x + o.0, r.y + o.1) {
                            z.cfg.baseline = encode_rgb(z.grab.bytes());
                            z.base = decode_rgb(&z.cfg.baseline, r);
                        }
                    }
                });
                self.save();
            }
            cmd::KEYS_OFF => self.set_hotkeys(false),
            cmd::KEYS_ON => self.set_hotkeys(true),
            _ => {}
        }
    }

    fn open_settings(&mut self, select: u64) {
        if let Some(h) = win::find_window(win::SETTINGS_TITLE) {
            unsafe {
                if IsIconic(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                }
                SetForegroundWindow(h);
            }
            return;
        }
        let run = || {
            std::process::Command::new(std::env::current_exe()?)
                .arg("--settings")
                .arg("--data")
                .arg(&self.store.dir)
                .args((select != 0).then(|| format!("--select={select}")))
                .spawn()
        };
        if let Err(e) = run() {
            self.notify(&format!("Could not open settings: {e}"));
        }
    }

    /// (command, text, ticked); command 0 is a separator. Returns 0 if dismissed.
    fn menu(&self, entries: &[(usize, String, bool)]) -> usize {
        unsafe {
            let m = CreatePopupMenu();
            for (id, text, on) in entries {
                let flags = if *id == 0 { MF_SEPARATOR } else { MF_STRING } | if *on { MF_CHECKED } else { 0 };
                AppendMenuW(m, flags, *id, wide(text).as_ptr());
            }
            let p = cursor();
            SetForegroundWindow(self.main); // otherwise an outside click won't close the menu
            let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, self.main, ptr::null());
            DestroyMenu(m);
            c as usize
        }
    }

    fn tray_menu(&mut self) {
        const FIRST_PROFILE: usize = 1000;
        let entry = |key: &str, text: &str, on: bool| {
            let combo = self.cfg.hotkeys.get(key).filter(|c| !c.is_empty());
            (action_command(key), format!("{text}{}", combo.map_or(String::new(), |c| format!("\t{c}"))), on)
        };
        let sep = || (0, String::new(), false);
        let mut e = vec![
            entry("settings", "Settings", false),
            entry("add", "Add a skill", false),
            entry("edit", "Edit layout", self.edit),
            sep(),
            entry("hide", "Hide overlays", self.hidden),
            entry("pause", "Combat mode", !self.paused),
            sep(),
        ];
        let names = self.store.profile_names();
        if names.len() > 1 {
            e.extend(names.iter().enumerate().map(|(i, n)| (FIRST_PROFILE + i, n.clone(), *n == self.cfg.profile)));
            e.push(sep());
        }
        e.push(entry("quit", "Quit", false));
        match self.menu(&e) {
            c if c >= FIRST_PROFILE => self.switch_profile(names[c - FIRST_PROFILE].clone()),
            c => self.command(c, 0),
        }
    }

    fn item_menu(&mut self, i: usize) {
        const SOUND: usize = 100;
        const NAME: usize = 99;
        const SHOW: usize = 101;
        let t = &self.items[i].cfg;
        let (id, d) = (t.id, &t.display);
        let word = if t.kind == Kind::Cooldown { ("ready", "on cooldown") } else { ("missing", "running") };
        let sep = || (0, String::new(), false);
        let e = [
            (cmd::SETTINGS, format!("Settings for {}...", t.name), false),
            sep(),
            (SHOW, "Always show".into(), d.show == Show::Always),
            (SHOW + 1, format!("Show only while {}", word.1), d.show == Show::Active),
            (SHOW + 2, format!("Show only while {}", word.0), d.show == Show::Inactive),
            (NAME, "Show the name".into(), d.name),
            (SOUND, format!("Sound when {}", word.0), t.alert.end_sound),
            sep(),
            (cmd::REPICK, "Pick the slot again".into(), false),
            (cmd::BASELINE, "Recapture baseline".into(), false),
            (cmd::DELETE, "Delete".into(), false),
        ];
        let choice = self.menu(&e);
        let t = &mut self.items[i].cfg;
        match choice {
            0 => return,
            NAME => t.display.name = !t.display.name,
            SOUND => {
                t.alert.end_sound = !t.alert.end_sound;
                if t.alert.end_sound {
                    sound::play(&t.alert.sound, t.alert.volume);
                }
            }
            c if c >= SHOW => t.display.show = [Show::Always, Show::Active, Show::Inactive][c - SHOW],
            c => return self.command(c, id),
        }
        self.save();
    }

    fn handle(&mut self, e: Event) {
        let find = |items: &[Item], h: HWND| items.iter().position(|i| i.hwnd == h);
        match e {
            Event::Tick => self.tick(),
            Event::Draw => self.draw(Instant::now(), self.hide),
            Event::Reload => self.reload(),
            Event::Command(c, id) => self.command(c, id),
            Event::Settings(c, id) => {
                self.from_settings = true;
                self.command(c, id);
                self.from_settings = false;
            }
            Event::Tray(true) => self.tray_menu(),
            Event::Tray(false) => self.open_settings(0),
            Event::Down(h) if self.edit => {
                let Some(i) = find(&self.items, h) else { return };
                let (c, t) = (cursor(), &self.items[i].cfg);
                self.drag = Some(match self.groups.iter().find(|g| g.id == t.display.group) {
                    Some(g) => (Target::Group(g.id), c.x - g.x, c.y - g.y),
                    None => (Target::Item(t.id), c.x - t.display.x, c.y - t.display.y),
                });
            }
            Event::Move => {
                let Some((target, ox, oy)) = &self.drag else { return };
                let (c, g) = (cursor(), self.cfg.grid);
                let to = (snap(c.x - ox, g), snap(c.y - oy, g));
                match target {
                    Target::Item(id) => {
                        if let Some(i) = self.items.iter_mut().find(|i| i.cfg.id == *id) {
                            (i.cfg.display.x, i.cfg.display.y) = to;
                        }
                    }
                    Target::Group(id) => {
                        if let Some(g) = self.groups.iter_mut().find(|g| g.id == *id) {
                            (g.x, g.y) = to;
                        }
                    }
                }
                self.draw(Instant::now(), false);
            }
            Event::Up => {
                if self.drag.take().is_some() {
                    self.save();
                }
            }
            Event::Wheel(h, delta) if self.edit => {
                if let Some(i) = find(&self.items, h) {
                    let s = &mut self.items[i].cfg.display.scale;
                    *s = (*s + 0.25 * delta.signum() as f32).clamp(0.5, 10.0);
                    self.draw(Instant::now(), false);
                    self.save();
                }
            }
            Event::Right(h) if self.edit => {
                if let Some(i) = find(&self.items, h) {
                    self.item_menu(i);
                }
            }
            _ => {}
        }
    }
}

fn snap(v: i32, grid: i32) -> i32 {
    if grid > 1 {
        (v + grid / 2).div_euclid(grid) * grid
    } else {
        v
    }
}

pub fn run(store: Store, log: Option<PathBuf>, open_settings: bool) -> Result<(), String> {
    unsafe {
        let mut app = App {
            main: create_window(WS_EX_TOOLWINDOW, win::ENGINE_TITLE),
            // Written by default next to the settings, for when something seems off.
            log: File::create(log.unwrap_or_else(|| store.dir.join("log.txt"))).ok(),
            logged: 0,
            started: Instant::now(),
            learned: store.learned(),
            store,
            cfg: AppCfg { hotkeys: Default::default(), ..Default::default() },
            origin: None,
            items: vec![],
            groups: vec![],
            zones: vec![],
            boss: BossCfg::default(),
            panel: Panel::new(),
            bar_shows: BarShows::default(),
            boss_said: None,
            reader: Reader::default(),
            grabber: Grabber::default(),
            game: None,
            game_checked: None,
            edit: false,
            hidden: false,
            raised: None,
            paused: false,
            quit: false,
            hide: false,
            drawing: false,
            from_settings: false,
            interval: 0,
            drag: None,
        };
        app.tray(NIM_ADD, "");
        if let Err(e) = app.load() {
            app.tray(NIM_DELETE, "");
            return Err(e);
        }
        if !app.store.profile_path(&app.cfg.profile).exists() {
            app.save();
        }
        if !app.store.app_path().exists() {
            let _ = model::write(&app.store.app_path(), &app.cfg);
        }
        if open_settings {
            app.open_settings(0);
        }
        crate::update::check_in_background();
        SetTimer(app.main, 1, 50, None);

        // Every change is saved as it happens, so quitting only stores the durations.
        let mut msg: MSG = mem::zeroed();
        while !app.quit && GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            for e in EVENTS.take() {
                app.handle(e);
            }
        }
        app.tray(NIM_DELETE, "");
        let _ = model::write(&app.store.learned_path(), &app.learned);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping() {
        assert_eq!(snap(13, 8), 16);
        assert_eq!(snap(-3, 8), 0);
        assert_eq!(snap(-5, 8), -8);
        assert_eq!(snap(13, 0), 13);
    }


}
