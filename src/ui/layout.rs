//! The Layout page: a small picture of the screen with the overlays on it, to drag them
//! around without going into the game.
use super::{theme, widgets::*, Pal, Ui};
use crate::{engine::cmd, layout, model::*, render, surface::Surface, win};
use eframe::egui::{self, Align2, Color32, RichText, Sense, Stroke};

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Skill(u64),
    Group(u64),
}

#[derive(Default)]
pub struct State {
    pub pick: Option<Pick>,
    /// Everything selected; dragging one of them moves them all.
    pub selected: Vec<Pick>,
    /// Where the press was, in screen pixels, and where each moving thing started.
    grab: Option<((f32, f32), Vec<(Pick, (i32, i32))>)>,
    /// Corner where a selection box was started, on the canvas.
    marquee: Option<egui::Pos2>,
    /// The button went down and that press was handled.
    down: bool,
    /// Space between overlays when lining several up; None = 10.
    gap: Option<i32>,
    /// Dragged overlays don't line up with the others by themselves.
    no_snap: bool,
    /// Lines the dragged overlays lined up on: (vertical, screen pixel).
    guides: Vec<(bool, f32)>,
    background: Option<egui::TextureHandle>,
    show_background: bool,
}

impl Ui {
    fn game(&self) -> Option<windows_sys::Win32::Foundation::HWND> {
        win::find_window(&self.cfg.game_window).filter(|_| !self.cfg.game_window.is_empty())
    }

    /// The monitor the game is on, or the main one: overlays can be anywhere on it.
    fn screen(&self) -> Rect {
        self.game().map_or_else(win::main_monitor, win::monitor_of)
    }

