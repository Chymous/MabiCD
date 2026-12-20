//! The Buffs page: one picture of the game's buff window, and a tick for each buff to track.
use super::{theme, widgets::*, Ui};
use crate::{
    engine::cmd,
    model::*,
    slots::{buff_rows, BuffRow, Image},
};
use eframe::egui::{self, RichText, Sense, Stroke};
use std::time::SystemTime;

/// The last picture of the buff window, read from the file the overlay writes.
pub struct Shot {
    pub at: Rect,
    pub px: Vec<u8>,
    pub rows: Vec<BuffRow>,
    pub stamp: Option<SystemTime>,
}

pub fn load(store: &Store) -> Option<Shot> {
    let mut s = read_shot(&store.buff_window_path())?;
    s.rows = buff_rows(&Image { px: &s.px, w: s.at.w, h: s.at.h });
    Some(s)
}

/// A picture the overlay wrote, without its lines.
pub fn read_shot(path: &std::path::Path) -> Option<Shot> {
    let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let data = std::fs::read(path).ok()?;
    let v = |i: usize| -> Option<i32> { Some(i32::from_le_bytes(data.get(i * 4..i * 4 + 4)?.try_into().ok()?)) };
    let (x, y, w, h): (i32, i32, i32, i32) = (v(0)?, v(1)?, v(2)?, v(3)?);
    let px = data.get(16..)?.to_vec();
    if w <= 0 || h <= 0 || px.len() != (w * h * 4) as usize {
        return None;
    }
    Some(Shot { at: Rect { x, y, w, h }, px, rows: vec![], stamp })
}

/// A part of the picture, as BGRA.
pub fn cut(s: &Shot, r: Rect) -> Vec<u8> {
    let mut out = Vec::with_capacity((r.w * r.h * 4) as usize);
    for y in r.y..r.y + r.h {
        let i = ((y * s.at.w + r.x) * 4) as usize;
        out.extend_from_slice(&s.px[i..i + (r.w * 4) as usize]);
    }
    out
}

impl Ui {
    pub(super) fn buffs_stamp_changed(&self) -> bool {
        let now = std::fs::metadata(self.store.buff_window_path()).and_then(|m| m.modified()).ok();
        now != self.buff_shot.as_ref().and_then(|s| s.stamp)
    }

