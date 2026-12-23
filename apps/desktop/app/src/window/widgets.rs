//! The pieces every screen shares (`apps/design/screens/README.md`).

use eframe::egui::{self, Color32, CornerRadius, Pos2, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use kibiina_desktop_core::sentence::Mark;

use super::theme::{self, Palette};

/// A narrow column in the middle of a wide window, easy to read.
pub fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    let width = full.min(520.0);
    ui.horizontal_top(|ui| {
        ui.add_space((full - width) / 2.0);
        ui.vertical(|ui| {
            ui.set_width(width);
            add(ui);
        });
    });
}

/// The one filled button of a screen: full width, easy to hit.
pub fn main_button(ui: &mut Ui, text: &str) -> bool {
    let p = Palette::now(ui);
    button(ui, text, p.primary, p.on_primary, p.primary_border, true)
}

/// Everything that is not the main action.
pub fn quiet_button(ui: &mut Ui, text: &str) -> bool {
    let p = Palette::now(ui);
    button(ui, text, p.surface, p.text, p.line, true)
}

fn button(
    ui: &mut Ui,
    text: &str,
    fill: Color32,
    ink: Color32,
    edge: Color32,
    enabled: bool,
) -> bool {
    let b = egui::Button::new(egui::RichText::new(text).color(ink).size(theme::BODY))
        .fill(fill)
        .stroke(Stroke::new(2.0, edge))
        .corner_radius(CornerRadius::same(theme::CORNER))
        .wrap()
        .min_size(Vec2::new(ui.available_width(), theme::TOUCH));
    let layout = egui::Layout::top_down_justified(egui::Align::Center);
    ui.with_layout(layout, |ui| ui.add_enabled(enabled, b).clicked())
        .inner
}

fn colour(p: &Palette, mark: Mark) -> Color32 {
    match mark {
        Mark::Fine => p.ok,
        Mark::Waiting => p.muted,
        Mark::Look => p.warn,
        Mark::Act => p.danger,
    }
}

/// Tick, dotted circle, triangle or stop sign: the shape says it without the
/// colour.
pub fn state_icon(ui: &mut Ui, mark: Mark) {
    let p = Palette::now(ui);
    let c = colour(&p, mark);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
    let at = |x: f32, y: f32| rect.min + Vec2::new(x, y);
    let stroke = Stroke::new(4.0, c);
    let painter = ui.painter();
    match mark {
        Mark::Fine => {
            painter.circle_stroke(rect.center(), 22.0, stroke);
            painter.add(Shape::line(
                vec![at(13.0, 25.0), at(21.0, 33.0), at(35.0, 17.0)],
                stroke,
            ));
        }
        Mark::Waiting => {
            for i in 0..10 {
                let angle = i as f32 * std::f32::consts::TAU / 10.0;
                let dot = rect.center() + Vec2::angled(angle) * 20.0;
                painter.circle_filled(dot, 3.0, c);
            }
        }
        Mark::Look => {
            painter.add(Shape::closed_line(
                vec![at(24.0, 4.0), at(45.0, 42.0), at(3.0, 42.0)],
                stroke,
            ));
            painter.line_segment([at(24.0, 18.0), at(24.0, 29.0)], stroke);
            painter.circle_filled(at(24.0, 36.0), 2.5, c);
        }
        Mark::Act => {
            let points: Vec<Pos2> = (0..8)
                .map(|i| {
                    let angle = (i as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                    rect.center() + Vec2::angled(angle) * 23.0
                })
                .collect();
            painter.add(Shape::convex_polygon(points, c, Stroke::NONE));
            painter.line_segment(
                [at(14.0, 24.0), at(34.0, 24.0)],
                Stroke::new(5.0, p.on_danger),
            );
        }
    }
}

/// A card: a surface with a thin edge.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = Palette::now(ui);
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(theme::CORNER))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A label and its value on one row, the value wrapping under it if it must.
pub fn fact(ui: &mut Ui, label: &str, value: &str) {
    let p = Palette::now(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(label).color(p.muted).size(theme::SMALL));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(value).wrap());
        });
    });
}

/// A title the screen reader and the eye both find first.
pub fn title(ui: &mut Ui, text: &str) {
    ui.heading(text);
}

/// The mark of the app, drawn, for the first screens.
pub fn logo(ui: &mut Ui) {
    let p = Palette::now(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(16),
        Color32::from_rgb(0x23, 0x1F, 0x20),
        Stroke::new(1.0, p.hairline),
        StrokeKind::Inside,
    );
    let at = |x: f32, y: f32| rect.min + Vec2::new(x, y) * (72.0 / 512.0);
    let blue = Color32::from_rgb(0x00, 0xAD, 0xEE);
    let green = Color32::from_rgb(0x22, 0xFF, 0x37);
    for (x, y, c) in [
        (256.0, 144.4, blue),
        (362.13, 221.51, blue),
        (321.59, 346.29, green),
        (190.41, 346.29, green),
        (149.87, 221.51, blue),
    ] {
        painter.circle_filled(at(x, y), 43.2 * 72.0 / 512.0, c);
    }
    painter.circle_filled(at(256.0, 256.0), 25.2 * 72.0 / 512.0, Color32::WHITE);
}
