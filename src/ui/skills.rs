//! The Skills page: list on the left, the selected skill's options on the right.
use super::{layout::group_choice, theme, widgets::*, Pal, Tab, Ui};
use crate::{
    detect::{classify, diff_percent, pixel_changed},
    digits::MARGIN,
    engine::cmd,
    item::{style, text_image, Phase},
    model::*,
    render,
    slots::{self, Image},
    sound,
    surface::Surface,
    win,
};
use eframe::egui::{self, Align2, Color32, RichText, Sense, Stroke};

const TABS: [(&str, &str, Tab); 3] = [
    ("Look", "\u{E790}", Tab::Look),
    ("Alerts", "\u{EA8F}", Tab::Alerts),
    ("Detection", "\u{E7B3}", Tab::Detection),
];

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

impl Ui {
    pub(super) fn skills_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, from: Source) {
        let p = self.pal;
        let mine = |t: &Tracker| t.source() == from;
        if !self.profile.trackers.iter().any(mine) {
            return match from {
                Source::Slot => first_steps(ui, &p),
                Source::BuffWindow => self.buff_chooser(ui, ctx),
                Source::Boss => self.boss_chooser(ui, ctx),
            };
        }
        let full = ui.available_rect_before_wrap();
        // The list gives up some width in a small window.
        let list_w = (full.width() * 0.3).clamp(150.0, 206.0);
        let list = egui::Rect::from_min_size(full.min, egui::vec2(list_w, full.height() - 44.0));
        let below = egui::Rect::from_min_size(list.left_bottom() + egui::vec2(0.0, 4.0), egui::vec2(list_w - 8.0, 34.0));
        let detail = egui::Rect::from_min_max(egui::pos2(list.right() + 16.0, full.top()), full.max);
        if from != Source::Slot {
            self.choose_button(ui, below, if from == Source::Boss { "Choose debuffs" } else { "Choose buffs" });
            self.list(&mut ui.new_child(egui::UiBuilder::new().max_rect(list)), ctx, from);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(detail));
            let picked = self.profile.trackers.iter().position(|t| Some(t.id) == self.sel && mine(t));
            match picked {
                Some(i) if !self.choosing => {
                    let mut t = self.profile.trackers[i].clone();
                    self.detail(&mut ui, ctx, &mut t);
                    if let Some(slot) = self.profile.trackers.iter_mut().find(|x| x.id == t.id) {
                        *slot = t;
                    }
                }
                _ if from == Source::Boss => self.boss_chooser(&mut ui, ctx),
                _ => self.buff_chooser(&mut ui, ctx),
            }
            return;
        }
        let find = ui.new_child(egui::UiBuilder::new().max_rect(below)).add_sized(
            below.size(),
            egui::Button::new(RichText::new("Find moved slots").size(13.0))
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0_f32, p.line_strong))
                .rounding(7.0_f32),
        );
        let tip = "Use this after moving a skill bar in the game. It searches the game for your skills' pictures; they must be visible and ready.";
        if find.on_hover_text(tip).clicked() {
            self.engine(cmd::FIND, 0);
        }
        self.list(&mut ui.new_child(egui::UiBuilder::new().max_rect(list)), ctx, from);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(detail));
        // Work on a copy, so the page can also use the rest of the state.
        let Some(i) = self.profile.trackers.iter().position(|t| Some(t.id) == self.sel && mine(t)) else { return };
        let mut t = self.profile.trackers[i].clone();
        self.detail(&mut ui, ctx, &mut t);
        if let Some(slot) = self.profile.trackers.iter_mut().find(|x| x.id == t.id) {
            *slot = t;
        }
    }

    fn list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, from: Source) {
        let p = self.pal;
        let mut swap = None;
        egui::ScrollArea::vertical().id_salt("list").auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 8.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let shown: Vec<usize> = (0..self.profile.trackers.len()).filter(|&i| self.profile.trackers[i].source() == from).collect();
            let n = shown.len();
            for (k, &i) in shown.iter().enumerate() {
                let t = self.profile.trackers[i].clone();
                let sel = self.sel == Some(t.id);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::click());
                let painter = ui.painter();
                if sel {
                    painter.rect(r, 8.0_f32, mix(p.accent_soft, p.bg, 0.25), Stroke::new(1.0_f32, p.accent_muted));
                } else if resp.hovered() {
                    painter.rect_filled(r, 8.0_f32, p.surface_hover);
                }
                let pic = egui::Rect::from_min_size(r.min + egui::vec2(7.0, 7.0), egui::vec2(32.0, 32.0));
                let dull = if t.enabled { Color32::WHITE } else { Color32::from_gray(90) };
                if let Some(tex) = self.thumb(ctx, &t) {
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    ui.painter().image(tex.id(), pic, uv, dull);
                } else {
                    ui.painter().rect_filled(pic, 4.0_f32, p.elevated);
                }
                let col = if t.enabled { p.text } else { p.muted };
                let clip = ui.painter().with_clip_rect(r.shrink2(egui::vec2(22.0, 0.0)).translate(egui::vec2(-2.0, 0.0)));
                let pos = egui::pos2(pic.right() + 10.0, r.center().y);
                clip.text(pos, Align2::LEFT_CENTER, &t.name, theme::regular(14.0), col);
                // Order matters in groups, so it can be changed here.
                if sel {
                    for (up, dy, glyph) in [(true, -9.0, "\u{E70E}"), (false, 9.0, "\u{E70D}")] {
                        let c = egui::pos2(r.right() - 13.0, r.center().y + dy);
                        let hit = egui::Rect::from_center_size(c, egui::vec2(18.0, 17.0));
                        let b = ui.interact(hit, ui.id().with(("move", up)), Sense::click());
                        let c2 = if b.hovered() { p.text } else { p.muted };
                        ui.painter().text(c, Align2::CENTER_CENTER, glyph, theme::icon(9.0), c2);
                        if b.clicked() {
                            swap = if up { k.checked_sub(1) } else { Some(k + 1).filter(|j| *j < n) }.map(|j| (i, shown[j]));
                        }
                    }
                }
                if resp.clicked() {
                    self.sel = Some(t.id);
                    self.choosing = false;
                    self.confirm_delete = false;
                }
            }
        });
        if let Some((a, b)) = swap {
            self.profile.trackers.swap(a, b);
        }
    }

    fn detail(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker) {
        let p = self.pal;
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            let name = egui::TextEdit::singleline(&mut t.name).font(theme::semi(16.0)).margin(egui::vec2(10.0, 6.0));
            let name_w = (ui.available_width() - 70.0 - 100.0).clamp(110.0, 260.0);
            ui.add_sized([name_w, 32.0], name);
            ui.add_space(6.0);
            theme::toggle(ui, &mut t.enabled, "On");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                let text = if self.confirm_delete { "Click to delete" } else { "Delete" };
                if button(ui, &p, text).clicked() {
                    if self.confirm_delete {
                        self.confirm_delete = false;
                        self.engine(cmd::DELETE, t.id);
                    } else {
                        self.confirm_delete = true;
                    }
                }
            });
        });
        ui.add_space(4.0);
        if let Some(tab) = tabs(ui, &p, self.tab, &TABS) {
            self.tab = tab;
        }
        ui.add_space(12.0);
        egui::ScrollArea::vertical().id_salt(format!("{:?}", self.tab)).auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            match self.tab {
                Tab::Look => self.look_tab(ui, ctx, t),
                Tab::Alerts => self.alerts_tab(ui, t),
                Tab::Detection => self.detection_tab(ui, ctx, t),
            }
            ui.add_space(8.0);
        });
    }

    // ---------- look ----------

    fn look_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker) {
        let p = self.pal;
        let (active, inactive) = words(t.kind);
        card(ui, &p, "\u{E7B3}", "Style", |ui| {
            self.preview(ui, ctx, t);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for (name, tip, content, sweep, text, show) in STYLES {
                    let d = &mut t.display;
                    let on = (d.content, d.sweep, d.text, d.show) == (content, sweep, text, show);
                    let hit = chip_response(ui, &p, name, on);
                    if hit.clicked() {
                        (d.content, d.sweep, d.text, d.show) = (content, sweep, text, show);
                    }
                    hit.on_hover_text(tip);
                }
            });
            hint(ui, &p, "Pick a style, then change anything below. The preview plays a pretend cooldown.");
        });
        card(ui, &p, "\u{E790}", "Icon", |ui| {
            let d = &mut t.display;
            field(ui, &p, "When to show", |ui| {
                let opts = [(Show::Always, "Always"), (Show::Active, active), (Show::Inactive, inactive)];
                theme::segmented(ui, &p, &mut d.show, &opts, 104.0);
            });
            field(ui, &p, "Picture", |ui| {
                let opts = [(Content::Icon, "Clean icon"), (Content::Mirror, "Live slot")];
                theme::segmented(ui, &p, &mut d.content, &opts, 104.0);
            });
            explain(ui, &p, "Clean icon: the skill's picture, with our countdown drawn on it. Live slot: an exact copy of the slot, with the game's own darkening and number.");
            ui.horizontal(|ui| {
                if button(ui, &p, "Show another slot's picture").on_hover_text("For a buff, pick its skill on your skill bar: the tiny buff icon is still what is watched.").clicked() {
                    self.engine(cmd::SHOW_PICTURE, t.id);
                }
                if !d.picture.is_empty() && button(ui, &p, "Use its own").clicked() {
                    d.picture.clear();
                }
            });
            field(ui, &p, "Size", |ui| slider(ui, &p, &mut d.scale, 0.5..=6.0, 0.05, |v| format!("{v:.2}x")));
            field(ui, &p, "Opacity", |ui| slider(ui, &p, &mut d.opacity, 0.1..=1.0, 0.01, percent));
            theme::check(ui, &mut d.name, "Show the skill's name under the icon");
            field(ui, &p, "Group", |ui| group_choice(ui, &mut d.group, &self.profile.groups));
            explain(ui, &p, "Groups are set up on the Layout page.");
        });
        card(ui, &p, "\u{E916}", &format!("While {}", active.to_lowercase()), |ui| {
            if !t.timed() {
                hint(ui, &p, "There is no countdown for this one yet. Choose one under Detection > Time left.");
            }
            let d = &mut t.display;
            field(ui, &p, "Timer", |ui| {
                let opts = [(Sweep::Radial, "Radial"), (Sweep::Bar, "Bar"), (Sweep::None, "None")];
                theme::segmented(ui, &p, &mut d.sweep, &opts, 84.0);
            });
            explain(ui, &p, "Radial: a shade that clears like a clock hand. Bar: a bar that runs out along the bottom.");
            theme::check(ui, &mut d.text, "Show the seconds left");
            if d.text {
                field(ui, &p, "Number size", |ui| slider(ui, &p, &mut d.text_size, 0.2..=1.0, 0.01, percent));
                field(ui, &p, "Tenths below", |ui| {
                    let show = |v: f32| if v == 0.0 { "Never".into() } else { format!("{v:.0} s") };
                    slider(ui, &p, &mut d.tenths_below, 0.0..=10.0, 1.0, show)
                });
                explain(ui, &p, "Shows 2.4 instead of 3 near the end. Never counts like the game does.");
                field(ui, &p, "Colour", |ui| color(ui, &mut d.text_color));
                field(ui, &p, "Font", |ui| {
                    ui.add_sized([190.0, 28.0], egui::TextEdit::singleline(&mut d.font).margin(egui::vec2(8.0, 5.0)));
                });
                if d.content == Content::Mirror {
                    explain(ui, &p, "With Live slot you will see two numbers: the game's and this one.");
                }
            }
            field(ui, &p, "Darken", |ui| slider(ui, &p, &mut d.dim, 0.0..=0.9, 0.01, percent));
            theme::check(ui, &mut d.grey, "Turn the icon grey");
            let mut pulse = d.pulse_s > 0.0;
            if theme::check(ui, &mut pulse, "Pulse shortly before it ends").clicked() {
                d.pulse_s = if pulse { 3.0 } else { 0.0 };
            }
            if pulse {
                field(ui, &p, "For the last", |ui| slider(ui, &p, &mut d.pulse_s, 0.5..=15.0, 0.5, |v| format!("{v} s")));
            }
        });
        card(ui, &p, "\u{E73E}", &format!("When {}", inactive.to_lowercase()), |ui| {
            let d = &mut t.display;
            ui.horizontal(|ui| {
                theme::check(ui, &mut d.border, "Coloured border");
                ui.add_space(10.0);
                color(ui, &mut d.border_color);
            });
            if d.border {
                field(ui, &p, "Show it for", |ui| {
                    let text = |v: f32| if v == 0.0 { "Always".into() } else { format!("{v:.0} s") };
                    slider(ui, &p, &mut d.border_s, 0.0..=30.0, 1.0, text)
                });
                explain(ui, &p, "Counted from the moment the skill becomes ready. All the way left keeps it on.");
            }
            let mut flash = d.flash_ms > 0;
            if theme::check(ui, &mut flash, "Flash once").clicked() {
                d.flash_ms = if flash { 700 } else { 0 };
            }
            ui.horizontal(|ui| {
                theme::check(ui, &mut d.missing_flash, "Keep flashing");
                ui.add_space(10.0);
                color(ui, &mut d.missing_color);
            });
            explain(ui, &p, "Flashes in this colour for as long as it stays like this. With When to show on the last choice, you get a flashing reminder only while a buff is missing.");
            theme::check(ui, &mut d.warn_flash, "Also flash from the early warning on");
            let when = if t.alert.before_s > 0.0 { format!("{:.0} seconds before it runs out (Alerts)", t.alert.before_s) } else { "once an early warning is set under Alerts".into() };
            explain(ui, &p, &format!("Shows and flashes in this colour from {when}, also when it would otherwise be hidden."));
        });
        if self.profile.trackers.len() > 1 && button(ui, &p, "Use this look for all skills").clicked() {
            for o in self.profile.trackers.iter_mut().filter(|o| o.id != t.id) {
                let keep = (o.display.x, o.display.y, o.display.group);
                o.display = t.display.clone();
                (o.display.x, o.display.y, o.display.group) = keep;
            }
            self.say("Copied to all skills.".into(), false);
        }
    }

    /// Plays a pretend 6-second cooldown with the real drawing code.
    fn preview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &Tracker) {
        const ACTIVE: f32 = 6.0;
        const IDLE: f32 = 2.5;
        let p = self.pal;
        let (pw, ph) = t.shown_size();
        let Some(px) = t.shown_picture() else {
            return hint(ui, &p, "The skill's picture is taken by itself the next time it is ready.");
        };
        let now = if self.shots.is_some() { 2.2 } else { self.started.elapsed().as_secs_f32() % (ACTIVE + IDLE) };
        let active = now < ACTIVE;
        let left = (active && t.timed()).then_some(ACTIVE - now);
        let flash_s = t.display.flash_ms as f32 / 1000.0;
        let phase = Phase {
            active,
            known: true,
            remaining: left,
            progress: left.map(|l| l / ACTIVE),
            flash: if active || flash_s == 0.0 { 0.0 } else { (1.0 - (now - ACTIVE) / flash_s).max(0.0) },
            ended_for: (!active).then_some(now - ACTIVE),
            blink: 0.0,
            alarm: false,
            like_game: t.by_number(),
        };
        let warning = t.display.warn_flash && left.is_some_and(|l| l <= t.alert.before_s) && ACTIVE > t.alert.before_s;
        let alarm = (t.display.missing_flash && !active) || warning;
        let phase = Phase { alarm, blink: if alarm { crate::item::blink(std::time::Instant::now()) } else { 0.0 }, ..phase };
        let (mut look, text, zoom) = style(&t.display, &phase);
        let biggest = 130.0 / pw.max(ph) as f32;
        look.scale = look.scale.min(biggest) * zoom;
        let (w, h) = render::size(pw, ph, &look);
        let (iw, ih) = render::icon_size(pw, ph, look.scale);
        let text = (!text.is_empty()).then(|| text_image(&text, &t.display.font, t.display.text_size, iw, ih));
        // A mirrored slot would show the game's own darkening.
        let px: Vec<u8> = if active && t.display.content == Content::Mirror {
            px.chunks_exact(4).flat_map(|c| [c[0] / 3, c[1] / 3, c[2] / 3, 255]).collect()
        } else {
            px
        };
        let mut out = vec![0; (w * h * 4) as usize];
        render::draw(&px, pw, ph, &look, text.as_ref().map(|t| t.bytes()), None, &mut out);
        let shown = match t.display.show {
            Show::Always => true,
            Show::Active => active || phase.flash > 0.0,
            Show::Inactive => !active,
        };
        let tex = self.texture(ctx, "preview", &out, w, h, true);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), Sense::hover());
        ui.painter().rect(r, 8.0_f32, p.inset, Stroke::new(1.0_f32, p.line));
        if shown {
            let ppp = ctx.pixels_per_point();
            let size = egui::vec2(w as f32, h as f32) / ppp;
            let min = ((r.center() - size / 2.0) * ppp).round() / ppp;
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex.id(), egui::Rect::from_min_size(min, size), uv, Color32::WHITE);
        }
        let (on, off) = words(t.kind);
        let at = r.left_bottom() + egui::vec2(12.0, -10.0);
        ui.painter().text(at, Align2::LEFT_BOTTOM, if active { on } else { off }, theme::regular(12.0), p.muted);
        ctx.request_repaint_after(std::time::Duration::from_millis(40));
    }

    // ---------- alerts ----------

    fn alerts_tab(&mut self, ui: &mut egui::Ui, t: &mut Tracker) {
        let p = self.pal;
        let (_, inactive) = words(t.kind);
        let timed = t.timed();
        let buff = t.kind == Kind::Buff;
        if buff {
            self.buff_warning(ui, t);
        }
        let (name, a) = (t.name.clone(), &mut t.alert);
        let mut failed = false;
        let end = if buff { "When it runs out".to_string() } else { format!("When {}", inactive.to_lowercase()) };
        card(ui, &p, "\u{E73E}", &end, |ui| {
            theme::check(ui, &mut a.end_sound, "Play the sound");
            theme::check(ui, &mut a.end_speak, "Say its name");
            field(ui, &p, "Ignore if under", |ui| {
                slider(ui, &p, &mut a.min_active_s, 0.0..=30.0, 0.5, |v| if v == 0.0 { "Off".into() } else { format!("{v} s") })
            });
            explain(ui, &p, if buff { "No alert if it ran for less than this." } else { "No alert for cooldowns shorter than this." });
        });
        card(ui, &p, "\u{E8BD}", &format!("Keep reminding me while {}", inactive.to_lowercase()), |ui| {
            let mut on = a.repeat_s > 0.0;
            if theme::check(ui, &mut on, "Say it again and again").clicked() {
                a.repeat_s = if on { 10.0 } else { 0.0 };
            }
            if on {
                field(ui, &p, "Every", |ui| slider(ui, &p, &mut a.repeat_s, 2.0..=120.0, 1.0, |v| format!("{v} s")));
                explain(ui, &p, "Says the words set under Sound below. Stops while the overlays are hidden or paused.");
            }
        });
        if !buff { card(ui, &p, "\u{E823}", "Early warning", |ui| {
            let mut on = a.before_s > 0.0;
            if theme::check(ui, &mut on, "Warn me before it ends").clicked() {
                a.before_s = if on { 3.0 } else { 0.0 };
            }
            if on {
                field(ui, &p, "Seconds before", |ui| slider(ui, &p, &mut a.before_s, 0.5..=30.0, 0.5, |v| format!("{v} s")));
                theme::check(ui, &mut a.before_sound, "Play the sound");
                theme::check(ui, &mut a.before_speak, "Say the skill's name");
                if !timed {
                    hint(ui, &p, "There is no countdown for this one yet. Choose one under Detection > Time left.");
                }
            }
        }); }
        card(ui, &p, "\u{E767}", "Sound", |ui| {
            field(ui, &p, "Spoken as", |ui| {
                ui.add_sized([190.0, 28.0], egui::TextEdit::singleline(&mut a.repeat_text).hint_text(name.as_str()).margin(egui::vec2(8.0, 5.0)));
            });
            explain(ui, &p, "What the voice says for this one. Left empty, it says the name.");
            field(ui, &p, "Sound", |ui| {
                let label = sound::BUILT_IN.iter().find(|b| b.0 == a.sound).map(|b| b.1.to_string());
                let file = || a.sound.rsplit(['\\', '/']).next().unwrap_or_default().to_string();
                egui::ComboBox::from_id_salt("sound").width(190.0).selected_text(label.unwrap_or_else(file)).show_ui(ui, |ui| {
                    for (v, l) in sound::BUILT_IN {
                        ui.selectable_value(&mut a.sound, v.to_string(), l);
                    }
                    if ui.selectable_label(false, "Choose a .wav file...").clicked() {
                        if let Some(f) = win::file_dialog(false, ("Wave sound", "wav"), "") {
                            a.sound = f.display().to_string();
                        }
                    }
                });
            });
            field(ui, &p, "Volume", |ui| slider(ui, &p, &mut a.volume, 0.0..=1.0, 0.01, percent));
            ui.horizontal(|ui| {
                if button(ui, &p, "Test sound").clicked() {
                    failed = !sound::play(&a.sound, a.volume);
                }
                if button(ui, &p, "Test voice").clicked() {
                    let words = if a.repeat_text.trim().is_empty() { name.clone() } else { a.repeat_text.clone() };
                    failed = !sound::speak(&words, a.volume);
                }
            });
        });
        if failed {
            self.say("That could not be played.".into(), true);
        }
    }

    /// Buffs: the warning before it runs out, with how long it lasts right there.
    fn buff_warning(&mut self, ui: &mut egui::Ui, t: &mut Tracker) {
        let p = self.pal;
        let learned = self.learned.get(&t.id).copied();
        let mins = |v: f32| if v >= 60.0 { format!("{}:{:02}", v as u32 / 60, v as u32 % 60) } else { format!("{v:.0} s") };
        card(ui, &p, "\u{E823}", "Before it runs out", |ui| {
            let a = &mut t.alert;
            let mut on = a.before_s > 0.0;
            if theme::check(ui, &mut on, "Warn me when it is about to run out").clicked() {
                a.before_s = if on { 10.0 } else { 0.0 };
                (a.before_sound, a.before_speak) = (true, true);
            }
            if on {
                field(ui, &p, "Seconds left", |ui| slider(ui, &p, &mut a.before_s, 1.0..=120.0, 1.0, |v| format!("{v} s")));
                theme::check(ui, &mut a.before_sound, "Play the sound");
                theme::check(ui, &mut a.before_speak, "Say its name and the seconds left");
            }
            if t.boss {
                return explain(ui, &p, "The seconds are read from under its icon. The game shows them in the last minute.");
            }
            field(ui, &p, "It lasts", |ui| {
                if t.time == TimeSource::Off {
                    t.time = TimeSource::Learned;
                }
                let opts = [(TimeSource::Learned, "Learn it"), (TimeSource::Fixed, "I'll set it")];
                theme::segmented(ui, &p, &mut t.time, &opts, 104.0);
            });
            if t.time == TimeSource::Fixed {
                field(ui, &p, "Duration", |ui| slider(ui, &p, &mut t.fixed_s, 5.0..=1800.0, 5.0, mins));
                explain(ui, &p, "From the buff's tooltip in the game, e.g. Berserker's Fury lasts 300 s.");
            } else {
                let text = match learned {
                    Some(v) => format!("Last time it lasted {}.", mins(v)),
                    None => "Not known yet: it is measured the first time the buff runs from start to end.".into(),
                };
                explain(ui, &p, &text);
            }
        });
    }

    // ---------- detection ----------

    fn detection_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker) {
        let p = self.pal;
        if t.boss {
            return self.boss_detection(ui, ctx, t);
        }
        let m = MARGIN;
        let area = Rect { x: t.region.x - m, y: t.region.y - m, w: t.region.w + m * 2, h: t.region.h + m * 2 };
        self.watch(ctx, t.id, area);
        let wide: Vec<u8> = self.live.as_ref().map(|l| l.grab.bytes().to_vec()).unwrap_or_default();
        let number = self.reader.read_once(&wide, area.w, area.h);
        let now: Vec<u8> = (m..area.h - m)
            .flat_map(|y| wide[((y * area.w + m) * 4) as usize..((y * area.w + area.w - m) * 4) as usize].to_vec())
            .collect();
        self.slot_card(ui, ctx, t, &wide, area, number, &now);

        if t.kind == Kind::Cooldown {
            card(ui, &p, "\u{E9D9}", "How a cooldown is noticed", |ui| {
                let opts = [(Watch::Number, "By its number"), (Watch::Picture, "By its picture")];
                theme::segmented(ui, &p, &mut t.watch, &opts, 124.0);
                explain(ui, &p, match t.watch {
                    Watch::Number => "Recommended. Reads the seconds the game writes on the slot, however dark or bright the icon is. Nothing to tune.",
                    Watch::Picture => "For slots without a number. Compares the slot with its picture when ready.",
                });
            });
        }
        if t.kind == Kind::Buff {
            self.ended_card(ui, ctx, t);
        }
        if !t.by_number() {
            self.compare_card(ui, ctx, t, &now);
            card(ui, &p, "\u{E916}", "Time left", |ui| {
                let opts = [(TimeSource::Learned, "Measured"), (TimeSource::Fixed, "Fixed"), (TimeSource::Off, "Off")];
                theme::segmented(ui, &p, &mut t.time, &opts, 92.0);
                match t.time {
                    TimeSource::Learned => explain(ui, &p, "Uses how long it took last time. Works after it ran through once."),
                    TimeSource::Fixed => {
                        field(ui, &p, "Lasts", |ui| {
                            let v = egui::DragValue::new(&mut t.fixed_s).range(0.5..=3600.0).speed(0.1);
                            ui.add(v.suffix(" s").max_decimals(1));
                        });
                    }
                    TimeSource::Off => explain(ui, &p, "No timer, number or early warning."),
                }
            });
        }
        card(ui, &p, "\u{E710}", "Add the rest of the bar", |ui| {
            hint(ui, &p, "Click the button, then click the last skill of the same row or column in the game. All skills between this one and that one are added with the same look. Empty slots are skipped.");
            if button(ui, &p, "Pick the last skill").clicked() {
                self.engine(cmd::MAP_BAR, t.id);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn slot_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &mut Tracker,
        wide: &[u8],
        area: Rect,
        number: Option<f32>,
        now: &[u8],
    ) {
        let p = self.pal;
        let old = t.region;
        card(ui, &p, "\u{E7A8}", "The slot being watched", |ui| {
            ui.horizontal_top(|ui| {
                let f = 180.0 / area.w.max(area.h) as f32;
                let size = egui::vec2(area.w as f32 * f, area.h as f32 * f);
                let tex = self.texture(ctx, "slot", wide, area.w, area.h, false);
                let img = ui.add(egui::Image::new((tex.id(), size)).rounding(4.0_f32));
                let inner = img.rect.shrink(MARGIN as f32 * f);
                ui.painter().rect_stroke(inner.expand(1.0), 0.0_f32, Stroke::new(2.0_f32, p.accent));
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    let r = &mut t.region;
                    for (label, v, range) in [
                        ("Left", &mut r.x, -8000..=16000),
                        ("Top", &mut r.y, -8000..=16000),
                        ("Width", &mut r.w, 8..=400),
                        ("Height", &mut r.h, 8..=400),
                    ] {
                        ui.horizontal(|ui| {
                            column_label(ui, &p, label, 52.0);
                            stepper(ui, &p, v, range);
                        });
                    }
                });
            });
            explain(ui, &p, "The gold frame should sit exactly around the icon, inside its black edge. Adjust it pixel by pixel, or let it snap. This window doesn't show up in screenshots while this tab is open.");
            ui.horizontal(|ui| {
                if button(ui, &p, "Snap to the slot").clicked() {
                    match self.snap(t.region) {
                        Some(r) => t.region = r,
                        None => self.say("No slot edge found here. Move the frame closer, or pick the slot again.".into(), true),
                    }
                }
                if button(ui, &p, "Pick again in the game").clicked() {
                    self.engine(cmd::REPICK, t.id);
                }
                let tip = "The clean picture used for the icon. Do this while the skill is ready.";
                if button(ui, &p, "New picture").on_hover_text(tip).clicked() {
                    self.engine(cmd::BASELINE, t.id);
                }
            });
            if t.by_number() {
                let (col, text) = match number {
                    Some(v) => (p.accent, format!("On cooldown, reads {v}")),
                    None => (p.ready, "No countdown number on the slot".to_string()),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25CF}").size(12.0).color(col));
                    ui.label(RichText::new(text).font(theme::semi(14.5)));
                });
            }
        });
        if t.region != old {
            // The picture must match the new frame. While cooling it is taken later.
            let same_size = (t.region.w, t.region.h) == (old.w, old.h);
            let (dx, dy) = (t.region.x - old.x, t.region.y - old.y);
            let near = same_size && dx.abs() <= MARGIN && dy.abs() <= MARGIN;
            t.baseline = if near && number.is_none() && !now.is_empty() {
                let (x0, y0) = (MARGIN + dx, MARGIN + dy);
                let px: Vec<u8> = (y0..y0 + old.h)
                    .flat_map(|y| {
                        let at = ((y * area.w + x0) * 4) as usize;
                        wide[at..at + (old.w * 4) as usize].to_vec()
                    })
                    .collect();
                encode_rgb(&px)
            } else {
                String::new()
            };
            t.mask.clear();
        }
    }

    /// The slot frame nearest to an area, looked up on the screen.
    fn snap(&self, r: Rect) -> Option<Rect> {
        const AROUND: i32 = 110;
        let o = self.offset();
        let (w, h) = (r.w + AROUND * 2, r.h + AROUND * 2);
        let mut s = Surface::new(w, h);
        if !s.grab(r.x + o.0 - AROUND, r.y + o.1 - AROUND) {
            return None;
        }
        let img = Image { px: s.bytes(), w, h };
        let found = slots::snap(img, AROUND + r.w / 2, AROUND + r.h / 2)?;
        Some(Rect { x: r.x - AROUND + found.x, y: r.y - AROUND + found.y, ..found })
    }

    fn ended_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker) {
        let p = self.pal;
        card(ui, &p, "\u{E823}", "How it looks once it ran out", |ui| {
            let r = t.region;
            let pictures = [("Running", decode_rgb(&t.baseline, r)), ("Ran out", decode_rgb(&t.ended_picture, r))];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let f = 64.0 / r.w.max(r.h) as f32;
                for (k, (label, px)) in pictures.iter().enumerate() {
                    ui.vertical(|ui| {
                        let size = egui::vec2(r.w as f32 * f, r.h as f32 * f);
                        match px {
                            Some(px) => {
                                let tex = self.texture(ctx, &format!("look{k}"), px, r.w, r.h, false);
                                ui.add(egui::Image::new((tex.id(), size)).rounding(4.0_f32));
                            }
                            None => {
                                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                ui.painter().rect_stroke(rect, 4.0_f32, Stroke::new(1.0_f32, p.line_strong));
                            }
                        }
                        ui.label(RichText::new(*label).size(12.0).color(p.secondary));
                    });
                }
            });
            hint(ui, &p, if t.ended_picture.is_empty() {
                "Learned by itself the first time the buff runs out. Until then, it waits 3 seconds before calling a buff gone, because icons blink before they run out."
            } else {
                "A window lying over the list, or the icon blinking, looks like neither picture and changes nothing."
            });
            ui.horizontal(|ui| {
                if button(ui, &p, "Take it now").on_hover_text("Do this while the buff is not running.").clicked() {
                    self.engine(cmd::ENDED_LOOK, t.id);
                }
                if !t.ended_picture.is_empty() && button(ui, &p, "Forget it").clicked() {
                    t.ended_picture.clear();
                }
            });
        });
    }

    fn compare_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker, now: &[u8]) {
        let p = self.pal;
        let (w, h) = (t.region.w, t.region.h);
        let n = (w * h) as usize;
        let base = decode_rgb(&t.baseline, t.region);
        let mut mask = decode_bytes(&t.mask, n).unwrap_or_else(|| vec![0; n]);
        card(ui, &p, "\u{E7B3}", "Compare pictures", |ui| {
            let Some(base) = &base else {
                return hint(ui, &p, "There is no picture yet. Click New picture above while the skill is ready, or the buff is showing.");
            };
            if now.len() < n * 4 {
                return;
            }
            // Red = counts as changed, blue = ignored.
            let mut marked = now.to_vec();
            for (i, px) in marked.chunks_exact_mut(4).enumerate() {
                if mask[i] != 0 {
                    let blue = [200, px[1] / 2, px[2] / 3];
                    px[..3].copy_from_slice(&blue);
                } else if pixel_changed(&now[i * 4..], &base[i * 4..], t.detect.pixel_tolerance) {
                    px[..3].copy_from_slice(&[40, 40, 220]);
                }
            }
            let gap = 14.0;
            let side = ((ui.available_width() - gap * 2.0) / 3.0).min(130.0);
            let f = side / w.max(h) as f32;
            let size = egui::vec2(w as f32 * f, h as f32 * f);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let pictures = [("Saved picture", base.as_slice()), ("Now", now), ("Changed (paint here)", &marked)];
                for (k, (label, px)) in pictures.iter().enumerate() {
                    let tex = self.texture(ctx, &format!("cmp{k}"), px, w, h, false);
                    ui.vertical(|ui| {
                        let sense = if k == 2 { Sense::click_and_drag() } else { Sense::hover() };
                        let img = ui.add(egui::Image::new((tex.id(), size)).rounding(4.0_f32).sense(sense));
                        ui.label(RichText::new(*label).size(12.0).color(p.secondary));
                        if k < 2 {
                            return;
                        }
                        let (paint, erase) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
                        let Some(pos) = img.hover_pos().filter(|_| paint || erase) else { return };
                        let c = (pos - img.rect.min) / f;
                        let reach = self.brush / 2.0;
                        for y in 0..h {
                            for x in 0..w {
                                let (dx, dy) = (x as f32 + 0.5 - c.x, y as f32 + 0.5 - c.y);
                                if dx.abs() <= reach && dy.abs() <= reach {
                                    mask[(y * w + x) as usize] = paint as u8;
                                }
                            }
                        }
                        t.mask = if mask.iter().any(|m| *m != 0) { encode_bytes(&mask) } else { String::new() };
                    });
                }
            });
            let diff = diff_percent(now, base, Some(&mask), t.detect.pixel_tolerance);
            let (on, off) = words(t.kind);
            let (text, col) = match classify(diff, &t.detect) {
                Some(s) if s == t.kind.active() => (on, p.accent),
                Some(_) => (off, p.ready),
                None => ("Covered, ignored", p.muted),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("\u{25CF}").size(12.0).color(col));
                ui.label(RichText::new(format!("{text}, {diff:.0}% changed")).font(theme::semi(14.5)));
            });
            let d = &mut t.detect;
            let pc = |v: f32| format!("{v:.0}%");
            field(ui, &p, "Changed above", |ui| slider(ui, &p, &mut d.min_percent, 1.0..=90.0, 1.0, pc));
            explain(ui, &p, "Watch the percentage while ready and while not. Set this between the two.");
            egui::CollapsingHeader::new("More").id_salt("more").show(ui, |ui| {
                field(ui, &p, "Brush", |ui| {
                    slider(ui, &p, &mut self.brush, 1.0..=15.0, 1.0, |v| format!("{v:.0} px"));
                    if button(ui, &p, "Clear paint").clicked() {
                        t.mask.clear();
                    }
                });
                explain(ui, &p, "Paint over parts that move on their own, such as a glow, to ignore them. Right button erases.");
                let low = d.min_percent + 5.0;
                d.max_percent = d.max_percent.max(low);
                field(ui, &p, "Covered above", |ui| {
                    slider(ui, &p, &mut d.max_percent, low..=100.0, 1.0, |v| if v >= 100.0 { "Off".into() } else { pc(v) })
                });
                explain(ui, &p, "Above this, something is lying over the slot and nothing is decided.");
                let mut tol = d.pixel_tolerance as f32;
                field(ui, &p, "Tolerance", |ui| slider(ui, &p, &mut tol, 5.0..=120.0, 1.0, |v| format!("{v:.0}")));
                d.pixel_tolerance = tol as u8;
                explain(ui, &p, "How different a pixel's colour must be to count as changed.");
                let mut n = d.confirm_scans as f32;
                field(ui, &p, "Confirm with", |ui| slider(ui, &p, &mut n, 1.0..=10.0, 1.0, |v| format!("{v:.0} scans")));
                d.confirm_scans = n as u32;
            });
        });
    }
}

