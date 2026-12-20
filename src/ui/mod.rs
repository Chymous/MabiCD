//! The settings window: its own process, so the overlay stays small while you play.
//! Edits apply right away: they are written to the files the engine reads, and the
//! engine is told to reload. Changes the engine makes (dragging, adding) are picked up
//! from the same files.
mod boss;
mod buffs;
mod layout;
mod pages;
mod skills;
mod theme;
mod widgets;

use crate::{
    digits::Reader,
    engine::cmd,
    model::{self, *},
    surface::Surface,
    win,
};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, TextureHandle};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use theme::Pal;
use widgets::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Skills,
    Buffs,
    Boss,
    Layout,
    Hiding,
    Profiles,
    Hotkeys,
    General,
    Help,
}

const NAV: [(&str, &str, Page); 9] = [
    ("Skills", "\u{E945}", Page::Skills),
    ("Buffs", "\u{E734}", Page::Buffs),
    ("Boss debuffs", "\u{E7C1}", Page::Boss),
    ("Layout", "\u{E7F4}", Page::Layout),
    ("Auto-hide", "\u{ED1A}", Page::Hiding),
    ("Profiles", "\u{E77B}", Page::Profiles),
    ("Hotkeys", "\u{E765}", Page::Hotkeys),
    ("Settings", "\u{E713}", Page::General),
    ("Help", "\u{E897}", Page::Help),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Look,
    Alerts,
    Detection,
}

/// The latest picture of one watched area.
struct Live {
    id: u64,
    region: Rect,
    grab: Surface,
    taken: Instant,
}

struct Ui {
    store: Store,
    cfg: AppCfg,
    saved_cfg: AppCfg,
    profile: Profile,
    saved_profile: Profile,
    learned: Learned,
    /// Set when a file can't be read; nothing is written then.
    broken: Option<String>,
    stamps: (Option<SystemTime>, Option<SystemTime>),
    last_poll: Instant,
    changed_at: Option<Instant>,
    running: bool,
    editing: bool,
    /// The overlays are switched off with the button, hotkey or tray.
    hidden: bool,
    names: Vec<String>,

    pal: Pal,
    hwnd_ready: bool,
    capture_hidden: bool,
    page: Page,
    tab: Tab,
    sel: Option<u64>,
    note: Option<(String, bool, Instant)>,
    textures: HashMap<String, TextureHandle>,
    started: Instant,

    live: Option<Live>,
    reader: Reader,
    layout: layout::State,
    brush: f32,
    listening: Option<String>,
    windows: Vec<String>,
    new_name: String,
    confirm_delete: bool,
    /// Buffs page: the chooser is open.
    choosing: bool,
    buff_shot: Option<buffs::Shot>,
    boss_shot: Option<boss::BossShot>,
    startup: bool,
    shots: Option<shots::Shots>,
}

fn stamp(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

pub fn run(store: Store, select: Option<u64>, shots: Option<PathBuf>) -> Result<(), String> {
    let viewport = egui::ViewportBuilder::default()
        .with_title(win::SETTINGS_TITLE)
        .with_inner_size(if cfg!(feature = "shots") && std::env::var_os("MABI_SMALL").is_some() { [900.0, 560.0] } else { [1080.0, 740.0] })
        .with_min_inner_size([900.0, 560.0])
        .with_icon(std::sync::Arc::new(theme::icon_data()));
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let make = move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
        theme::install_fonts(&cc.egui_ctx);
        let mut ui = Ui::new(store, select, shots);
        ui.set_theme(&cc.egui_ctx);
        Ok(Box::new(ui))
    };
    eframe::run_native(win::SETTINGS_TITLE, options, Box::new(make)).map_err(|e| format!("Could not open settings: {e}"))
}

