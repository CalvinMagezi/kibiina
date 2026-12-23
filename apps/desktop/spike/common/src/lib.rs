//! What the three spikes share, so each does the same work.

use std::time::Duration;

#[cfg(feature = "tray")]
pub mod tray;

/// Side of the generated tray icon, in pixels. No image file is committed.
pub const ICON_SIDE: u32 = 32;

/// A grey disc on nothing.
pub fn icon_rgba() -> Vec<u8> {
    let mut out = Vec::with_capacity((ICON_SIDE * ICON_SIDE * 4) as usize);
    let c = (ICON_SIDE as i32 - 1) as f32 / 2.0;
    for y in 0..ICON_SIDE {
        for x in 0..ICON_SIDE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let a = if d < c { 255 } else { 0 };
            out.extend_from_slice(&[128, 128, 128, a]);
        }
    }
    out
}

/// The home screen's text.
pub const SENTENCE: &str = "Your records are safe";
pub const DETAIL: &str =
    "Last synced 2 minutes ago. 0 records waiting. 2 copies in 2 places. Data used today: 14 KB.";

/// Fifty made-up records.
pub fn records() -> Vec<String> {
    (1..=50)
        .map(|n| {
            format!(
                "Record {n}: morning milk {}.5 litres, cow {}",
                3 + n % 9,
                1 + n % 12
            )
        })
        .collect()
}

/// Times, from start, at which a measuring script wants the window opened and
/// closed. Unset means a person drives it from the menu.
#[derive(Clone, Copy, Default)]
pub struct Script {
    pub open_at: Option<Duration>,
    pub close_at: Option<Duration>,
}

impl Script {
    pub fn from_env() -> Self {
        let secs = |k: &str| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .map(Duration::from_secs)
        };
        Script {
            open_at: secs("SPIKE_OPEN_AT"),
            close_at: secs("SPIKE_CLOSE_AT"),
        }
    }
}

/// One line per event, so a script can see that a phase really happened.
pub fn say(event: &str) {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = writeln!(out, "spike: {event}");
    let _ = out.flush();
}