type Style = (&'static str, &'static str, Content, Sweep, bool, Show);
const STYLES: [Style; 5] = [
    ("Radial + number", "Clean icon with a clock-like shade and the seconds left", Content::Icon, Sweep::Radial, true, Show::Always),
    ("Bar + number", "Clean icon with a bar that runs out", Content::Icon, Sweep::Bar, true, Show::Always),
    ("Number only", "Clean icon with the seconds left", Content::Icon, Sweep::None, true, Show::Always),
    ("Only on cooldown", "Like Radial + number, but hidden while the skill is ready", Content::Icon, Sweep::Radial, true, Show::Active),
    ("Live copy", "Exactly what the game shows on the slot", Content::Mirror, Sweep::None, false, Show::Always),
];

/// Names for the active and inactive phase.
fn words(k: Kind) -> (&'static str, &'static str) {
    match k {
        Kind::Cooldown => ("On cooldown", "Ready"),
        Kind::Buff => ("Running", "Missing"),
    }
}

fn first_steps(ui: &mut egui::Ui, p: &Pal) {
    ui.set_width(ui.available_width() - 14.0);
    card(ui, p, "\u{E945}", "Add your first skill", |ui| {
        for (n, s) in [
            "Run Mabinogi in borderless or windowed mode.",
            "With the skill ready, click \"Add a skill\" below or press Ctrl+Alt+N in game.",
            "Click the skill's slot. Drag a box instead if the slot is an unusual size.",
            "Drag the new overlay where you want it, scroll on it to resize, then press Ctrl+Alt+L to lock.",
        ]
        .iter()
        .enumerate()
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", n + 1)).font(theme::semi(15.0)).color(p.accent_deep));
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(*s).size(13.5)).wrap());
            });
        }
    });
}