    pub(super) fn layout_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = self.pal;
        let screen = self.screen();
        let game = self.game().and_then(win::client_rect);
        if let Some(g) = game {
            self.resolution_note(ui, g);
        }
        card(ui, &p, "\u{E7F4}", "Your screen", |ui| {
            hint(ui, &p, "Drag an overlay to move it. Drag across empty space, or Ctrl+click, to pick several. Arrow keys move by 1 pixel, with Shift by 10.");
            ui.horizontal(|ui| {
                let mut snap = !self.layout.no_snap;
                theme::toggle(ui, &mut snap, "Snap to other overlays");
                self.layout.no_snap = !snap;
                ui.add_space(20.0);
                let was = self.layout.show_background;
                theme::toggle(ui, &mut self.layout.show_background, "Show the game behind");
                let now = self.layout.show_background;
                if now && (!was || button(ui, &p, "Refresh").clicked()) {
                    self.take_background(ctx, screen);
                }
                ui.add_space(20.0);
                if button(ui, &p, "Select all").clicked() {
                    self.select_all();
                }
                ui.add_space(20.0);
                ui.label("Grid");
                let mut g = self.cfg.grid_lines as f32;
                ui.allocate_ui(egui::vec2(190.0, 30.0), |ui| {
                    slider(ui, &p, &mut g, 0.0..=400.0, 10.0, |v| if v == 0.0 { "Off".into() } else { format!("{v:.0} px") });
                });
                self.cfg.grid_lines = g as i32;
            });
            self.canvas(ui, ctx, screen);
        });
        match self.layout.pick {
            _ if self.layout.selected.len() > 1 => self.many_card(ui, screen),
            Some(Pick::Skill(id)) => self.skill_place(ui, id, screen),
            Some(Pick::Group(id)) => self.group_card(ui, id, screen),
            None => hint(ui, &p, "Click an overlay above to set its exact place and size."),
        }
        ui.add_space(4.0);
        self.group_list(ui, screen);
    }

    fn resolution_note(&mut self, ui: &mut egui::Ui, now: Rect) {
        let p = self.pal;
        let Some(from) = self.profile.origin.filter(|o| (o.w, o.h) != (now.w, now.h)) else { return };
        card(ui, &p, "\u{E7BA}", "The game has another size than this layout", |ui| {
            let t = format!("This layout was made for {}x{}. The game is now {}x{}.", from.w, from.h, now.w, now.h);
            hint(ui, &p, &t);
            hint(ui, &p, "Fitting moves and resizes the overlays to match, and searches the game for your skill slots. Have the skill bars visible and the skills ready.");
            if gold(ui, &p, "Fit to this size", egui::vec2(150.0, 34.0)).clicked() {
                self.engine(cmd::FIT, 0);
            }
        });
    }

    /// Photographs the game without this window in the way.
    fn take_background(&mut self, ctx: &egui::Context, screen: Rect) {
        let me = win::find_window(win::SETTINGS_TITLE);
        if let Some(h) = me {
            win::set_hidden_from_capture(h, true);
            std::thread::sleep(std::time::Duration::from_millis(80)); // takes effect on the next frames
        }
        let mut s = Surface::new(screen.w, screen.h);
        let ok = s.grab(screen.x, screen.y);
        if let Some(h) = me {
            win::set_hidden_from_capture(h, false);
        }
        if ok {
            let w = 1200.min(screen.w);
            let h = screen.h * w / screen.w;
            let px = render::resize(s.bytes(), screen.w, screen.h, w, h);
            self.layout.background = Some(self.texture(ctx, "background", &px, w, h, false));
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, screen: Rect) {
        let p = self.pal;
        let w = ui.available_width();
        let f = (w / screen.w as f32).min(430.0 / screen.h as f32);
        let size = egui::vec2(screen.w as f32 * f, screen.h as f32 * f);
        let (full, resp) = ui.allocate_exact_size(egui::vec2(w, size.y), Sense::click_and_drag());
        let area = egui::Rect::from_center_size(full.center(), size);
        let paint = ui.painter().with_clip_rect(area);
        // Square corners: the picture of the screen is square, and a rounded border
        // clipped to it leaves only bits of its corners.
        paint.rect_filled(area, 0.0_f32, p.inset);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        if let Some(b) = self.layout.background.as_ref().filter(|_| self.layout.show_background) {
            paint.image(b.id(), area, uv, Color32::from_gray(150));
        }
        // Faint lines every so many screen pixels, counted out from the centre.
        let step = self.cfg.grid_lines as f32 * f;
        if self.cfg.grid_lines > 0 && step >= 4.0 {
            let line = Stroke::new(1.0_f32, p.line_strong.gamma_multiply(0.35));
            let c = area.center();
            for k in 1..=((size.x / 2.0 / step) as i32) {
                for x in [c.x - k as f32 * step, c.x + k as f32 * step] {
                    paint.vline(x, area.y_range(), line);
                }
            }
            for k in 1..=((size.y / 2.0 / step) as i32) {
                for y in [c.y - k as f32 * step, c.y + k as f32 * step] {
                    paint.hline(area.x_range(), y, line);
                }
            }
        }
        for t in [0.5] {
            let line = Stroke::new(1.0_f32, p.line_strong);
            paint.vline(area.left() + size.x * t, area.y_range(), line);
            paint.hline(area.x_range(), area.top() + size.y * t, line);
        }
        let to_canvas = |x: i32, y: i32| area.min + egui::vec2((x - screen.x) as f32 * f, (y - screen.y) as f32 * f);

        // Where every overlay is, the same way the engine places them.
        let trackers: Vec<Tracker> = {
            // Those in the panel above the boss's bar have no place of their own.
            let in_panel = self.profile.boss.panel;
            self.profile.trackers.iter().filter(|t| t.enabled && !(t.boss && in_panel)).cloned().collect()
        };
        let icon = |t: &Tracker| {
            let (w, h) = t.shown_size();
            render::icon_size(w, h, t.display.scale)
        };
        let mut places: Vec<(usize, Pick, egui::Rect)> = vec![];
        let mut put = |i: usize, pick: Pick, (x, y): (i32, i32)| {
            let (w, h) = icon(&trackers[i]);
            places.push((i, pick, egui::Rect::from_min_size(to_canvas(x, y), egui::vec2(w as f32, h as f32) * f)));
        };
        for (i, t) in trackers.iter().enumerate() {
            if !self.profile.groups.iter().any(|g| g.id == t.display.group) {
                put(i, Pick::Skill(t.id), (t.display.x, t.display.y));
            }
        }
        for g in &self.profile.groups {
            let who: Vec<usize> = (0..trackers.len()).filter(|i| trackers[*i].display.group == g.id).collect();
            let sizes: Vec<_> = who.iter().map(|i| icon(&trackers[*i])).collect();
            for (i, at) in who.iter().zip(layout::place(g, &sizes)) {
                put(*i, Pick::Group(g.id), at);
            }
        }

        for (i, pick, r) in &places {
            let t = &trackers[*i];
            match self.thumb(ctx, t) {
                Some(tex) => drop(paint.image(tex.id(), *r, uv, Color32::WHITE)),
                None => drop(paint.rect_filled(*r, 2.0_f32, p.elevated)),
            }
            if self.layout.pick == Some(*pick) || self.layout.selected.contains(pick) {
                paint.rect_stroke(r.expand(1.5), 2.0_f32, Stroke::new(2.0_f32, p.accent));
            }
            if resp.hover_pos().is_some_and(|m| r.contains(m)) && self.layout.grab.is_none() {
                let at = r.center_top() - egui::vec2(0.0, 5.0);
                let g = paint.layout_no_wrap(t.name.clone(), theme::regular(12.0), p.text);
                let b = egui::Align2::CENTER_BOTTOM.anchor_size(at, g.size() + egui::vec2(10.0, 4.0));
                paint.rect_filled(b, 4.0_f32, p.surface);
                paint.galley(b.min + egui::vec2(5.0, 2.0), g, p.text);
            }
        }
        if places.is_empty() {
            let t = "Your overlays appear here once you add a skill.";
            paint.text(area.center(), Align2::CENTER_CENTER, t, theme::regular(14.0), p.secondary);
        }
        paint.rect_stroke(area.shrink(0.5), 0.0_f32, Stroke::new(1.0_f32, p.line_strong));

        let on_screen = |m: egui::Pos2| ((m.x - area.left()) / f + screen.x as f32, (m.y - area.top()) / f + screen.y as f32);
        if self.layout.grab.is_some() {
            for (vertical, at) in &self.layout.guides {
                let line = Stroke::new(1.0_f32, p.accent);
                if *vertical {
                    paint.vline(area.left() + (at - screen.x as f32) * f, area.y_range(), line);
                } else {
                    paint.hline(area.x_range(), area.top() + (at - screen.y as f32) * f, line);
                }
            }
        }
        if ctx.memory(|m| m.focused().is_none()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            self.select_all();
        }
        // Arrow keys move what is selected, while nothing is being typed.
        if !self.layout.selected.is_empty() && ctx.memory(|m| m.focused().is_none()) {
            let (step, keys) = ctx.input_mut(|i| {
                let step = if i.modifiers.shift { 10 } else { 1 };
                let mut k = (0, 0);
                for (key, d) in [(egui::Key::ArrowLeft, (-1, 0)), (egui::Key::ArrowRight, (1, 0)), (egui::Key::ArrowUp, (0, -1)), (egui::Key::ArrowDown, (0, 1))] {
                    if i.consume_key(egui::Modifiers::NONE, key) || i.consume_key(egui::Modifiers::SHIFT, key) {
                        (k.0, k.1) = (k.0 + d.0, k.1 + d.1);
                    }
                }
                (step, k)
            });
            if keys != (0, 0) {
                self.nudge(keys.0 * step, keys.1 * step);
            }
        }
        if let Some(a) = self.layout.marquee {
            if let Some(m) = resp.interact_pointer_pos() {
                let r = egui::Rect::from_two_pos(a, m);
                paint.rect_filled(r, 2.0_f32, p.accent.gamma_multiply(0.15));
                paint.rect_stroke(r, 2.0_f32, Stroke::new(1.0_f32, p.accent));
            }
        }

        // Selecting and dragging.
        let adding = ctx.input(|i| i.modifiers.ctrl || i.modifiers.shift);
        let Some(m) = resp.interact_pointer_pos() else {
            (self.layout.grab, self.layout.marquee, self.layout.down) = (None, None, false);
            self.layout.guides.clear();
            return;
        };
        if resp.is_pointer_button_down_on() && !self.layout.down {
            self.layout.down = true;
            // Measured from where the button went down, not where the drag was noticed.
            let press = ctx.input(|i| i.pointer.press_origin()).unwrap_or(m);
            match places.iter().rev().find(|x| x.2.expand(3.0).contains(press)).map(|x| x.1) {
                Some(hit) => {
                    let sel = &mut self.layout.selected;
                    if adding && sel.contains(&hit) {
                        sel.retain(|x| *x != hit);
                    } else if adding {
                        sel.push(hit);
                    } else if !sel.contains(&hit) {
                        *sel = vec![hit];
                    }
                    self.layout.pick = sel.last().copied();
                    let moving = sel.clone().into_iter().filter_map(|k| self.anchor_of(k).map(|a| (k, a))).collect();
                    self.layout.grab = Some((on_screen(press), moving));
                }
                None => {
                    if !adding {
                        self.layout.selected.clear();
                        self.layout.pick = None;
                    }
                    self.layout.marquee = Some(press);
                }
            }
        }
        if let (true, Some(a)) = (resp.drag_stopped(), self.layout.marquee.take()) {
            let r = egui::Rect::from_two_pos(a, m);
            for (_, pick, place) in &places {
                if r.intersects(*place) && !self.layout.selected.contains(pick) {
                    self.layout.selected.push(*pick);
                }
            }
            self.layout.pick = self.layout.selected.last().copied();
        }
        if !resp.dragged() {
            return;
        }
        let Some((start, moving)) = self.layout.grab.clone() else { return };
        let Some(&(first, first_at)) = moving.first() else { return };
        let grid = self.cfg.grid.max(1) as f32;
        let snap = |v: f32| ((v / grid).round() * grid) as i32;
        let now = on_screen(m);
        let (dx, dy) = (now.0 - start.0, now.1 - start.1);

        // Where the moving ones were when the drag began, and where the rest are, on screen.
        let picks: Vec<Pick> = moving.iter().map(|x| x.0).collect();
        let moved = self.anchor_of(first).map_or((0.0, 0.0), |(x, y)| ((x - first_at.0) as f32, (y - first_at.1) as f32));
        let box_of = |r: &egui::Rect| {
            let (x, y) = on_screen(r.min);
            [x, y, x + r.width() / f, y + r.height() / f]
        };
        let mine: Vec<[f32; 4]> = places.iter().filter(|x| picks.contains(&x.1)).map(|x| box_of(&x.2)).collect();
        let others: Vec<[f32; 4]> = places.iter().filter(|x| !picks.contains(&x.1)).map(|x| box_of(&x.2)).collect();
        let bounds = mine.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, r| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])]);
        let bounds = [bounds[0] - moved.0, bounds[1] - moved.1, bounds[2] - moved.0, bounds[3] - moved.1];
        let gap = self.layout.gap.unwrap_or(10) as f32;
        let reach = 7.0 / f;
        let lined = |lo: f32, hi: f32, near: &dyn Fn(&[f32; 4]) -> (f32, f32)| {
            let mut best: Option<(f32, f32)> = None;
            for o in &others {
                let (olo, ohi) = near(o);
                // Same edge, or side by side with the spacing between.
                for (edge, line) in [(lo, olo), (lo, ohi), (hi, ohi), (hi, olo), (lo, ohi + gap), (hi, olo - gap)] {
                    let d = line - edge;
                    if d.abs() <= reach && best.map_or(true, |b| d.abs() < b.0.abs()) {
                        best = Some((d, line));
                    }
                }
            }
            best
        };
        let (sx, sy) = if self.layout.no_snap || others.is_empty() || mine.is_empty() {
            (None, None)
        } else {
            (
                lined(bounds[0] + dx, bounds[2] + dx, &|o| (o[0], o[2])),
                lined(bounds[1] + dy, bounds[3] + dy, &|o| (o[1], o[3])),
            )
        };
        self.layout.guides = sx.map(|x| (true, x.1)).into_iter().chain(sy.map(|y| (false, y.1))).collect();

        let single = moving.len() == 1;
        // Lined up: that exact step. Otherwise one thing snaps to the grid itself, and
        // several move by the same grid step so they keep their spacing.
        let step = |snapped: Option<(f32, f32)>, d: f32, at: i32| match snapped {
            Some((s, _)) => (d + s).round() as i32,
            None if single => snap(at as f32 + d) - at,
            None => snap(d),
        };
        let (mut ox, mut oy) = (step(sx, dx, first_at.0), step(sy, dy, first_at.1));
        if let (true, Pick::Group(_)) = (single, first) {
            // Groups are placed by their middle, so they can lock onto the screen's.
            let (cx, cy) = (screen.x + screen.w / 2, screen.y + screen.h / 2);
            if sx.is_none() && (first_at.0 + ox - cx).abs() < 14 {
                ox = cx - first_at.0;
            }
            if sy.is_none() && (first_at.1 + oy - cy).abs() < 14 {
                oy = cy - first_at.1;
            }
        }
        for (pick, (x0, y0)) in moving {
            self.set_anchor(pick, x0 + ox, y0 + oy);
        }
    }

    /// Selects every group and every shown overlay that isn't in one.
    fn select_all(&mut self) {
        let in_panel = self.profile.boss.panel;
        let groups: Vec<u64> = self.profile.groups.iter().filter(|g| !in_panel || !self.profile.trackers.iter().any(|t| t.boss && t.display.group == g.id)).map(|g| g.id).collect();
        let mut all: Vec<Pick> = groups.iter().map(|g| Pick::Group(*g)).collect();
        all.extend(self.profile.trackers.iter().filter(|t| t.enabled && !(t.boss && in_panel) && !groups.contains(&t.display.group)).map(|t| Pick::Skill(t.id)));
        self.layout.selected = all;
    }

    /// Moves everything selected by this many pixels.
    fn nudge(&mut self, dx: i32, dy: i32) {
        for k in self.layout.selected.clone() {
            if let Some((x, y)) = self.anchor_of(k) {
                self.set_anchor(k, x + dx, y + dy);
            }
        }
    }

    /// Left, top, right and bottom of everything selected, as drawn.
    fn selection_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let mut bounds: Option<(i32, i32, i32, i32)> = None;
        let mut add = |x: i32, y: i32, (w, h): (i32, i32)| {
            bounds = Some(bounds.map_or((x, y, x + w, y + h), |(l, t, r, b)| (l.min(x), t.min(y), r.max(x + w), b.max(y + h))))
        };
        for k in &self.layout.selected {
            match k {
                Pick::Skill(id) => {
                    if let Some(t) = self.profile.trackers.iter().find(|t| t.id == *id) {
                        add(t.display.x, t.display.y, icon_of(t));
                    }
                }
                Pick::Group(id) => {
                    let Some(g) = self.profile.groups.iter().find(|g| g.id == *id) else { continue };
                    let sizes: Vec<(i32, i32)> = self.profile.trackers.iter().filter(|t| t.enabled && t.display.group == g.id).map(icon_of).collect();
                    for ((x, y), size) in layout::place(g, &sizes).into_iter().zip(sizes) {
                        add(x, y, size);
                    }
                }
            }
        }
        bounds
    }

    fn anchor_of(&mut self, pick: Pick) -> Option<(i32, i32)> {
        self.anchor_for(pick).map(|(x, y)| (*x, *y))
    }

    fn set_anchor(&mut self, pick: Pick, x: i32, y: i32) {
        if let Some((ax, ay)) = self.anchor_for(pick) {
            (*ax, *ay) = (x, y);
        }
    }

    fn anchor_for(&mut self, pick: Pick) -> Option<(&mut i32, &mut i32)> {
        match pick {
            Pick::Skill(id) => {
                let d = &mut self.profile.trackers.iter_mut().find(|t| t.id == id)?.display;
                Some((&mut d.x, &mut d.y))
            }
            Pick::Group(id) => {
                let g = self.profile.groups.iter_mut().find(|g| g.id == id)?;
                Some((&mut g.x, &mut g.y))
            }
        }
    }

    /// Selected overlays that aren't in a group, in the order they are on screen.
    fn loose_selected(&self, vertical: bool) -> Vec<u64> {
        let mut v: Vec<&Tracker> = self
            .layout
            .selected
            .iter()
            .filter_map(|k| match k {
                Pick::Skill(id) => self.profile.trackers.iter().find(|t| t.id == *id),
                Pick::Group(_) => None,
            })
            .collect();
        v.sort_by_key(|t| if vertical { (t.display.y, t.display.x) } else { (t.display.x, t.display.y) });
        v.iter().map(|t| t.id).collect()
    }

    /// Puts the selected loose overlays side by side (or under each other) from the
    /// top left of where they are now, `gap` pixels apart.
    fn line_up(&mut self, vertical: bool, gap: i32) {
        let ids = self.loose_selected(vertical);
        let ts: Vec<&Tracker> = ids.iter().filter_map(|id| self.profile.trackers.iter().find(|t| t.id == *id)).collect();
        let (Some(x0), Some(y0)) = (ts.iter().map(|t| t.display.x).min(), ts.iter().map(|t| t.display.y).min()) else { return };
        let sizes: Vec<(i32, i32)> = ts.iter().map(|t| icon_of(t)).collect();
        let at = lined_up((x0, y0), &sizes, vertical, gap);
        for (id, (x, y)) in ids.iter().zip(at) {
            if let Some(t) = self.profile.trackers.iter_mut().find(|t| t.id == *id) {
                (t.display.x, t.display.y) = (x, y);
            }
        }
    }

    /// Makes a group of the selected loose overlays, in their order on screen.
    fn group_selected(&mut self, vertical: bool, gap: i32) {
        let ids = self.loose_selected(vertical);
        if ids.len() < 2 {
            return self.say("Pick at least two overlays that aren't in a group yet.".into(), true);
        }
        let ts: Vec<&Tracker> = ids.iter().filter_map(|id| self.profile.trackers.iter().find(|t| t.id == *id)).collect();
        let (x, y) = (ts.iter().map(|t| t.display.x).min().unwrap_or(0), ts.iter().map(|t| t.display.y).min().unwrap_or(0));
        // A group shows its members in list order, so they take the order they have on screen.
        let slots: Vec<usize> = (0..self.profile.trackers.len()).filter(|i| ids.contains(&self.profile.trackers[*i].id)).collect();
        let moved: Vec<Tracker> = ids.iter().filter_map(|id| self.profile.trackers.iter().find(|t| t.id == *id).cloned()).collect();
        let g = Group {
            id: new_id(),
            name: format!("Group {}", self.profile.groups.len() + 1),
            x,
            y,
            centered: false,
            vertical,
            gap,
            ..Default::default()
        };
        for (slot, mut t) in slots.into_iter().zip(moved) {
            t.display.group = g.id;
            self.profile.trackers[slot] = t;
        }
        self.layout.selected = vec![Pick::Group(g.id)];
        self.layout.pick = Some(Pick::Group(g.id));
        self.profile.groups.push(g);
    }

    fn many_card(&mut self, ui: &mut egui::Ui, screen: Rect) {
        let p = self.pal;
        let n = self.layout.selected.len();
        let mut gap = self.layout.gap.unwrap_or(10);
        // Every overlay selected, also the ones in selected groups.
        let ids: Vec<u64> = self
            .profile
            .trackers
            .iter()
            .filter(|t| self.layout.selected.iter().any(|k| *k == Pick::Skill(t.id) || *k == Pick::Group(t.display.group)))
            .map(|t| t.id)
            .collect();
        let mut scale = self.profile.trackers.iter().find(|t| ids.first() == Some(&t.id)).map_or(1.0, |t| t.display.scale);
        let mut opacity = self.profile.trackers.iter().find(|t| ids.first() == Some(&t.id)).map_or(1.0, |t| t.display.opacity);
        let mut action = None;
        let bounds = self.selection_bounds();
        let mut shift = (0, 0);
        card(ui, &p, "\u{E762}", &format!("{n} selected"), |ui| {
            hint(ui, &p, "Drag any of them to move them all. Ctrl+click one to add or remove it.");
            if let Some((x0, y0, r, b)) = bounds {
                let (mut x, mut y) = (x0, y0);
                field(ui, &p, "Position", |ui| {
                    ui.add(egui::DragValue::new(&mut x).prefix("x ").speed(0.25));
                    ui.add(egui::DragValue::new(&mut y).prefix("y ").speed(0.25));
                    for (text, d) in [("\u{2190}", (-1, 0)), ("\u{2192}", (1, 0)), ("\u{2191}", (0, -1)), ("\u{2193}", (0, 1))] {
                        if button(ui, &p, text).clicked() {
                            (x, y) = (x + d.0, y + d.1);
                        }
                    }
                });
                // Centres them all together, by the box around everything selected.
                field(ui, &p, "Centre", |ui| {
                    if button(ui, &p, "Centre across").clicked() {
                        x = screen.x + (screen.w - (r - x0)) / 2;
                    }
                    if button(ui, &p, "Centre down").clicked() {
                        y = screen.y + (screen.h - (b - y0)) / 2;
                    }
                });
                shift = (x - x0, y - y0);
            }
            let was = scale;
            field(ui, &p, "Size", |ui| slider(ui, &p, &mut scale, 0.5..=6.0, 0.05, |v| format!("{v:.2}x")));
            if scale != was {
                action = Some("size");
            }
            let was = opacity;
            field(ui, &p, "Opacity", |ui| slider(ui, &p, &mut opacity, 0.1..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0)));
            if opacity != was {
                action = Some("opacity");
            }
            field(ui, &p, "Space between", |ui| {
                ui.add(egui::DragValue::new(&mut gap).range(-20..=200).suffix(" px"));
            });
            field(ui, &p, "Line up", |ui| {
                if button(ui, &p, "Side by side").clicked() {
                    action = Some("row");
                }
                if button(ui, &p, "Under each other").clicked() {
                    action = Some("column");
                }
            });
            field(ui, &p, "Group", |ui| {
                if button(ui, &p, "Group as a row").clicked() {
                    action = Some("group row");
                }
                if button(ui, &p, "Group as a column").clicked() {
                    action = Some("group column");
                }
            });
            explain(ui, &p, "Lining up places them once. A group keeps them together and closes the gaps when some are hidden.");
            if button(ui, &p, "Clear selection").clicked() {
                action = Some("clear");
            }
        });
        self.layout.gap = Some(gap);
        if shift != (0, 0) {
            self.nudge(shift.0, shift.1);
        }
        match action {
            Some("size") => self.profile.trackers.iter_mut().filter(|t| ids.contains(&t.id)).for_each(|t| t.display.scale = scale),
            Some("opacity") => self.profile.trackers.iter_mut().filter(|t| ids.contains(&t.id)).for_each(|t| t.display.opacity = opacity),
            Some("row") => self.line_up(false, gap),
            Some("column") => self.line_up(true, gap),
            Some("group row") => self.group_selected(false, gap),
            Some("group column") => self.group_selected(true, gap),
            Some("clear") => {
                self.layout.selected.clear();
                self.layout.pick = None;
            }
            _ => {}
        }
    }

    fn skill_place(&mut self, ui: &mut egui::Ui, id: u64, screen: Rect) {
        let p = self.pal;
        let groups = self.profile.groups.clone();
        let Some(t) = self.profile.trackers.iter_mut().find(|t| t.id == id) else { return };
        let mut open = false;
        card(ui, &p, "\u{E945}", &t.name.clone(), |ui| {
            let (w, h) = {
                let (w, h) = t.shown_size();
                render::icon_size(w, h, t.display.scale)
            };
            let d = &mut t.display;
            position(ui, &p, &mut d.x, &mut d.y, screen, (0, 0, w, h));
            field(ui, &p, "Size", |ui| slider(ui, &p, &mut d.scale, 0.5..=6.0, 0.05, |v| format!("{v:.2}x")));
            field(ui, &p, "Opacity", |ui| slider(ui, &p, &mut d.opacity, 0.1..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0)));
            field(ui, &p, "Group", |ui| group_choice(ui, &mut d.group, &groups));
            open = button(ui, &p, "Open this skill's settings").clicked();
        });
        if open {
            self.sel = Some(id);
            self.go(super::Page::Skills);
        }
    }

    fn group_list(&mut self, ui: &mut egui::Ui, screen: Rect) {
        let p = self.pal;
        card(ui, &p, "\u{E80A}", "Groups", |ui| {
            hint(ui, &p, "A group keeps overlays in a tidy row, column or block, and closes the gaps when some are hidden.");
            ui.horizontal_wrapped(|ui| {
                for g in self.profile.groups.clone() {
                    let on = self.layout.pick == Some(Pick::Group(g.id));
                    if chip(ui, &p, &g.name, on) {
                        self.layout.pick = Some(Pick::Group(g.id));
                    }
                }
                if button(ui, &p, "New group").clicked() {
                    let g = Group {
                        id: new_id(),
                        name: format!("Group {}", self.profile.groups.len() + 1),
                        x: screen.x + screen.w / 2,
                        y: screen.y + screen.h * 6 / 10,
                        ..Default::default()
                    };
                    self.layout.pick = Some(Pick::Group(g.id));
                    self.profile.groups.push(g);
                }
                let loose = self.profile.trackers.iter().filter(|t| t.display.group == 0).count();
                if loose > 1 && button(ui, &p, "Put all skills in one row").clicked() {
                    let g = Group {
                        id: new_id(),
                        name: "All skills".into(),
                        x: screen.x + screen.w / 2,
                        y: screen.y + screen.h * 6 / 10,
                        wrap: 10,
                        ..Default::default()
                    };
                    self.profile.trackers.iter_mut().filter(|t| t.display.group == 0).for_each(|t| t.display.group = g.id);
                    self.layout.pick = Some(Pick::Group(g.id));
                    self.profile.groups.push(g);
                }
            });
        });
    }

    fn group_card(&mut self, ui: &mut egui::Ui, id: u64, screen: Rect) {
        let p = self.pal;
        let Some(mut g) = self.profile.groups.iter().find(|g| g.id == id).cloned() else { return };
        let mut remove = false;
        card(ui, &p, "\u{E80A}", &g.name.clone(), |ui| {
            field(ui, &p, "Name", |ui| {
                ui.add_sized([190.0, 28.0], egui::TextEdit::singleline(&mut g.name).margin(egui::vec2(8.0, 5.0)));
                remove = button(ui, &p, "Remove group").clicked();
            });
            ui.label(RichText::new("Skills in this group").size(13.5));
            let names: Vec<(u64, String)> = self.profile.groups.iter().map(|g| (g.id, g.name.clone())).collect();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for t in self.profile.trackers.iter_mut().filter(|t| t.display.group == g.id) {
                    if chip_response(ui, &p, &format!("{}  \u{00D7}", t.name), true).on_hover_text("Take it out of the group").clicked() {
                        t.display.group = 0;
                    }
                }
                // Stays open, so several can be added in a row.
                let add = button(ui, &p, "+ Add a skill");
                let id = ui.make_persistent_id(("add to group", g.id));
                if add.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(id));
                }
                egui::popup::popup_below_widget(ui, id, &add, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(240.0);
                    let mut any = false;
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for t in self.profile.trackers.iter_mut().filter(|t| t.display.group != g.id) {
                            any = true;
                            let other = names.iter().find(|n| n.0 == t.display.group).map(|n| n.1.as_str());
                            let text = match other {
                                Some(n) => format!("{}   (in {n})", t.name),
                                None => t.name.clone(),
                            };
                            if ui.add(egui::Button::new(RichText::new(text).size(13.0)).frame(false).min_size(egui::vec2(230.0, 26.0))).clicked() {
                                t.display.group = g.id;
                            }
                        }
                    });
                    if !any {
                        ui.label("Every skill is already in this group.");
                    }
                });
            });
            explain(ui, &p, "Click a skill to take it out. Their order is the order of the Skills page.");
            divider(ui, &p);
            // Centring is by the whole group as it is drawn, wherever its anchor is.
            let sizes: Vec<(i32, i32)> = self.profile.trackers.iter().filter(|t| t.enabled && t.display.group == g.id).map(icon_of).collect();
            let at = layout::place(&g, &sizes);
            let bounds = at.iter().zip(&sizes).fold(None, |b: Option<(i32, i32, i32, i32)>, ((x, y), (w, h))| {
                let (l, t, r, d) = b.unwrap_or((*x, *y, x + w, y + h));
                Some((l.min(*x), t.min(*y), r.max(x + w), d.max(y + h)))
            });
            let (l, t, r, d) = bounds.unwrap_or((g.x, g.y, g.x, g.y));
            let off = (l - g.x, t - g.y, r - l, d - t);
            position(ui, &p, &mut g.x, &mut g.y, screen, off);
            field(ui, &p, "Direction", |ui| {
                theme::segmented(ui, &p, &mut g.vertical, &[(false, "Row"), (true, "Column")], 84.0);
            });
            field(ui, &p, if g.vertical { "Per column" } else { "Per row" }, |ui| {
                let all = |n: f64, _: std::ops::RangeInclusive<usize>| if n == 0.0 { "All".into() } else { n.to_string() };
                ui.add(egui::DragValue::new(&mut g.wrap).range(0..=50).speed(0.1).custom_formatter(all));
                ui.add_space(14.0);
                ui.label("Space between");
                ui.add(egui::DragValue::new(&mut g.gap).range(-20..=200).suffix(" px"));
            });
            theme::check(ui, &mut g.centered, "Keep it centred");
            explain(ui, &p, "The group grows to both sides from its position. Off: it grows from its top left corner.");
            // One opacity for every skill in the group.
            let first = self.profile.trackers.iter().find(|t| t.display.group == g.id).map(|t| t.display.opacity);
            if let Some(mut o) = first {
                field(ui, &p, "Opacity", |ui| slider(ui, &p, &mut o, 0.1..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0)));
                if Some(o) != first {
                    self.profile.trackers.iter_mut().filter(|t| t.display.group == g.id).for_each(|t| t.display.opacity = o);
                }
            }
            theme::check(ui, &mut g.sort, "Soonest ready first");
            let mut limited = g.limit > 0;
            ui.horizontal(|ui| {
                if theme::check(ui, &mut limited, "Only show the first").clicked() {
                    g.limit = if limited { 3 } else { 0 };
                }
                if limited {
                    ui.add(egui::DragValue::new(&mut g.limit).range(1..=50).speed(0.1));
                }
            });
        });
        if remove {
            self.profile.groups.retain(|x| x.id != id);
            self.profile.trackers.iter_mut().filter(|t| t.display.group == id).for_each(|t| t.display.group = 0);
            self.layout.pick = None;
        } else if let Some(x) = self.profile.groups.iter_mut().find(|x| x.id == id) {
            *x = g;
        }
    }
}

