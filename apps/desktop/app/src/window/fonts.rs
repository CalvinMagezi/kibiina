//! The computer's own fonts, so none travels with the app. egui's built in
//! fonts stay off (their licences are not on our list).

use std::sync::Arc;

use eframe::egui::{FontData, FontDefinitions, FontFamily};

/// Tried in order. Each has the Luganda letter ŋ.
fn candidates() -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(windows) {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        for name in ["segoeui.ttf", "arial.ttf", "tahoma.ttf"] {
            out.push(std::path::Path::new(&windows).join("Fonts").join(name));
        }
    } else if cfg!(target_os = "macos") {
        out.extend(
            [
                "/System/Library/Fonts/SFNS.ttf",
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/System/Library/Fonts/Helvetica.ttc",
                "/Library/Fonts/Arial Unicode.ttf",
            ]
            .map(Into::into),
        );
    } else {
        out.extend(
            [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ]
            .map(Into::into),
        );
    }
    out
}

/// The first system font that reads, as the only one.
pub fn system() -> Result<FontDefinitions, String> {
    let bytes = candidates()
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .ok_or("no system font was found")?;
    let mut fonts = FontDefinitions::empty();
    fonts
        .font_data
        .insert("system".into(), Arc::new(FontData::from_owned(bytes)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["system".into()]);
    }
    Ok(fonts)
}
