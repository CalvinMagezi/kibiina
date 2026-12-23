//! Colours and sizes from `apps/design/tokens.json` (the MTS design system).

use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, TextStyle, Theme};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_2: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub hairline: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_border: Color32,
    pub link: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub on_danger: Color32,
    pub focus: Color32,
}

/// Sizes, the same in both themes.
pub const BODY: f32 = 18.0;
pub const SMALL: f32 = 16.0;
pub const HEADING: f32 = 20.0;
pub const TITLE: f32 = 24.0;
pub const TOUCH: f32 = 56.0;
pub const CORNER: u8 = 12;

const TOKENS: &str = include_str!("../../../../design/tokens.json");

/// One theme's table. The engine's JSON reader takes whole numbers only and the
/// file holds contrast ratios, so the flat colour table is cut out by hand.
fn table(theme: Theme) -> &'static str {
    let name = match theme {
        Theme::Light => "\"light\"",
        Theme::Dark => "\"dark\"",
    };
    TOKENS
        .split_once(name)
        .and_then(|(_, rest)| rest.split_once('{'))
        .and_then(|(_, rest)| rest.split_once('}'))
        .map_or("", |(table, _)| table)
}

fn colour(table: &str, name: &str) -> Color32 {
    table
        .split_once(&format!("\"{name}\""))
        .and_then(|(_, rest)| rest.split('"').nth(1))
        .and_then(hex)
        // Seen at once, and a test fails first.
        .unwrap_or(Color32::from_rgb(255, 0, 255))
}

fn hex(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    let n = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = n.to_be_bytes();
    Some(Color32::from_rgb(r, g, b))
}

impl Palette {
    pub fn of(theme: Theme) -> Self {
        let table = table(theme);
        let c = |name| colour(table, name);
        Self {
            bg: c("bg"),
            surface: c("surface"),
            surface_2: c("surface_2"),
            text: c("text"),
            muted: c("text_muted"),
            line: c("line"),
            hairline: c("hairline"),
            primary: c("primary"),
            on_primary: c("on_primary"),
            primary_border: c("primary_border"),
            link: c("link"),
            ok: c("ok"),
            warn: c("warn"),
            danger: c("danger"),
            on_danger: c("on_danger"),
            focus: c("focus"),
        }
    }

    /// The palette of the theme in use.
    pub fn now(ui: &egui::Ui) -> Self {
        Self::of(ui.ctx().theme())
    }
}

/// Follow the system's light or dark, with our colours and sizes.
pub fn apply(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let p = Palette::of(theme);
        let mut v = match theme {
            Theme::Light => egui::Visuals::light(),
            Theme::Dark => egui::Visuals::dark(),
        };
        v.override_text_color = Some(p.text);
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.extreme_bg_color = p.surface;
        v.hyperlink_color = p.link;
        v.selection.bg_fill = p.surface_2;
        v.selection.stroke = Stroke::new(2.0, p.focus);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.hairline);
        v.widgets.inactive.bg_fill = p.surface;
        v.widgets.inactive.weak_bg_fill = p.surface;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
        v.widgets.hovered.bg_fill = p.surface_2;
        v.widgets.hovered.weak_bg_fill = p.surface_2;
        v.widgets.hovered.bg_stroke = Stroke::new(2.0, p.focus);
        v.widgets.active.bg_fill = p.surface_2;
        v.widgets.active.weak_bg_fill = p.surface_2;
        v.widgets.active.bg_stroke = Stroke::new(2.0, p.focus);
        ctx.set_visuals_of(theme, v);
    }
    ctx.all_styles_mut(|s| {
        let font = |size| FontId::new(size, FontFamily::Proportional);
        s.text_styles = [
            (TextStyle::Heading, font(TITLE)),
            (TextStyle::Body, font(BODY)),
            (TextStyle::Button, font(BODY)),
            (TextStyle::Small, font(SMALL)),
            (
                TextStyle::Monospace,
                FontId::new(SMALL, FontFamily::Monospace),
            ),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 12.0);
        s.spacing.button_padding = egui::vec2(16.0, 10.0);
        s.spacing.interact_size = egui::vec2(48.0, 32.0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_is_read() {
        for theme in [Theme::Light, Theme::Dark] {
            let p = Palette::of(theme);
            let all = format!("{p:?}");
            assert!(!all.contains("#FF_00_FF"), "{all}");
            assert_ne!(p.bg, p.text);
        }
    }
}