impl Ui {
    fn new(store: Store, select: Option<u64>, shots: Option<PathBuf>) -> Self {
        let mut u = Self {
            store,
            cfg: AppCfg::default(),
            saved_cfg: AppCfg::default(),
            profile: Profile::default(),
            saved_profile: Profile::default(),
            learned: Learned::default(),
            broken: None,
            stamps: (None, None),
            last_poll: Instant::now(),
            changed_at: None,
            running: win::find_window(win::ENGINE_TITLE).is_some(),
            editing: win::engine_is(win::EDITING),
            hidden: win::engine_is(win::HIDDEN),
            names: vec![],
            pal: theme::DARK,
            hwnd_ready: false,
            capture_hidden: false,
            page: Page::Skills,
            tab: Tab::Look,
            sel: select,
            note: None,
            textures: HashMap::new(),
            started: Instant::now(),
            live: None,
            reader: Reader::default(),
            layout: layout::State::default(),
            brush: 3.0,
            listening: None,
            windows: vec![],
            new_name: String::new(),
            confirm_delete: false,
            choosing: false,
            buff_shot: None,
            boss_shot: None,
            startup: win::runs_at_startup(),
            shots: shots.map(shots::Shots::new),
        };
        u.load();
        u.buff_shot = buffs::load(&u.store);
        u.boss_shot = boss::load(&u.store);
        u
    }

    // ---------- files ----------

    fn load(&mut self) {
        let before = self.profile.trackers.len();
        let same_profile = self.cfg.profile == self.saved_cfg.profile;
        let read = self.store.app().and_then(|c| self.store.profile(&c.profile).map(|p| (c, p)));
        match read {
            Ok((c, p)) => {
                (self.cfg, self.profile, self.broken) = (c, p, None);
                (self.saved_cfg, self.saved_profile) = (self.cfg.clone(), self.profile.clone());
            }
            Err(e) => self.broken = Some(e),
        }
        self.stamps = self.current_stamps();
        self.names = self.store.profile_names();
        self.learned = self.store.learned();
        // Jump to a skill that was just added in the engine.
        let t = &self.profile.trackers;
        if t.len() == before + 1 && before > 0 && same_profile {
            self.sel = t.last().map(|t| t.id);
        }
        if !t.iter().any(|t| Some(t.id) == self.sel) {
            self.sel = t.first().map(|t| t.id);
        }
    }

    fn current_stamps(&self) -> (Option<SystemTime>, Option<SystemTime>) {
        (stamp(&self.store.app_path()), stamp(&self.store.profile_path(&self.cfg.profile)))
    }

    /// Writes what changed and tells the engine.
    fn save(&mut self) {
        self.changed_at = None;
        if self.broken.is_some() {
            return;
        }
        let mut result = Ok(());
        if self.profile != self.saved_profile {
            result = model::write(&self.store.profile_path(&self.cfg.profile), &self.profile);
        }
        if self.cfg != self.saved_cfg {
            result = result.and(model::write(&self.store.app_path(), &self.cfg));
        }
        if let Err(e) = result {
            return self.say(format!("Could not save: {e}"), true);
        }
        (self.saved_cfg, self.saved_profile) = (self.cfg.clone(), self.profile.clone());
        self.stamps = self.current_stamps();
        win::tell_engine(win::WM_RELOAD, 0, 0);
    }

    /// Runs an engine command, after making sure it has the latest settings.
    fn engine(&mut self, command: usize, id: u64) {
        self.save();
        if !win::tell_engine(win::WM_COMMAND_ID, command, id) {
            self.say("The overlay isn't running. Start it at the bottom of this window.".into(), true);
        }
    }

    fn say(&mut self, text: String, bad: bool) {
        self.note = Some((text, bad, Instant::now()));
    }

    fn set_theme(&mut self, ctx: &egui::Context) {
        self.pal = theme::resolve(&self.cfg.theme);
        theme::apply(ctx, &self.pal);
        self.hwnd_ready = false;
    }

    /// Switches profile; current edits are saved first.
    fn open_profile(&mut self, name: &str) {
        self.save();
        self.cfg.profile = name.to_string();
        if !self.store.profile_path(name).exists() {
            let _ = model::write(&self.store.profile_path(name), &Profile::default());
        }
        if let Err(e) = model::write(&self.store.app_path(), &self.cfg) {
            self.say(format!("Could not switch: {e}"), true);
        }
        self.sel = None;
        self.load();
        win::tell_engine(win::WM_RELOAD, 0, 0);
    }

