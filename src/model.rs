//! Everything that is saved: app settings, profiles and learned durations.
//! Every field has a default, so old or hand-written files keep loading.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Looks like the baseline image.
    Match,
    /// Looks different from it.
    Differ,
}

/// What a tracker means. The engine only compares images; this says which result
/// is the interesting, time-limited one.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Baseline = ready skill. Active (cooling) while it looks different.
    #[default]
    Cooldown,
    /// Baseline = buff icon. Active while it looks the same.
    Buff,
}
impl Kind {
    pub fn active(self) -> State {
        match self {
            Kind::Cooldown => State::Differ,
            Kind::Buff => State::Match,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    Always,
    Active,
    Inactive,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    /// Live copy of the slot.
    #[default]
    Mirror,
    /// The clean baseline image, with the app drawing the cooldown.
    Icon,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Sweep {
    #[default]
    None,
    Radial,
    Bar,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeSource {
    Off,
    /// Use the duration measured last time.
    #[default]
    #[serde(alias = "digits")]
    Learned,
    Fixed,
}

/// How a cooldown is noticed.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Watch {
    /// The game's countdown number. Needs no tuning and gives the exact time left.
    #[default]
    Number,
    /// Any change from the baseline picture, for things without a number.
    Picture,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Detect {
    /// Per-channel colour change (0-255) before a pixel counts as changed.
    pub pixel_tolerance: u8,
    /// Below this % of changed pixels the area matches its baseline.
    pub min_percent: f32,
    /// Above this % something is covering the slot, so the last state is kept.
    pub max_percent: f32,
    /// Scans in a row needed before a new state is believed.
    pub confirm_scans: u32,
}
impl Default for Detect {
    fn default() -> Self {
        Self { pixel_tolerance: 30, min_percent: 12.0, max_percent: 100.0, confirm_scans: 2 }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Display {
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    pub opacity: f32,
    pub show: Show,
    pub content: Content,
    pub sweep: Sweep,
    /// While active: draw in grey / darken by this much (0-1).
    pub grey: bool,
    pub dim: f32,
    /// Name under the icon.
    pub name: bool,
    /// Countdown text, its size as a fraction of the icon, colour (RRGGBB) and font.
    pub text: bool,
    pub text_size: f32,
    pub text_color: String,
    /// Show tenths of a second below this many seconds. 0 = never, like the game.
    pub tenths_below: f32,
    pub font: String,
    /// Border while inactive (cooldown: ready).
    pub border: bool,
    pub border_color: String,
    /// Seconds the border stays after it became ready. 0 = as long as it is ready.
    pub border_s: f32,
    /// Flash when the active phase ends. 0 = off.
    pub flash_ms: u64,
    /// Keeps flashing in `missing_color` while it isn't running (buff) / is ready (cooldown).
    pub missing_flash: bool,
    /// Also flashes from the early warning (Alerts) until it runs out.
    pub warn_flash: bool,
    pub missing_color: String,
    /// A picture to show instead of the watched slot's, e.g. the skill for a buff. Empty = own.
    pub picture: String,
    pub picture_w: i32,
    pub picture_h: i32,
    /// Pulse during the last N seconds. 0 = off.
    pub pulse_s: f32,
    /// Layout group id; 0 = placed freely.
    pub group: u64,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            scale: 2.0,
            opacity: 1.0,
            show: Show::Always,
            content: Content::Icon,
            sweep: Sweep::Radial,
            grey: false,
            dim: 0.0,
            name: false,
            text: true,
            text_size: 0.5,
            text_color: "FFFFFF".into(),
            tenths_below: 0.0,
            font: "Segoe UI Semibold".into(),
            border: true,
            border_color: "86C67C".into(),
            border_s: 5.0,
            flash_ms: 700,
            missing_flash: false,
            warn_flash: true,
            missing_color: "E03030".into(),
            picture: String::new(),
            picture_w: 0,
            picture_h: 0,
            pulse_s: 0.0,
            group: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Alert {
    /// When the active phase ends (cooldown ready / buff gone).
    pub end_sound: bool,
    pub end_speak: bool,
    /// This many seconds before it ends. 0 = off.
    pub before_s: f32,
    pub before_sound: bool,
    pub before_speak: bool,
    /// "chime", "bell", "alert" or a path to a .wav file.
    pub sound: String,
    pub volume: f32,
    /// No end alert if it was active for less than this.
    pub min_active_s: f32,
    /// Keeps saying `repeat_text` (empty = the name) this often while it is missing / ready. 0 = off.
    pub repeat_s: f32,
    pub repeat_text: String,
}
impl Default for Alert {
    fn default() -> Self {
        Self {
            end_sound: false,
            end_speak: false,
            before_s: 0.0,
            before_sound: true,
            before_speak: false,
            sound: "chime".into(),
            volume: 0.4,
            min_active_s: 0.0,
            repeat_s: 0.0,
            repeat_text: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Tracker {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub kind: Kind,
    /// Watched area in physical screen pixels (see `Profile::origin`).
    pub region: Rect,
    /// Reference image: base64 of w*h RGB bytes.
    pub baseline: String,
    /// Buffs: how it looks once it has run out, same format. Anything that looks like
    /// neither picture (a window over it, the icon blinking) changes nothing.
    pub ended_picture: String,
    /// Buffs from the Buffs page: the buff window it is searched for in, as its line may move.
    pub search: Option<Rect>,
    /// A debuff on the boss: `search` is the area the boss's health bar shows up in, and
    /// the icon is looked for anywhere above that bar.
    pub boss: bool,
    /// The window's top line, same size, and its row in the window: while it can be seen,
    /// the window is open, so a line that is gone means its buff ran out.
    pub anchor: String,
    pub anchor_y: i32,
    /// Ignored pixels: base64 of w*h bytes, non-zero = ignored. Empty = none.
    pub mask: String,
    pub detect: Detect,
    pub watch: Watch,
    /// Countdown for things without a number.
    pub time: TimeSource,
    pub fixed_s: f32,
    pub display: Display,
    pub alert: Alert,
}
impl Default for Tracker {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            enabled: true,
            kind: Kind::default(),
            region: Rect::default(),
            baseline: String::new(),
            ended_picture: String::new(),
            search: None,
            boss: false,
            anchor: String::new(),
            anchor_y: 0,
            mask: String::new(),
            detect: Detect::default(),
            watch: Watch::default(),
            time: TimeSource::default(),
            fixed_s: 10.0,
            display: Display::default(),
            alert: Alert::default(),
        }
    }
}

/// The middle size of the square skill slots added so far.
pub fn usual_slot<'a>(trackers: impl Iterator<Item = &'a Tracker>) -> Option<i32> {
    {
        let mut sizes: Vec<i32> = trackers
            .filter(|t| t.kind == Kind::Cooldown && t.search.is_none() && (t.region.w - t.region.h).abs() <= 2 && t.region.w >= 16)
            .map(|t| t.region.w)
            .collect();
        sizes.sort();
        sizes.get(sizes.len() / 2).copied()
    }
}

/// Where a tracker's picture comes from; each has its own page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Slot,
    BuffWindow,
    Boss,
}

impl Tracker {
    pub fn source(&self) -> Source {
        match self.search {
            None => Source::Slot,
            Some(_) if self.boss => Source::Boss,
            Some(_) => Source::BuffWindow,
        }
    }
    pub fn by_number(&self) -> bool {
        self.kind == Kind::Cooldown && self.watch == Watch::Number
    }
    /// Size of the picture the overlay shows.
    pub fn shown_size(&self) -> (i32, i32) {
        let d = &self.display;
        match () {
            _ if !d.picture.is_empty() => (d.picture_w, d.picture_h),
            // A line of the buff window: only its icon is shown.
            _ if self.search.is_some() => (self.region.h, self.region.h),
            _ => (self.region.w, self.region.h),
        }
    }
    /// The picture the overlay shows: its own, or the one chosen instead.
    pub fn shown_picture(&self) -> Option<Vec<u8>> {
        let (w, h) = self.shown_size();
        if !self.display.picture.is_empty() {
            return decode_rgb(&self.display.picture, Rect { x: 0, y: 0, w, h });
        }
        let own = if self.baseline.is_empty() { &self.ended_picture } else { &self.baseline };
        let px = decode_rgb(own, self.region)?;
        if self.search.is_none() {
            return Some(px);
        }
        let row = (self.region.w * 4) as usize;
        Some(px.chunks_exact(row).flat_map(|r| r[..(w * 4) as usize].to_vec()).collect())
    }
    /// Words to keep saying while missing / ready.
    pub fn reminder(&self) -> String {
        let t = self.alert.repeat_text.trim();
        if t.is_empty() { self.name.clone() } else { t.to_string() }
    }
    /// Is there anything to count down with?
    pub fn timed(&self) -> bool {
        self.by_number() || self.time != TimeSource::Off
    }
}

/// Overlays packed together, e.g. a row in the middle of the screen.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Group {
    pub id: u64,
    pub name: String,
    /// Anchor: the middle of the group, or its top left corner.
    pub x: i32,
    pub y: i32,
    pub centered: bool,
    pub vertical: bool,
    /// Items per line; 0 = one line.
    pub wrap: u32,
    pub gap: i32,
    /// Soonest to finish first.
    pub sort: bool,
    /// Show at most this many; 0 = all.
    pub limit: u32,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Group".into(),
            x: 0,
            y: 0,
            centered: true,
            vertical: false,
            wrap: 0,
            gap: 4,
            sort: false,
            limit: 0,
        }
    }
}

/// Overlays hide while this area matches its baseline (inventory, auction house...).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Zone {
    pub id: u64,
    pub name: String,
    pub region: Rect,
    pub baseline: String,
    pub detect: Detect,
}

/// How debuffs missing on the boss are pointed out.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct BossCfg {
    /// In one panel above the boss's health bar. Off: each one where its overlay is placed.
    pub panel: bool,
    pub size: f32,
    /// Pixels further up than right above the bar.
    pub up: f32,
    /// Says `words` once when one drops off.
    pub speak: bool,
    pub words: String,
    pub volume: f32,
}
impl Default for BossCfg {
    fn default() -> Self {
        Self { panel: true, size: 1.0, up: 0.0, speak: false, words: "Buff missing".into(), volume: 0.6 }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Profile {
    pub version: u32,
    /// Game window area when the regions were picked. If the window moves, the
    /// regions move with it.
    pub origin: Option<Rect>,
    pub trackers: Vec<Tracker>,
    pub groups: Vec<Group>,
    pub zones: Vec<Zone>,
    pub boss: BossCfg,
}
impl Default for Profile {
    fn default() -> Self {
        Self { version: 2, origin: None, trackers: vec![], groups: vec![], zones: vec![], boss: BossCfg::default() }
    }
}

impl Profile {
    pub fn check(&self) -> Result<(), String> {
        let rects = self.trackers.iter().map(|t| (&t.name, t.region));
        for (name, r) in rects.chain(self.zones.iter().map(|z| (&z.name, z.region))) {
            if !(1..=1024).contains(&r.w) || !(1..=1024).contains(&r.h) {
                return Err(format!("\"{name}\": area must be 1-1024 px on each side"));
            }
        }
        Ok(())
    }

    /// Contradicting limits would mean nothing is ever noticed.
    fn fix_limits(&mut self) {
        let t = self.trackers.iter_mut().map(|t| &mut t.detect);
        for d in t.chain(self.zones.iter_mut().map(|z| &mut z.detect)) {
            if d.max_percent < d.min_percent + 5.0 {
                *d = Detect::default();
            }
        }
    }

    /// Moves the overlays to the same relative place on another screen size.
    pub fn fit(&mut self, from: Rect, to: Rect) {
        let (fx, fy) = (to.w as f32 / from.w as f32, to.h as f32 / from.h as f32);
        let place = |x: &mut i32, y: &mut i32| {
            *x = to.x + ((*x - from.x) as f32 * fx).round() as i32;
            *y = to.y + ((*y - from.y) as f32 * fy).round() as i32;
        };
        for t in &mut self.trackers {
            place(&mut t.display.x, &mut t.display.y);
            t.display.scale = (t.display.scale * fy * 20.0).round() / 20.0;
        }
        for g in &mut self.groups {
            place(&mut g.x, &mut g.y);
            g.gap = (g.gap as f32 * fy).round() as i32;
        }
    }

    /// Ids must be unique and non-zero; hand-edited or shared files may not have that.
    fn fix_ids(&mut self) {
        let mut seen = std::collections::HashSet::from([0]);
        let ids = self.trackers.iter_mut().map(|t| &mut t.id);
        for id in ids.chain(self.zones.iter_mut().map(|z| &mut z.id)).chain(self.groups.iter_mut().map(|g| &mut g.id)) {
            while !seen.insert(*id) {
                *id = new_id();
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct AppCfg {
    pub profile: String,
    pub theme: String,
    pub hotkeys: BTreeMap<String, String>,
    /// Drag snapping in pixels; 0 = off.
    pub grid: i32,
    pub hide_from_capture: bool,
    pub scan_ms_active: u32,
    pub scan_ms_idle: u32,
    /// Title of the game window; empty = not bound to a window.
    pub game_window: String,
    pub hide_unfocused: bool,
    /// Shows every countdown this many milliseconds further along, to make up for the
    /// time a screen picture takes. Negative = later.
    pub delay_ms: i32,
    /// Ignore changes that hit every tracker at once (loading screens).
    pub screen_guard: bool,
    /// Size of the box the picker offers where it finds no slot; 0 = the usual size of
    /// the skills already added.
    pub slot_size: i32,
    /// Spacing of the faint lines on the Layout page, in screen pixels; 0 = none.
    pub grid_lines: i32,
}
impl Default for AppCfg {
    fn default() -> Self {
        Self {
            profile: "Default".into(),
            theme: "Dark".into(),
            hotkeys: ACTIONS.iter().map(|a| (a.0.to_string(), a.2.to_string())).collect(),
            grid: 8,
            hide_from_capture: true,
            scan_ms_active: 50,
            scan_ms_idle: 100,
            game_window: "Mabinogi".into(),
            hide_unfocused: true,
            screen_guard: true,
            delay_ms: 0,
            slot_size: 0,
            grid_lines: 100,
        }
    }
}

/// The picker's box where no slot is found, when the user hasn't set one.
pub const SLOT_SIZE: i32 = 40;

impl AppCfg {
    /// The box size for the picker: set by the user, else what the skills already added
    /// have (their interface size), else the game's size at 100%.
    pub fn slot_box<'a>(&self, trackers: impl Iterator<Item = &'a Tracker>) -> i32 {
        if self.slot_size > 0 {
            return self.slot_size;
        }
        usual_slot(trackers).unwrap_or(SLOT_SIZE)
    }
}

/// Hotkey actions: key in the settings file, label, default.
pub const ACTIONS: [(&str, &str, &str); 8] = [
    ("add", "Add a skill", "Ctrl+Alt+N"),
    ("edit", "Edit layout on / off", "Ctrl+Alt+L"),
    ("hide", "Hide / show overlays", "Ctrl+Alt+H"),
    ("pause", "Combat mode on / off", "Ctrl+Alt+P"),
    ("profile", "Next profile", "Ctrl+Alt+J"),
    ("baselines", "Recapture all baselines", "Ctrl+Alt+B"),
    ("settings", "Open settings", "Ctrl+Alt+S"),
    ("quit", "Quit", ""),
];

/// Measured durations by tracker id.
pub type Learned = HashMap<u64, f32>;

#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn app_path(&self) -> PathBuf {
        self.dir.join("app.json")
    }
    /// The last picture of the buff window: x, y, w, h (i32 LE), then BGRA.
    pub fn buff_window_path(&self) -> PathBuf {
        self.dir.join("buff_window.bin")
    }
    /// The last picture of the boss's health bar, same format.
    pub fn boss_path(&self) -> PathBuf {
        self.dir.join("boss_bar.bin")
    }
    pub fn learned_path(&self) -> PathBuf {
        self.dir.join("learned.json")
    }
    pub fn profiles_dir(&self) -> PathBuf {
        self.dir.join("profiles")
    }
    pub fn profile_path(&self, name: &str) -> PathBuf {
        self.profiles_dir().join(format!("{name}.json"))
    }

    pub fn app(&self) -> Result<AppCfg, String> {
        let mut c: AppCfg = read(&self.app_path())?;
        // Actions added in later versions get their default key.
        for (key, _, default) in ACTIONS {
            c.hotkeys.entry(key.into()).or_insert_with(|| default.into());
        }
        if clean_name(&c.profile).is_empty() {
            c.profile = "Default".into();
        }
        Ok(c)
    }

    pub fn profile(&self, name: &str) -> Result<Profile, String> {
        load_profile(&self.profile_path(name))
    }

    pub fn learned(&self) -> Learned {
        read(&self.learned_path()).unwrap_or_default()
    }

    pub fn profile_names(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(self.profiles_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| Some(p.file_stem()?.to_str()?.to_string()))
            .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }
}

pub fn load_profile(path: &Path) -> Result<Profile, String> {
    let mut p: Profile = read(path)?;
    p.check()?;
    p.fix_ids();
    p.fix_limits();
    Ok(p)
}

/// A name that is safe as a file name.
pub fn clean_name(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c)).take(60).collect();
    s.trim().trim_end_matches('.').to_string()
}

pub fn new_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_micros() as u64);
    let last = LAST.fetch_max(now, Ordering::Relaxed);
    if now > last {
        now
    } else {
        LAST.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// A missing file gives the defaults; a broken one is an error, never overwritten.
fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match fs::read_to_string(path) {
        Ok(t) => serde_json::from_str(t.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes beside the target and renames, so a crash can't leave half a file.
pub fn write<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_string_pretty(v)?)?;
    fs::rename(tmp, path)
}

pub fn encode_rgb(bgra: &[u8]) -> String {
    let rgb: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    STANDARD.encode(rgb)
}

/// Back to BGRA. None if missing, corrupt, or the wrong size for the area.
pub fn decode_rgb(s: &str, r: Rect) -> Option<Vec<u8>> {
    let rgb = STANDARD.decode(s).ok()?;
    if rgb.is_empty() || rgb.len() != (r.w * r.h * 3) as usize {
        return None;
    }
    Some(rgb.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 255]).collect())
}

