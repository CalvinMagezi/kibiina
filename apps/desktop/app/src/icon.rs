//! The tray and menu bar icons, drawn here from the shapes in
//! `apps/design/icon/`, so no picture file is committed (G-489).

use kibiina_desktop_core::supervisor::TrayIcon;

/// The side of the icon in pixels. The system scales it down.
pub const SIDE: u32 = 64;

/// Samples each way inside a pixel, for smooth edges.
const SAMPLES: u32 = 4;

/// The five seats and the shared record, in a 100 by 100 square.
const SEATS: [(f32, f32, f32); 6] = [
    (50.00, 19.00, 13.5),
    (79.48, 40.42, 13.5),
    (68.22, 75.08, 13.5),
    (31.78, 75.08, 13.5),
    (20.52, 40.42, 13.5),
    (50.00, 50.00, 10.0),
];

fn mark(x: f32, y: f32) -> bool {
    SEATS
        .iter()
        .any(|&(cx, cy, r)| (x - cx).powi(2) + (y - cy).powi(2) <= r * r)
}

/// Inside the triangle with these corners.
fn triangle(x: f32, y: f32, p: [(f32, f32); 3]) -> bool {
    let side = |a: (f32, f32), b: (f32, f32)| (x - b.0) * (a.1 - b.1) - (a.0 - b.0) * (y - b.1);
    let d = [side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0])];
    d.iter().all(|v| *v <= 0.0) || d.iter().all(|v| *v >= 0.0)
}

fn filled(kind: TrayIcon, x: f32, y: f32) -> bool {
    match kind {
        TrayIcon::Fine => mark(x, y),
        // Told apart by shape, not colour: a triangle in the corner.
        TrayIcon::Attention => {
            triangle(x, y, [(74.0, 52.0), (96.0, 94.0), (52.0, 94.0)])
                || (mark(x, y) && !triangle(x, y, [(74.0, 40.0), (104.0, 98.0), (44.0, 98.0)]))
        }
        // Two bars in the corner.
        TrayIcon::Paused => {
            let bar = |left: f32| (left..left + 13.0).contains(&x) && (56.0..96.0).contains(&y);
            bar(58.0) || bar(80.0) || (mark(x, y) && !(x >= 48.0 && y >= 48.0))
        }
    }
}

/// RGBA pixels of one colour on nothing.
pub fn rgba(kind: TrayIcon, side: u32, colour: [u8; 3]) -> Vec<u8> {
    let step = 100.0 / (side * SAMPLES) as f32;
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for py in 0..side {
        for px in 0..side {
            let mut hit = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (px * SAMPLES + sx) as f32 * step + step / 2.0;
                    let y = (py * SAMPLES + sy) as f32 * step + step / 2.0;
                    hit += u32::from(filled(kind, x, y));
                }
            }
            let alpha = (hit * 255 / (SAMPLES * SAMPLES)) as u8;
            out.extend_from_slice(&[colour[0], colour[1], colour[2], alpha]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_states_differ_in_shape() {
        let all =
            [TrayIcon::Fine, TrayIcon::Attention, TrayIcon::Paused].map(|k| rgba(k, 32, [0, 0, 0]));
        for icon in &all {
            assert_eq!(icon.len(), 32 * 32 * 4);
            assert!(icon.chunks(4).any(|p| p[3] == 255));
        }
        assert!(all[0] != all[1] && all[1] != all[2] && all[0] != all[2]);
    }
}