    // ---------- pictures ----------

    fn offset(&self) -> (i32, i32) {
        let now = (!self.cfg.game_window.is_empty())
            .then(|| win::find_window(&self.cfg.game_window).and_then(win::client_rect))
            .flatten();
        match (self.profile.origin, now) {
            (Some(o), Some(n)) => (n.x - o.x, n.y - o.y),
            _ => (0, 0),
        }
    }

    /// Keeps `live` showing the given area, refreshed a few times a second.
    fn watch(&mut self, ctx: &egui::Context, id: u64, region: Rect) {
        ctx.request_repaint_after(Duration::from_millis(100));
        let o = self.offset();
        let same = self.live.as_ref().is_some_and(|l| l.id == id && l.region == region);
        if !same {
            let grab = Surface::new(region.w, region.h);
            self.live = Some(Live { id, region, grab, taken: Instant::now() - Duration::from_secs(1) });
        }
        if let Some(l) = self.live.as_mut().filter(|l| l.taken.elapsed() > Duration::from_millis(90)) {
            l.grab.grab(region.x + o.0, region.y + o.1);
            l.taken = Instant::now();
        }
    }

    /// Uploads a BGRA picture. Opaque unless `premultiplied`.
    fn texture(&mut self, ctx: &egui::Context, key: &str, px: &[u8], w: i32, h: i32, premultiplied: bool) -> TextureHandle {
        let pixels = px
            .chunks_exact(4)
            .map(|p| {
                if premultiplied {
                    Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])
                } else {
                    Color32::from_rgb(p[2], p[1], p[0])
                }
            })
            .collect();
        let img = egui::ColorImage { size: [w as usize, h as usize], pixels };
        let t = self
            .textures
            .entry(key.to_string())
            .or_insert_with(|| ctx.load_texture(key, egui::ColorImage::example(), egui::TextureOptions::NEAREST));
        t.set(img, egui::TextureOptions::NEAREST);
        t.clone()
    }

    /// Small baseline picture of a tracker, uploaded once per baseline.
    fn thumb(&mut self, ctx: &egui::Context, t: &Tracker) -> Option<TextureHandle> {
        let pic = if t.baseline.is_empty() { &t.ended_picture } else { &t.baseline };
        let tail = pic.len().saturating_sub(64);
        let key = format!("thumb-{}-{}-{}-{}", t.id, pic.len(), pic.get(tail..)?, t.display.picture.len());
        if let Some(h) = self.textures.get(&key) {
            return Some(h.clone());
        }
        let (w, h) = t.shown_size();
        let px = t.shown_picture()?;
        Some(self.texture(ctx, &key, &px, w, h, false))
    }

    // ---------- frame ----------

    fn housekeeping(&mut self, ctx: &egui::Context) {
        if !self.hwnd_ready {
            if let Some(h) = win::find_window(win::SETTINGS_TITLE) {
                let p = &self.pal;
                win::set_title_bar(h, p.dark, theme::rgb(p.sidebar), theme::rgb(p.text), theme::rgb(p.line));
                win::set_window_icon(h);
                self.hwnd_ready = true;
            }
        }
        // Live pictures must not show this window when it lies over the game.
        let hide = !cfg!(feature = "shots")
            && matches!(self.page, Page::Skills | Page::Buffs | Page::Boss)
            && self.tab == Tab::Detection
            && self.sel.is_some();
        if hide != self.capture_hidden {
            if let Some(h) = win::find_window(win::SETTINGS_TITLE) {
                win::set_hidden_from_capture(h, hide);
                self.capture_hidden = hide;
            }
        }
        if self.cfg != self.saved_cfg || self.profile != self.saved_profile {
            // Short pause, so dragging a slider doesn't write the file on every frame.
            let t = *self.changed_at.get_or_insert_with(Instant::now);
            if t.elapsed() > Duration::from_millis(120) {
                self.save();
            }
            ctx.request_repaint_after(Duration::from_millis(60));
        } else if self.last_poll.elapsed() > Duration::from_millis(250) {
            self.last_poll = Instant::now();
            self.running = win::find_window(win::ENGINE_TITLE).is_some();
            self.editing = win::engine_is(win::EDITING);
            self.hidden = win::engine_is(win::HIDDEN);
            if self.buffs_stamp_changed() {
                self.buff_shot = buffs::load(&self.store);
            }
            if self.boss_stamp_changed() {
                self.boss_shot = boss::load(&self.store);
            }
            if self.current_stamps() != self.stamps {
                let theme = self.cfg.theme.clone();
                self.load();
                if theme != self.cfg.theme {
                    self.set_theme(ctx);
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(300));
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.confirm_delete = false;
        if self.listening.take().is_some() {
            win::tell_engine(win::WM_COMMAND_ID, cmd::KEYS_ON, 0);
        }
        if page == Page::Hiding {
            self.windows = win::window_titles();
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
            theme::brand(ui.painter(), r.center(), 14.0, &p);
            ui.add_space(2.0);
            ui.label(RichText::new(if cfg!(feature = "dev") { "MabiCD TEST" } else { "MabiCD" }).font(theme::semi(17.0)).color(p.text));
        });
        ui.add_space(22.0);
        // In a low window the entries move closer together, above the profile picker.
        let gap = 4.0 + 2.0 * ui.spacing().item_spacing.y;
        let h = ((ui.available_height() - 62.0) / NAV.len() as f32 - gap).clamp(28.0, 42.0);
        for (label, glyph, page) in NAV {
            if nav_item(ui, &p, glyph, label, self.page == page, h) {
                self.go(page);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            let mut pick = self.cfg.profile.clone();
            egui::ComboBox::from_id_salt("profile").width(ui.available_width() - 8.0).selected_text(&self.cfg.profile).show_ui(
                ui,
                |ui| {
                    for n in &self.names {
                        ui.selectable_value(&mut pick, n.clone(), n);
                    }
                },
            );
            ui.label(RichText::new("Profile").size(11.5).color(p.muted));
            if pick != self.cfg.profile {
                self.open_profile(&pick);
            }
        });
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.horizontal(|ui| {
            let fresh = self.note.as_ref().filter(|n| n.2.elapsed() < Duration::from_secs(8));
            let (dot, text) = match (&self.broken, fresh, self.running) {
                (Some(e), _, _) => (Color32::from_rgb(0xD0, 0x6A, 0x5A), format!("Can't read {e}. Nothing will be overwritten.")),
                (_, Some((t, bad, _)), _) => (if *bad { Color32::from_rgb(0xD0, 0x6A, 0x5A) } else { p.ready }, t.clone()),
                (_, _, true) if self.editing => (p.accent, "Editing the layout: drag the overlays in the game.".into()),
                (_, _, true) if self.hidden => (p.accent, "The overlay is hidden.".into()),
                (_, _, true) => (p.ready, "Overlay running. Changes apply right away.".into()),
                _ => (p.muted, "The overlay isn't running.".into()),
            };
            ui.label(RichText::new("\u{25CF}").size(11.0).color(dot));
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(p.secondary)).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if self.running {
                    if gold(ui, &p, "Add a skill", egui::vec2(120.0, 36.0)).clicked() {
                        self.page = Page::Skills;
                        self.engine(cmd::ADD, 0);
                    }
                    let edit = if self.editing {
                        gold(ui, &p, "Finish editing layout", egui::vec2(180.0, 36.0))
                            .on_hover_text("Locks the overlays again, so clicks go through to the game.")
                    } else {
                        outline(ui, &p, RichText::new("Edit layout").size(14.0), 112.0, 36.0)
                            .on_hover_text("Unlocks the overlays in the game, so you can drag them and scroll to resize.")
                    };
                    if edit.clicked() {
                        self.engine(cmd::EDIT, 0);
                        self.editing = !self.editing;
                        self.hidden &= !self.editing;
                    }
                    // While editing, the overlays always show.
                    if !self.editing {
                        let toggle = outline(ui, &p, RichText::new("Toggle overlay").size(14.0), 124.0, 36.0)
                            .on_hover_text("Shows or hides all overlays. The hotkey and the tray menu do the same.");
                        if toggle.clicked() {
                            self.engine(cmd::HIDE, 0);
                            self.hidden = !self.hidden;
                        }
                    }
                } else if gold(ui, &p, "Start overlay", egui::vec2(130.0, 36.0)).clicked() {
                    let run = std::env::current_exe().and_then(|exe| {
                        std::process::Command::new(exe).arg("--minimized").arg("--data").arg(&self.store.dir).spawn()
                    });
                    if let Err(e) = run {
                        self.say(format!("Could not start it: {e}"), true);
                    }
                }
            });
        });
    }
}

