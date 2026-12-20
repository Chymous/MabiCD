//! The smaller pages.
use super::{theme, widgets::*, Ui};
use crate::{
    engine::cmd,
    hotkey,
    model::{self, *},
    win,
};
use eframe::egui::{self, RichText};
use std::time::Duration;

impl Ui {
    // ---------- auto-hide ----------

    pub(super) fn hiding_page(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        card(ui, &p, "\u{E7FC}", "Game window", |ui| {
            field(ui, &p, "Window", |ui| {
                let shown = if self.cfg.game_window.is_empty() { "Any (not bound)" } else { &self.cfg.game_window }.to_string();
                egui::ComboBox::from_id_salt("window").width(280.0).selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.cfg.game_window, String::new(), "Any (not bound)");
                    for w in &self.windows {
                        ui.selectable_value(&mut self.cfg.game_window, w.clone(), w);
                    }
                });
                if button(ui, &p, "Refresh").clicked() {
                    self.windows = win::window_titles();
                }
            });
            if !self.cfg.game_window.is_empty() {
                let found = win::find_window(&self.cfg.game_window).is_some();
                field(ui, &p, "Status", |ui| {
                    ui.label(RichText::new("\u{25CF}").size(11.0).color(if found { p.ready } else { p.muted }));
                    ui.label(if found { "Found" } else { "Not open" });
                });
                hint(ui, &p, "Watched areas follow this window when it moves, and slots covered by another program are left alone.");
                theme::check(ui, &mut self.cfg.hide_unfocused, "Hide the overlays while another program is in front");
            }
        });
        card(ui, &p, "\u{E719}", "Game windows such as inventory or auction house", |ui| {
            hint(ui, &p, "Open the window in game, then add a small part of it that always looks the same, like its title. While that part is visible, the overlays are hidden.");
            let mut remove = None;
            let mut recapture = None;
            for z in &mut self.profile.zones {
                ui.push_id(z.id, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([190.0, 28.0], egui::TextEdit::singleline(&mut z.name).margin(egui::vec2(8.0, 5.0)));
                        let tip = "Do this while the window is open in game.";
                        if button(ui, &p, "Recapture").on_hover_text(tip).clicked() {
                            recapture = Some(z.id);
                        }
                        if button(ui, &p, "Remove").clicked() {
                            remove = Some(z.id);
                        }
                    });
                });
            }
            if let Some(id) = remove {
                self.profile.zones.retain(|z| z.id != id);
            }
            if let Some(id) = recapture {
                self.engine(cmd::ZONE_BASELINE, id);
            }
            if button(ui, &p, "Add a window").clicked() {
                self.engine(cmd::ADD_ZONE, 0);
            }
        });
        card(ui, &p, "\u{E72C}", "Loading screens", |ui| {
            theme::check(ui, &mut self.cfg.screen_guard, "No alerts when all skills change at the same moment");
            explain(ui, &p, "Only matters for buffs and for skills watched by picture, from three of them up.");
        });
    }

    // ---------- profiles ----------

    pub(super) fn profiles_page(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let mut open = None;
        card(ui, &p, "\u{E77B}", "Your profiles", |ui| {
            for n in &self.names {
                let cur = *n == self.cfg.profile;
                ui.horizontal(|ui| {
                    ui.set_height(30.0);
                    ui.label(RichText::new("\u{25CF}").size(11.0).color(if cur { p.accent } else { p.line_strong }));
                    ui.label(RichText::new(n).size(14.0));
                    if cur {
                        ui.label(RichText::new("in use").size(12.0).color(p.muted));
                    } else if button(ui, &p, "Use").clicked() {
                        open = Some(n.clone());
                    }
                });
            }
        });
        if let Some(n) = open {
            self.open_profile(&n);
        }
        card(ui, &p, "\u{E710}", "New, copy or rename", |ui| {
            field(ui, &p, "Name", |ui| {
                let edit = egui::TextEdit::singleline(&mut self.new_name).hint_text("For example Fury Fighter");
                ui.add_sized([240.0, 30.0], edit.margin(egui::vec2(8.0, 6.0)));
            });
            let name = model::clean_name(&self.new_name);
            let free = !name.is_empty() && !self.names.iter().any(|n| n.eq_ignore_ascii_case(&name));
            ui.add_enabled_ui(free, |ui| {
                ui.horizontal(|ui| {
                    let new = button(ui, &p, "New empty profile").clicked();
                    let copy = button(ui, &p, &format!("Copy \"{}\"", self.cfg.profile)).clicked();
                    let rename = button(ui, &p, &format!("Rename \"{}\"", self.cfg.profile)).clicked();
                    if !(new || copy || rename) {
                        return;
                    }
                    self.save();
                    let (from, to) = (self.store.profile_path(&self.cfg.profile), self.store.profile_path(&name));
                    let done = if rename {
                        std::fs::rename(from, to)
                    } else if copy {
                        std::fs::copy(from, to).map(|_| ())
                    } else {
                        model::write(&to, &Profile::default())
                    };
                    match done {
                        Ok(()) => {
                            self.new_name.clear();
                            self.open_profile(&name);
                        }
                        Err(e) => self.say(format!("That didn't work: {e}"), true),
                    }
                });
            });
            if !name.is_empty() && !free {
                hint(ui, &p, "That name is taken.");
            }
        });
        card(ui, &p, "\u{E72D}", "Share", |ui| {
            hint(ui, &p, "A profile is one file. It includes small pictures of the watched slots. Positions fit the same resolution and interface layout.");
            ui.horizontal(|ui| {
                if button(ui, &p, "Export this profile").clicked() {
                    self.save();
                    let name = format!("{}.json", self.cfg.profile);
                    if let Some(to) = win::file_dialog(true, ("Profile", "json"), &name) {
                        match std::fs::copy(self.store.profile_path(&self.cfg.profile), &to) {
                            Ok(_) => self.say(format!("Saved {}", to.display()), false),
                            Err(e) => self.say(format!("Could not export: {e}"), true),
                        }
                    }
                }
                if button(ui, &p, "Import a profile").clicked() {
                    if let Some(from) = win::file_dialog(false, ("Profile", "json"), "") {
                        self.import(&from);
                    }
                }
                if button(ui, &p, "Open folder").clicked() {
                    win::open(&self.store.profiles_dir().display().to_string());
                }
            });
        });
        if self.names.len() > 1 {
            let text = if self.confirm_delete { "Click again to delete it for good" } else { "Delete this profile" };
            if button(ui, &p, text).clicked() {
                if !self.confirm_delete {
                    self.confirm_delete = true;
                } else {
                    self.confirm_delete = false;
                    let gone = self.cfg.profile.clone();
                    if let Some(next) = self.names.iter().find(|n| **n != gone).cloned() {
                        self.open_profile(&next);
                        let _ = std::fs::remove_file(self.store.profile_path(&gone));
                        self.names = self.store.profile_names();
                    }
                }
            }
        }
    }

    fn import(&mut self, from: &std::path::Path) {
        let result = model::load_profile(from).and_then(|profile| {
            let stem = model::clean_name(&from.file_stem().unwrap_or_default().to_string_lossy());
            let stem = if stem.is_empty() { "Imported".to_string() } else { stem };
            let taken = |n: &str| self.names.iter().any(|x| x.eq_ignore_ascii_case(n));
            let name = (1..)
                .map(|i| if i == 1 { stem.clone() } else { format!("{stem} {i}") })
                .find(|n| !taken(n))
                .unwrap_or_default();
            model::write(&self.store.profile_path(&name), &profile).map_err(|e| e.to_string())?;
            Ok(name)
        });
        match result {
            Ok(name) => {
                self.open_profile(&name);
                self.say(format!("Imported {name}."), false);
            }
            Err(e) => self.say(format!("Not a usable profile: {e}"), true),
        }
    }

    // ---------- hotkeys ----------

    pub(super) fn hotkeys_page(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        card(ui, &p, "\u{E765}", "Hotkeys", |ui| {
            hint(ui, &p, "Click a box and press the keys. Esc leaves it as it was, Backspace clears it.");
            for (key, label, _) in ACTIONS {
                ui.horizontal(|ui| {
                    column_label(ui, &p, label, 210.0);
                    let combo = self.cfg.hotkeys.get(key).cloned().unwrap_or_default();
                    let listening = self.listening.as_deref() == Some(key);
                    let twice = !combo.is_empty() && self.cfg.hotkeys.values().filter(|v| **v == combo).count() > 1;
                    let text = if listening {
                        "Press keys...".to_string()
                    } else if combo.is_empty() {
                        "Not set".into()
                    } else {
                        combo
                    };
                    let col = if listening { p.accent_deep } else { p.text };
                    if outline(ui, &p, RichText::new(text).font(theme::mono(12.5)).color(col), 170.0, 32.0).clicked() {
                        self.listening = Some(key.to_string());
                        win::tell_engine(win::WM_COMMAND_ID, cmd::KEYS_OFF, 0);
                    }
                    if twice {
                        hint(ui, &p, "Used twice");
                    }
                });
            }
            if button(ui, &p, "Restore defaults").clicked() {
                self.cfg.hotkeys = AppCfg::default().hotkeys;
            }
        });
    }

    pub(super) fn capture_hotkey(&mut self, ctx: &egui::Context) {
        let Some(action) = self.listening.clone() else { return };
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = pressed else { return };
        match key {
            egui::Key::Escape => {}
            egui::Key::Backspace | egui::Key::Delete => {
                self.cfg.hotkeys.insert(action, String::new());
            }
            _ => {
                if hotkey::key_code(key.name()).is_none() {
                    return;
                }
                let mods = [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")];
                let combo: String = mods.iter().filter(|(on, _)| *on).map(|(_, s)| *s).collect();
                let function_key = key.name().len() > 1 && key.name().starts_with('F');
                if combo.is_empty() && !function_key {
                    // It would take the key away from the game and from typing.
                    return self.say("Add Ctrl, Alt or Shift, or use an F key.".into(), true);
                }
                self.cfg.hotkeys.insert(action, combo + key.name());
            }
        }
        self.listening = None;
        self.save();
        win::tell_engine(win::WM_COMMAND_ID, cmd::KEYS_ON, 0);
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    // ---------- settings and about ----------

    pub(super) fn general_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.pal;
        let mut new_theme = false;
        two_col(
            ui,
            self,
            |ui, s| {
                card(ui, &p, "\u{E7E8}", "Startup", |ui| {
                    if theme::check(ui, &mut s.startup, "Start with Windows, in the tray").clicked() {
                        if let Err(e) = win::set_startup(s.startup) {
                            s.say(format!("Could not change startup: {e}"), true);
                        }
                        s.startup = win::runs_at_startup();
                    }
                    hint(ui, &p, "Closing this window leaves the overlay running. Quit it from the tray icon.");
                });
                card(ui, &p, "\u{E790}", "Appearance", |ui| {
                    field(ui, &p, "Theme", |ui| {
                        let opts = [("System".to_string(), "System"), ("Light".to_string(), "Light"), ("Dark".to_string(), "Dark")];
                        new_theme = theme::segmented(ui, &p, &mut s.cfg.theme, &opts, 66.0);
                    });
                });
            },
            |ui, s| {
                card(ui, &p, "\u{E80A}", "Overlay", |ui| {
                    let mut g = s.cfg.grid as f32;
                    field(ui, &p, "Snap to grid", |ui| {
                        slider(ui, &p, &mut g, 0.0..=64.0, 2.0, |v| if v < 2.0 { "Off".into() } else { format!("{v:.0} px") })
                    });
                    s.cfg.grid = g as i32;
                    // The box "Add a skill" offers where it can't find a slot by itself.
                    let usual = crate::model::usual_slot(s.profile.trackers.iter());
                    let mut auto = s.cfg.slot_size == 0;
                    field(ui, &p, "Slot size", |ui| {
                        if theme::check(ui, &mut auto, "Automatic").clicked() {
                            s.cfg.slot_size = if auto { 0 } else { usual.unwrap_or(crate::model::SLOT_SIZE) };
                        }
                        if !auto {
                            let mut v = s.cfg.slot_size as f32;
                            slider(ui, &p, &mut v, 16.0..=120.0, 1.0, |v| format!("{v:.0} px"));
                            s.cfg.slot_size = v as i32;
                        }
                    });
                    let now = match usual {
                        _ if !auto => format!("{} px", s.cfg.slot_size),
                        Some(u) => format!("{u} px, the size of your skills so far"),
                        None => format!("{} px until you add a skill", crate::model::SLOT_SIZE),
                    };
                    hint(ui, &p, &format!("The box \"Add a skill\" offers where it doesn't find a slot by itself: {now}. Scroll while picking to change it there."));
                    theme::check(ui, &mut s.cfg.hide_from_capture, "Keep overlays out of screenshots and recordings");
                    hint(ui, &p, "Leave this on if an overlay sits over a watched slot. Turn it off to show overlays on stream.");
                });
                card(ui, &p, "\u{E9D9}", "Scanning", |ui| {
                    for (label, v, hi) in [("In use", &mut s.cfg.scan_ms_active, 200.0), ("Idle", &mut s.cfg.scan_ms_idle, 500.0)] {
                        let mut ms = *v as f32;
                        field(ui, &p, label, |ui| slider(ui, &p, &mut ms, 20.0..=hi, 5.0, |v| format!("{v:.0} ms")));
                        *v = ms as u32;
                    }
                    hint(ui, &p, "Time between scans while something is on cooldown, and while everything is ready. Lower reacts faster, higher is lighter.");
                    let mut ms = s.cfg.delay_ms as f32;
                    field(ui, &p, "Delay compensation", |ui| {
                        let show = |v: f32| match v as i32 {
                            0 => "Off".to_string(),
                            v if v > 0 => format!("{v} ms earlier"),
                            v => format!("{} ms later", -v),
                        };
                        slider(ui, &p, &mut ms, -300.0..=300.0, 10.0, show)
                    });
                    s.cfg.delay_ms = ms as i32;
                    hint(ui, &p, "If the overlay's countdown runs a little behind the game's, move this right until they change together.");
                });
            },
        );
        if new_theme {
            self.set_theme(ctx);
        }
    }

    pub(super) fn help_page(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        card(ui, &p, "\u{E897}", "Getting started", |ui| {
            for (title, text) in [
                ("Add skills", "Click Add a skill, then click its slot in the game. The slot is outlined for you. For a whole bar, add one skill, then use Detection > Add the rest of the bar."),
                ("Place them", "Drag them on the Layout page, or press Edit layout and drag them in the game. Press Edit layout again to lock them, so clicks go to the game."),
                ("Choose the look", "Skills > Look has ready-made styles. Use this look for all skills copies one to the rest."),
                ("Get alerts", "Skills > Alerts plays a sound or says the name when a skill is ready, or some seconds before."),
                ("Boss debuffs", "On the Boss debuffs page, box in the boss's health bar with the icons above it, then click the debuffs you care about. Each one shows on screen while the boss doesn't have it."),
                ("Buffs", "Add the buff's icon in the buff list while it is running, and set the type to Buff at the top. Its time left comes from how long it lasted last time, or set Detection > Time left to Fixed (Berserker's Fury: 300 s). Alerts can warn you before it runs out."),
            ] {
                ui.label(RichText::new(title).font(theme::semi(13.5)).color(p.accent_deep));
                hint(ui, &p, text);
            }
        });
        card(ui, &p, "\u{E90F}", "If something is off", |ui| {
            for (title, text) in [
                ("A cooldown isn't noticed", "Open the skill's Detection tab while it cools down. It should say the number it reads. If it says none, click Snap to the slot, or pick the slot again."),
                ("You moved a skill bar", "Click Find moved slots under the skill list."),
                ("You changed the resolution", "The Layout page offers to fit everything to the new size."),
                ("The overlay shows a number twice", "That is the live slot with the game's own number, plus ours. Choose the Radial style, or turn the text off."),
                ("No overlays at all", "Check that combat mode is on and the overlays aren't hidden (tray icon). They also hide while another program is in front; see Auto-hide."),
                ("Everything is black", "The game runs in exclusive fullscreen. Use borderless or windowed mode."),
            ] {
                ui.label(RichText::new(title).font(theme::semi(13.5)).color(p.accent_deep));
                hint(ui, &p, text);
            }
        });
        card(ui, &p, "\u{E946}", "MabiCD", |ui| {
            field(ui, &p, "Version", |ui| {
                ui.label(env!("CARGO_PKG_VERSION"));
            });
            hint(ui, &p, "Takes pictures of the small screen areas you choose and draws its own windows. It does not read game memory, open the game process or send input. Its only use of the network is checking GitHub for a new version when it starts.");
            hint(ui, &p, "Unofficial and not affiliated with or endorsed by Nexon. Mabinogi and its logo belong to Nexon. Third-party tools may be against the game's terms of service; use it at your own risk.");
            hint(ui, &p, "Open source under the MIT license.");
            if button(ui, &p, "Open settings folder").clicked() {
                win::open(&self.store.dir.display().to_string());
            }
        });
    }
}

