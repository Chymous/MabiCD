//! The Boss debuffs page: a picture of the boss's health bar, and its debuffs to click.
use super::{
    buffs::{cut, read_shot, Shot},
    theme,
    widgets::*,
    Ui,
};
use crate::{boss, detect::diff_percent, engine::cmd, model::*, slots::Image};
use eframe::egui::{self, Color32, RichText, Sense, Stroke};

/// The last picture of the boss's bar, and the icons found in it.
pub struct BossShot {
    shot: Shot,
    icons: Vec<Rect>,
}

pub fn load(store: &Store) -> Option<BossShot> {
    let shot = read_shot(&store.boss_path())?;
    let img = Image { px: &shot.px, w: shot.at.w, h: shot.at.h };
    let bar = boss::find_bar(&img);
    let icons = bar.map(|b| boss::icons(&img, b)).unwrap_or_default();
    Some(BossShot { shot, icons })
}

impl Ui {
    pub(super) fn boss_stamp_changed(&self) -> bool {
        let now = std::fs::metadata(self.store.boss_path()).and_then(|m| m.modified()).ok();
        now != self.boss_shot.as_ref().and_then(|s| s.shot.stamp)
    }

    pub(super) fn boss_chooser(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.pal;
        egui::ScrollArea::vertical().id_salt("boss").auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            card(ui, &p, "\u{E7C4}", "The boss's health bar", |ui| {
                explain(ui, &p, "1. Fight a boss with some debuffs on it.");
                explain(ui, &p, "2. Click the button, then drag a box around its whole health bar and the icons above it. Leave room if the bar moves around on your screen.");
                explain(ui, &p, "3. Click the debuffs to track below.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let known = self.boss_shot.is_some();
                    if button(ui, &p, if known { "Select it again" } else { "Select the boss bar" }).clicked() {
                        self.engine(cmd::BOSS_BAR, 0);
                    }
                    let tip = "Takes a new picture of the same place, to add debuffs that weren't on the boss before.";
                    if known && button(ui, &p, "Look again").on_hover_text(tip).clicked() {
                        self.engine(cmd::BOSS_BAR, 1);
                    }
                });
            });
            self.boss_show_card(ui);
            let Some(s) = self.boss_shot.take() else { return };
            card(ui, &p, "\u{E73A}", "Debuffs to track", |ui| {
                if s.icons.is_empty() {
                    return hint(ui, &p, "No debuff icons in this picture. Click Look again while the boss has some.");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    for (k, r) in s.icons.iter().enumerate() {
                        self.boss_tile(ui, ctx, &s, k, *r);
                    }
                });
                ui.add_space(6.0);
                hint(ui, &p, "The ones with a frame are tracked: each shows while the boss doesn't have it, and in its last 10 seconds with the seconds left. Nothing shows while there is no boss. Pick one in the list to name it, change its look or add a sound.");
            });
            self.boss_shot = Some(s);
        });
    }

    fn boss_show_card(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let b = &mut self.profile.boss;
        card(ui, &p, "\u{E7B3}", "How they are shown", |ui| {
            theme::segmented(ui, &p, &mut b.panel, &[(true, "Above the boss bar"), (false, "Placed by me")], 150.0);
            if b.panel {
                explain(ui, &p, "One list right above the boss's health bar. It moves along with the bar, and is only there while the bar is. On bosses whose bar shows no debuffs, like Zebach, it stays away.");
                field(ui, &p, "Size", |ui| slider(ui, &p, &mut b.size, 0.6..=2.0, 0.05, |v| format!("{v:.2}x")));
                field(ui, &p, "Higher by", |ui| slider(ui, &p, &mut b.up, 0.0..=400.0, 2.0, |v| format!("{v:.0} px")));
            } else {
                explain(ui, &p, "Each one has its own overlay. Place them on the Layout page. They also only show while a boss's health bar is on screen.");
            }
            theme::check(ui, &mut b.speak, "Say it when one drops off");
            if b.speak {
                field(ui, &p, "Words", |ui| drop(ui.add_sized([190.0, 28.0], egui::TextEdit::singleline(&mut b.words).margin(egui::vec2(8.0, 5.0)))));
                explain(ui, &p, "Said once, also when several drop off together.");
                field(ui, &p, "Volume", |ui| slider(ui, &p, &mut b.volume, 0.0..=1.0, 0.05, |v| format!("{:.0}%", v * 100.0)));
            }
        });
    }

    fn boss_tile(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, s: &BossShot, k: usize, r: Rect) {
        let p = self.pal;
        let px = cut(&s.shot, r);
        let same = |t: &&Tracker| {
            t.boss && (t.region.w, t.region.h) == (r.w, r.h) && decode_rgb(&t.baseline, t.region).is_some_and(|b| diff_percent(&px, &b, None, t.detect.pixel_tolerance) < t.detect.min_percent)
        };
        let tracked = self.profile.trackers.iter().find(same).map(|t| (t.id, t.name.clone()));
        let tex = self.texture(ctx, &format!("boss{k}"), &px, r.w, r.h, false);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(50.0, 50.0), Sense::click());
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let dull = if tracked.is_some() || resp.hovered() { Color32::WHITE } else { Color32::from_gray(150) };
        ui.painter().image(tex.id(), rect.shrink(4.0), uv, dull);
        if tracked.is_some() {
            ui.painter().rect_stroke(rect.shrink(1.0), 4.0_f32, Stroke::new(2.0_f32, p.accent));
        }
        let tip = tracked.as_ref().map_or("Click to track it".into(), |t| format!("{}: click to stop tracking it", t.1));
        if resp.on_hover_text(tip).clicked() {
            match tracked {
                Some((id, _)) => self.engine(cmd::DELETE, id),
                None => self.track_debuff(s, r, &px),
            }
        }
    }

    /// Starts tracking a debuff. They share a group, so the missing ones line up.
    fn track_debuff(&mut self, s: &BossShot, r: Rect, px: &[u8]) {
        let others: Vec<&Tracker> = self.profile.trackers.iter().filter(|t| t.boss).collect();
        let number = (1..).find(|n| others.iter().all(|t| t.name != format!("Debuff {n}"))).unwrap_or(1);
        let screen = self.profile.origin.unwrap_or(Rect { x: 0, y: 0, w: 2560, h: 1440 });
        let (x, y) = (screen.x + screen.w / 2, screen.y + screen.h / 2 - 200);
        let group = others.iter().map(|t| t.display.group).find(|g| *g != 0 && self.profile.groups.iter().any(|x| x.id == *g));
        let group = group.unwrap_or_else(|| {
            let g = Group { id: new_id(), name: "Boss debuffs".into(), x, y, ..Group::default() };
            self.profile.groups.push(g.clone());
            g.id
        });
        let mut t = Tracker {
            id: new_id(),
            name: format!("Debuff {number}"),
            kind: Kind::Buff,
            watch: Watch::Picture,
            time: TimeSource::Off,
            boss: true,
            region: Rect { x: s.shot.at.x + r.x, y: s.shot.at.y + r.y, ..r },
            search: Some(s.shot.at),
            baseline: encode_rgb(px),
            ..Tracker::default()
        };
        let d = &mut t.display;
        (d.show, d.content, d.sweep, d.text, d.border) = (Show::Inactive, Content::Icon, Sweep::None, true, false);
        (d.scale, d.x, d.y, d.group) = (3.0, x, y, group);
        // Shows up, flashing and with the seconds left, before it runs out.
        (t.alert.before_s, t.alert.before_sound) = (10.0, false);
        self.profile.trackers.push(t);
    }

    /// What is seen right now, and how exact the icon must match.
    pub(super) fn boss_detection(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, t: &mut Tracker) {
        let p = self.pal;
        let Some(area) = t.search else { return };
        self.watch(ctx, t.id, area);
        card(ui, &p, "\u{E7B3}", "What it sees now", |ui| {
            let Some(shot) = self.live.as_ref().map(|l| l.grab.bytes().to_vec()) else { return };
            let img = Image { px: &shot, w: area.w, h: area.h };
            let tex = self.texture(ctx, "bosslive", &shot, area.w, area.h, false);
            let f = (ui.available_width() / area.w as f32).min(240.0 / area.h as f32).min(2.0);
            ui.add(egui::Image::new((tex.id(), egui::vec2(area.w as f32 * f, area.h as f32 * f))).rounding(4.0_f32));
            ui.add_space(6.0);
            let icon = decode_rgb(&t.baseline, t.region);
            let hit = |bar| {
                let icon = icon.as_ref()?;
                boss::find_icon(&img, bar, &Image { px: icon, w: t.region.w, h: t.region.h }, t.detect.pixel_tolerance, t.detect.min_percent)
            };
            let (col, text) = match boss::find_bar(&img).map(hit) {
                None => (p.muted, "No boss health bar here".to_string()),
                Some(Some((d, _, _))) => (p.ready, format!("On the boss ({d:.0}% of the picture differs)")),
                Some(None) => (p.accent, "Missing on the boss".to_string()),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("\u{25CF}").size(12.0).color(col));
                ui.label(RichText::new(text).font(theme::semi(14.5)));
            });
        });
        card(ui, &p, "\u{E9D9}", "How exact", |ui| {
            let d = &mut t.detect;
            field(ui, &p, "May differ", |ui| slider(ui, &p, &mut d.min_percent, 2.0..=40.0, 1.0, |v| format!("{v:.0}%")));
            explain(ui, &p, "Raise it if a debuff on the boss is called missing. Lower it if another icon is taken for this one.");
            d.max_percent = d.max_percent.max(d.min_percent + 5.0);
        });
    }
}