impl eframe::App for Ui {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.housekeeping(ctx);
        self.capture_hotkey(ctx);
        if let Some(mut s) = self.shots.take() {
            if s.step(self, ctx) {
                self.shots = Some(s);
            }
        }
        let p = self.pal;
        let line = Stroke::new(1.0_f32, p.line);
        let frame = |fill, l, r, t, b| {
            egui::Frame::none().fill(fill).inner_margin(egui::Margin { left: l, right: r, top: t, bottom: b })
        };
        egui::SidePanel::left("nav")
            .exact_width(206.0)
            .resizable(false)
            .frame(frame(p.sidebar, 14.0, 14.0, 20.0, 14.0).stroke(line))
            .show(ctx, |ui| self.sidebar(ui));
        egui::TopBottomPanel::bottom("footer")
            .frame(frame(p.bg, 26.0, 20.0, 12.0, 12.0).stroke(line))
            .show(ctx, |ui| self.footer(ui));
        egui::CentralPanel::default().frame(frame(p.bg, 26.0, 14.0, 20.0, 0.0)).show(ctx, |ui| {
            let (title, sub) = match self.page {
                Page::Skills => ("Skills", "What to watch, and how each one looks and sounds."),
                Page::Buffs => ("Buffs", "Read from the game's buff window. Pick the ones that matter."),
                Page::Boss => ("Boss debuffs", "Shows what is missing on the boss, wherever its icon is in the row."),
                Page::Layout => ("Layout", "Where the overlays are on your screen."),
                Page::Hiding => ("Auto-hide", "When the overlays should get out of the way."),
                Page::Profiles => ("Profiles", "A separate set of skills and layout for each arcana or character."),
                Page::Hotkeys => ("Hotkeys", "These work while the game is in front."),
                Page::General => ("Settings", "Startup, appearance and scanning."),
                Page::Help => ("Help", "How to set things up, and what to do when something is off."),
            };
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(title).font(theme::semi(25.0)).color(p.text));
            ui.label(RichText::new(sub).size(13.5).color(p.secondary));
            ui.add_space(14.0);
            if self.page == Page::Skills {
                return self.skills_page(ui, ctx, Source::Slot);
            }
            if self.page == Page::Buffs {
                return self.skills_page(ui, ctx, Source::BuffWindow);
            }
            if self.page == Page::Boss {
                return self.skills_page(ui, ctx, Source::Boss);
            }
            egui::ScrollArea::vertical().id_salt(format!("{:?}", self.page)).auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 14.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                match self.page {
                    Page::Layout => self.layout_page(ui, ctx),
                    Page::Hiding => self.hiding_page(ui),
                    Page::Profiles => self.profiles_page(ui),
                    Page::Hotkeys => self.hotkeys_page(ui),
                    Page::General => self.general_page(ui, ctx),
                    Page::Help => self.help_page(ui),
                    Page::Skills | Page::Buffs | Page::Boss => {}
                }
                ui.add_space(8.0);
            });
        });
    }

    /// Test aid: clicks at "x y", drags with "drag x0 y0 x1 y1" or types "type ..." from the
    /// file named by MABI_CLICKS.
    #[cfg(feature = "shots")]
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        thread_local!(static STEPS: std::cell::RefCell<std::collections::VecDeque<Vec<egui::Event>>> = Default::default());
        if let Some(step) = STEPS.with_borrow_mut(|s| s.pop_front()) {
            return raw.events.extend(step);
        }
        let Some(path) = std::env::var_os("MABI_CLICKS") else { return };
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        if let Some(t) = text.strip_prefix("type ") {
            raw.events.push(egui::Event::Text(t.into()));
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(d) = text.strip_prefix("drag ") {
            let v: Vec<f32> = d.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            let [x0, y0, x1, y1] = v[..] else { return };
            let _ = std::fs::remove_file(path);
            let (a, b) = (egui::pos2(x0, y0), egui::pos2(x1, y1));
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut steps = vec![vec![egui::Event::PointerMoved(a)], vec![button(a, true)]];
            steps.extend((1..=6).map(|i| vec![egui::Event::PointerMoved(a + (b - a) * (i as f32 / 6.0))]));
            steps.push(vec![button(b, false)]);
            return STEPS.with_borrow_mut(|s| s.extend(steps));
        }
        let v: Vec<f32> = text.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        let [x, y] = v[..] else { return };
        let _ = std::fs::remove_file(path);
        let pos = egui::pos2(x, y);
        raw.events.push(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            raw.events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
        if self.listening.is_some() {
            win::tell_engine(win::WM_COMMAND_ID, cmd::KEYS_ON, 0);
        }
    }
}