fn icon_of(t: &Tracker) -> (i32, i32) {
    let (w, h) = t.shown_size();
    render::icon_size(w, h, t.display.scale)
}

/// Top left corners for items put one after another from `start`.
fn lined_up(start: (i32, i32), sizes: &[(i32, i32)], vertical: bool, gap: i32) -> Vec<(i32, i32)> {
    let mut at = start;
    sizes
        .iter()
        .map(|(w, h)| {
            let here = at;
            if vertical {
                at.1 += h + gap;
            } else {
                at.0 += w + gap;
            }
            here
        })
        .collect()
}

/// X and Y with buttons to centre something on the screen. `ox, oy` is where its top left
/// corner is from x and y, `w, h` its size.
fn position(ui: &mut egui::Ui, p: &Pal, x: &mut i32, y: &mut i32, s: Rect, (ox, oy, w, h): (i32, i32, i32, i32)) {
    field(ui, p, "Position", |ui| {
        ui.add(egui::DragValue::new(x).prefix("x ").range(s.x - 500..=s.x + s.w + 500));
        ui.add(egui::DragValue::new(y).prefix("y ").range(s.y - 500..=s.y + s.h + 500));
        for (text, d) in [("\u{2190}", (-1, 0)), ("\u{2192}", (1, 0)), ("\u{2191}", (0, -1)), ("\u{2193}", (0, 1))] {
            if button(ui, p, text).clicked() {
                (*x, *y) = (*x + d.0, *y + d.1);
            }
        }
    });
    field(ui, p, "Centre", |ui| {
        if button(ui, p, "Centre across").clicked() {
            *x = s.x + (s.w - w) / 2 - ox;
        }
        if button(ui, p, "Centre down").clicked() {
            *y = s.y + (s.h - h) / 2 - oy;
        }
    });
}

pub fn group_choice(ui: &mut egui::Ui, group: &mut u64, groups: &[Group]) {
    let name = groups.iter().find(|g| g.id == *group).map_or("None", |g| &g.name);
    egui::ComboBox::from_id_salt("group").width(190.0).selected_text(name).show_ui(ui, |ui| {
        ui.selectable_value(group, 0, "None");
        for g in groups {
            ui.selectable_value(group, g.id, &g.name);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::lined_up;

    #[test]
    fn lines_up_with_the_gap() {
        assert_eq!(lined_up((5, 7), &[(40, 40), (30, 50), (40, 40)], false, 10), [(5, 7), (55, 7), (95, 7)]);
        assert_eq!(lined_up((0, 0), &[(40, 40), (30, 50)], true, 2), [(0, 0), (0, 42)]);
    }
}