    /// The buff window and its lines, each with a tick.
    pub(super) fn buff_chooser(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.pal;
        egui::ScrollArea::vertical().id_salt("buffs").auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            card(ui, &p, "\u{E7C4}", "The buff window", |ui| {
                explain(ui, &p, "1. In the game, open the buff window and make it tall enough that every buff you care about shows.");
                explain(ui, &p, "2. Click the button, then drag a box over the whole window.");
                explain(ui, &p, "3. Tick the buffs to track below. The window can then sit in a corner: the reminders show wherever you put them.");
                ui.add_space(6.0);
                if button(ui, &p, if self.buff_shot.is_some() { "Select it again" } else { "Select the buff window" }).clicked() {
                    self.engine(cmd::BUFF_WINDOW, 0);
                }
                if self.buff_shot.is_some() {
                    hint(ui, &p, "Moved or resized the window in the game? Select it again: the buffs you chose follow it.");
                }
            });
            let Some(shot) = self.buff_shot.take() else { return };
            card(ui, &p, "\u{E73A}", "Buffs to track", |ui| {
                if shot.rows.is_empty() {
                    hint(ui, &p, "No buff lines found in that box. Select it again, with the whole window inside.");
                }
                let row_w = (shot.at.w - 2).min(330);
                // Lines grow and shrink with the window: tick, picture, then a button or state.
                const SIDE: f32 = 34.0 + 8.0 + 120.0;
                let zoom = ((ui.available_width() - SIDE) / row_w as f32).clamp(0.6, 1.5);
                for (k, row) in shot.rows.iter().enumerate() {
                    let icon = Rect { x: shot.at.x + row.line.x, y: shot.at.y + row.line.y, ..row.line };
                    let line = Rect { x: 0, y: (row.icon.y - 3).max(0), w: row_w, h: (row.icon.h + 6).min(shot.at.h - (row.icon.y - 3).max(0)) };
                    let tex = self.texture(ctx, &format!("buffline{k}"), &cut(&shot, line), line.w, line.h, false);
                    let tracked = self.profile.trackers.iter().find(|t| t.source() == Source::BuffWindow && t.region == icon).map(|t| (t.id, t.name.clone()));
                    ui.horizontal(|ui| {
                        ui.set_height(line.h as f32 * zoom + 8.0);
                        let mut on = tracked.is_some();
                        if theme::check(ui, &mut on, "").clicked() {
                            match &tracked {
                                Some((id, _)) => self.engine(cmd::DELETE, *id),
                                None => self.track(&shot, row, icon),
                            }
                        }
                        ui.add(egui::Image::new((tex.id(), egui::vec2(line.w as f32 * zoom, line.h as f32 * zoom))).rounding(3.0_f32));
                        ui.add_space(8.0);
                        if let Some((id, name)) = &tracked {
                            if button(ui, &p, "Edit").on_hover_text(format!("Change how {name} looks and sounds")).clicked() {
                                self.sel = Some(*id);
                                self.choosing = false;
                            }
                        } else {
                            let state = if row.running { "Running" } else { "Not running" };
                            ui.add(egui::Label::new(RichText::new(state).size(12.0).color(p.muted)).truncate());
                        }
                    });
                }
                hint(ui, &p, "A ticked buff flashes red in the middle of the screen while it is missing. Change that, the picture, a spoken reminder and more with Edit.");
            });
            self.buff_shot = Some(shot);
        });
    }

    /// Starts tracking a line: by default a flashing reminder while the buff is missing.
    fn track(&mut self, shot: &Shot, row: &BuffRow, icon: Rect) {
        let px = encode_rgb(&cut(shot, row.line));
        let n = self.profile.trackers.iter().filter(|t| t.source() == Source::BuffWindow).count() as i32;
        let screen = self.profile.origin.unwrap_or(Rect { x: 0, y: 0, w: 2560, h: 1440 });
        let mut t = Tracker {
            id: new_id(),
            name: format!("Buff {}", n + 1),
            kind: Kind::Buff,
            watch: Watch::Picture,
            region: icon,
            search: Some(shot.at),
            ..Tracker::default()
        };
        if let Some(top) = shot.rows.first().filter(|t| t.line.w == row.line.w) {
            (t.anchor, t.anchor_y) = (encode_rgb(&cut(shot, top.line)), top.line.y);
        }
        if row.running {
            t.baseline = px;
        } else {
            t.ended_picture = px;
        }
        let d = &mut t.display;
        (d.show, d.content, d.sweep, d.text, d.border, d.missing_flash) = (Show::Inactive, Content::Icon, Sweep::None, false, false, true);
        d.scale = 3.0;
        d.x = screen.x + screen.w / 2 - 120 + n % 6 * 60;
        d.y = screen.y + screen.h / 2 + 140 + n / 6 * 60;
        self.profile.trackers.push(t);
    }

    pub(super) fn choose_button(&mut self, ui: &mut egui::Ui, below: egui::Rect, text: &str) {
        let p = self.pal;
        let b = ui.new_child(egui::UiBuilder::new().max_rect(below)).add_sized(
            below.size(),
            egui::Button::new(RichText::new(text).size(13.0))
                .fill(if self.choosing { p.accent_soft } else { egui::Color32::TRANSPARENT })
                .stroke(Stroke::new(1.0_f32, p.line_strong))
                .rounding(7.0_f32),
        );
        if b.clicked() {
            self.choosing = true;
        }
        let _ = Sense::hover();
    }
}