/// Development aid (`--features shots`): saves every page as a picture and quits.
mod shots {
    use super::*;

    pub struct Shots {
        #[cfg_attr(not(feature = "shots"), allow(dead_code))]
        dir: PathBuf,
        #[cfg_attr(not(feature = "shots"), allow(dead_code))]
        frame: usize,
    }

    impl Shots {
        pub fn new(dir: PathBuf) -> Self {
            Self { dir, frame: 0 }
        }

        #[cfg(not(feature = "shots"))]
        pub fn step(&mut self, _: &mut Ui, _: &egui::Context) -> bool {
            false
        }

        #[cfg(feature = "shots")]
        pub fn step(&mut self, ui: &mut Ui, ctx: &egui::Context) -> bool {
            use Page::*;
            let views = [
                (Skills, Tab::Look),
                (Skills, Tab::Alerts),
                (Skills, Tab::Detection),
                (Buffs, Tab::Look),
                (Buffs, Tab::Alerts),
                (Boss, Tab::Look),
                (Boss, Tab::Detection),
                (Layout, Tab::Look),
                (Hiding, Tab::Look),
                (Profiles, Tab::Look),
                (Hotkeys, Tab::Look),
                (General, Tab::Look),
                (Help, Tab::Look),
            ];
            let (i, f) = (self.frame / 12, self.frame % 12);
            self.frame += 1;
            ctx.request_repaint();
            let image = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = image {
                let done = self.frame / 12 - (self.frame % 12 < 6) as usize;
                let name = format!("{:02}_{:?}_{:?}.bmp", done, views[done].0, views[done].1);
                save_bmp(&self.dir.join(name), &img);
            }
            match (views.get(i), f) {
                (Some(v), 0) => {
                    ui.go(v.0);
                    ui.tab = v.1;
                }
                (Some(_), 6) => ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot),
                (None, 0) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
            true
        }
    }

    #[cfg(feature = "shots")]
    fn save_bmp(path: &Path, img: &egui::ColorImage) {
        let (w, h) = (img.size[0] as u32, img.size[1] as u32);
        let mut b = b"BM".to_vec();
        for v in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        img.pixels.iter().for_each(|p| b.extend([p.b(), p.g(), p.r(), 255]));
        let _ = std::fs::write(path, b);
    }
}