pub fn encode_bytes(b: &[u8]) -> String {
    STANDARD.encode(b)
}

pub fn decode_bytes(s: &str, len: usize) -> Option<Vec<u8>> {
    STANDARD.decode(s).ok().filter(|b| b.len() == len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_round_trips() {
        let r = Rect { x: 0, y: 0, w: 2, h: 1 };
        let px = [1, 2, 3, 255, 4, 5, 6, 255];
        assert_eq!(decode_rgb(&encode_rgb(&px), r).unwrap(), px);
        assert!(decode_rgb(&encode_rgb(&px), Rect { w: 3, ..r }).is_none());
        assert!(decode_rgb("", r).is_none());
    }

    #[test]
    fn minimal_profile_loads_with_unique_ids() {
        let mut p: Profile = serde_json::from_str(
            r#"{"trackers":[{"name":"a","region":{"x":1,"y":2,"w":40,"h":40}},{"name":"b","region":{"x":1,"y":2,"w":40,"h":40}}]}"#,
        )
        .unwrap();
        p.fix_ids();
        p.check().unwrap();
        assert!(p.trackers[0].enabled);
        assert_ne!(p.trackers[0].id, p.trackers[1].id);
        assert_ne!(p.trackers[0].id, 0);
    }

    #[test]
    fn contradicting_limits_are_repaired() {
        let mut p = Profile { trackers: vec![Tracker::default()], ..Default::default() };
        (p.trackers[0].detect.min_percent, p.trackers[0].detect.max_percent) = (41.0, 20.0);
        p.fix_limits();
        assert_eq!(p.trackers[0].detect, Detect::default());
    }

    #[test]
    fn layout_fits_another_resolution() {
        let r = |w, h| Rect { x: 0, y: 0, w, h };
        let mut p = Profile { trackers: vec![Tracker::default()], ..Default::default() };
        let d = &mut p.trackers[0].display;
        (d.x, d.y, d.scale) = (1280, 720, 2.0);
        p.fit(r(2560, 1440), r(3840, 2160));
        let d = &p.trackers[0].display;
        assert_eq!((d.x, d.y, d.scale), (1920, 1080, 3.0));
        p.fit(r(3840, 2160), r(1920, 1080));
        assert_eq!((p.trackers[0].display.x, p.trackers[0].display.scale), (960, 1.5));
    }

    #[test]
    fn bad_area_is_rejected() {
        let p = Profile { trackers: vec![Tracker::default()], ..Default::default() };
        assert!(p.check().is_err());
    }

    #[test]
    fn names_cannot_escape_the_folder() {
        assert_eq!(clean_name(r"..\..\evil"), "....evil");
        assert_eq!(clean_name("  Fury: Fighter. "), "Fury Fighter");
        assert_eq!(clean_name(".."), "");
    }
}

