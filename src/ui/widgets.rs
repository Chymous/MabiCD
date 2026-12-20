//! Building blocks of the settings window, in the Flashless style.
use super::theme::{self, Pal};
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Stroke, Ui};
use std::ops::RangeInclusive;

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A card with a gold icon and a title.
pub fn card(ui: &mut Ui, p: &Pal, glyph: &str, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.line))
        .rounding(10.0_f32)
        .inner_margin(egui::Margin::symmetric(18.0, 16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            heading(ui, p, glyph, title);
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing.y = 9.0;
            body(ui);
        });
    ui.add_space(14.0);
}

pub fn heading(ui: &mut Ui, p: &Pal, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).font(theme::icon(16.0)).color(p.accent_deep));
        ui.add_space(4.0);
        ui.label(RichText::new(title).font(theme::semi(15.5)).color(p.text));
    });
}

pub fn hint(ui: &mut Ui, p: &Pal, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(12.0).color(p.secondary)).wrap());
}

pub fn divider(ui: &mut Ui, p: &Pal) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0_f32, p.line);
}

/// Left-aligned text in a column of fixed width.
pub fn column_label(ui: &mut Ui, p: &Pal, label: &str, w: f32) {
    let size = egui::vec2(w, 30.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        ui.label(RichText::new(label).size(13.5).color(p.text));
    });
}

/// A label in a fixed-width column, then the control.
pub fn field(ui: &mut Ui, p: &Pal, label: &str, body: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        column_label(ui, p, label, if ui.available_width() < 400.0 { 96.0 } else { 116.0 });
        body(ui);
    });
}

pub fn outline(ui: &mut Ui, p: &Pal, text: impl Into<egui::WidgetText>, min_w: f32, h: f32) -> egui::Response {
    ui.add(
        egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, p.line_strong))
            .rounding(7.0_f32)
            .min_size(egui::vec2(min_w, h)),
    )
}

pub fn button(ui: &mut Ui, p: &Pal, t: &str) -> egui::Response {
    outline(ui, p, RichText::new(t).size(13.0), 0.0, 30.0)
}

/// Large filled gold button.
pub fn gold(ui: &mut Ui, p: &Pal, t: &str, size: egui::Vec2) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        p.accent_muted
    } else if resp.hovered() {
        p.accent_hover
    } else {
        p.accent
    };
    ui.painter().rect_filled(r, 7.0_f32, fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, t, theme::semi(14.0), p.accent_text);
    resp
}

/// Gold handle on a rail, filled gold up to the value, with the value on the right.
pub fn slider(ui: &mut Ui, p: &Pal, v: &mut f32, range: RangeInclusive<f32>, step: f32, show: impl Fn(f32) -> String) {
    let w = (ui.available_width() - 62.0).clamp(70.0, 260.0);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let rail = Rect::from_center_size(r.center(), egui::vec2(w - 16.0, 5.0));
    if let Some(pos) = resp.interact_pointer_pos() {
        let t = ((pos.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
        *v = (((lo + t * (hi - lo)) / step).round() * step).clamp(lo, hi);
    }
    let t = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let x = rail.left() + t * rail.width();
    let painter = ui.painter();
    painter.rect_filled(rail, 2.5_f32, p.line_strong);
    painter.rect_filled(Rect::from_min_max(rail.min, egui::pos2(x, rail.max.y)), 2.5_f32, p.accent);
    let knob = if resp.hovered() || resp.dragged() { p.accent_hover } else { p.accent };
    painter.circle(egui::pos2(x, rail.center().y), 8.0, knob, Stroke::new(1.5_f32, p.accent_muted));
    ui.label(RichText::new(show(*v)).size(13.0).color(p.secondary));
}

/// Two columns when there is room, one under the other when not.
pub fn two_col<S>(ui: &mut Ui, s: &mut S, left: impl FnOnce(&mut Ui, &mut S), right: impl FnOnce(&mut Ui, &mut S)) {
    if ui.available_width() >= 680.0 {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.columns(2, |c| {
            let (a, b) = c.split_at_mut(1);
            left(&mut a[0], s);
            right(&mut b[0], s);
        });
    } else {
        left(ui, s);
        right(ui, s);
    }
}

/// Colour button for an "RRGGBB" string.
pub fn color(ui: &mut Ui, hex: &mut String) {
    let c = crate::render::parse_color(hex, 0xFFFFFF);
    let mut rgb = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    if ui.color_edit_button_srgb(&mut rgb).changed() {
        *hex = format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
    }
}

/// Underlined tabs; returns the one clicked.
pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, p: &Pal, cur: T, all: &[(&str, &str, T)]) -> Option<T> {
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), Sense::hover());
    ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0_f32, p.line));
    let mut x = bar.left();
    let mut clicked = None;
    for (label, glyph, tab) in all {
        let g = ui.painter().layout_no_wrap(label.to_string(), theme::regular(14.0), p.text);
        let w = 16.0 + 24.0 + g.size().x + 16.0;
        let r = Rect::from_min_size(egui::pos2(x, bar.top()), egui::vec2(w, bar.height()));
        x += w + 4.0;
        let resp = ui.interact(r, ui.id().with(("tab", label)), Sense::click());
        let sel = cur == *tab;
        let col = if sel {
            p.accent_deep
        } else if resp.hovered() {
            p.text
        } else {
            mix(p.text, p.secondary, 0.15)
        };
        let painter = ui.painter();
        let y = r.center().y - 1.0;
        painter.text(egui::pos2(r.left() + 22.0, y), Align2::CENTER_CENTER, *glyph, theme::icon(15.0), col);
        painter.galley_with_override_text_color(egui::pos2(r.left() + 38.0, y - g.size().y / 2.0), g, col);
        if sel {
            let line = Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 2.5), r.right_bottom());
            painter.rect_filled(line, 1.0_f32, p.accent_deep);
        }
        if resp.clicked() && !sel {
            clicked = Some(*tab);
        }
    }
    clicked
}

/// A sidebar entry: gold edge and a warm wash when selected.
pub fn nav_item(ui: &mut Ui, p: &Pal, glyph: &str, label: &str, sel: bool, h: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
    let painter = ui.painter();
    if sel {
        let end = mix(p.accent_soft, p.sidebar, 0.3);
        painter.rect_filled(r, 8.0_f32, end);
        let g = Rect::from_min_max(egui::pos2(r.left() + 3.0, r.top()), egui::pos2(r.right() - 8.0, r.bottom()));
        let mut mesh = egui::epaint::Mesh::default();
        mesh.colored_vertex(g.left_top(), p.accent_soft);
        mesh.colored_vertex(g.right_top(), end);
        mesh.colored_vertex(g.right_bottom(), end);
        mesh.colored_vertex(g.left_bottom(), p.accent_soft);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
        painter.rect_stroke(r, 8.0_f32, Stroke::new(1.0_f32, mix(p.accent_soft, p.accent, 0.12)));
        let edge = Rect::from_min_size(r.min, egui::vec2(3.0, r.height()));
        painter.rect_filled(edge, egui::Rounding { nw: 8.0, sw: 8.0, ne: 0.0, se: 0.0 }, p.accent);
    } else if resp.hovered() {
        painter.rect_filled(r, 8.0_f32, p.surface_hover);
    }
    let icon_col = if sel { p.accent_deep } else { mix(p.text, p.secondary, 0.6) };
    let text_col = if sel || resp.hovered() { p.text } else { mix(p.text, p.secondary, 0.25) };
    let y = r.center().y;
    painter.text(egui::pos2(r.left() + 22.0, y), Align2::CENTER_CENTER, glyph, theme::icon(16.0), icon_col);
    painter.text(egui::pos2(r.left() + 46.0, y), Align2::LEFT_CENTER, label, theme::regular(14.5), text_col);
    ui.add_space(4.0);
    resp.clicked() && !sel
}

/// A small toggle button; returns true when clicked.
pub fn chip(ui: &mut egui::Ui, p: &Pal, text: &str, on: bool) -> bool {
    chip_response(ui, p, text, on).clicked()
}

/// A chip keeps its text on one line, so in a wrapping row it moves down instead.
pub fn chip_response(ui: &mut egui::Ui, p: &Pal, text: &str, on: bool) -> egui::Response {
    let (fill, col) = if on { (p.accent, p.accent_text) } else { (Color32::TRANSPARENT, p.text) };
    let b = egui::Button::new(RichText::new(text).size(13.0).color(col))
        .wrap_mode(egui::TextWrapMode::Extend)
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, if on { p.accent } else { p.line_strong }))
        .rounding(14.0_f32)
        .min_size(egui::vec2(0.0, 28.0));
    ui.add(b)
}

/// Small print under a control, saying what it does.
pub fn explain(ui: &mut Ui, p: &Pal, t: &str) {
    ui.horizontal(|ui| {
        ui.add_space(26.0);
        ui.add(egui::Label::new(RichText::new(t).size(11.5).color(p.muted)).wrap());
    });
}

/// Minus and plus buttons around a number, for exact steps. Returns true when changed.
pub fn stepper(ui: &mut Ui, p: &Pal, v: &mut i32, range: RangeInclusive<i32>) -> bool {
    let before = *v;
    let step = |ui: &mut Ui, t: &str| outline(ui, p, RichText::new(t).size(15.0), 30.0, 28.0).clicked();
    if step(ui, "-") {
        *v -= 1;
    }
    ui.add_sized([64.0, 28.0], egui::DragValue::new(v).range(range.clone()).speed(0.15).suffix(" px"));
    if step(ui, "+") {
        *v += 1;
    }
    *v = (*v).clamp(*range.start(), *range.end());
    *v != before
}
