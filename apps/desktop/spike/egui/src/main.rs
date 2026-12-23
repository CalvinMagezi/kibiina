//! egui has no tray of its own and its event loop ends with its window, so the
//! window is a second process. Closing it gives all its memory back.

use std::process::{Child, Command};
use std::time::Instant;

use eframe::egui;
use spike_common::{DETAIL, SENTENCE, records, say, tray};

struct Shell {
    window: Option<Child>,
}

impl tray::Shell for Shell {
    fn open(&mut self) {
        if let Some(c) = &mut self.window
            && matches!(c.try_wait(), Ok(None))
        {
            return;
        }
        let child = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--window")
                .env_remove("SPIKE_OPEN_AT")
                .env_remove("SPIKE_CLOSE_AT")
                .spawn()
        });
        match child {
            Ok(c) => {
                say(&format!("window process {}", c.id()));
                self.window = Some(c);
            }
            Err(e) => say(&format!("no window: {e}")),
        }
    }

    fn close(&mut self) {
        if let Some(mut c) = self.window.take() {
            let _ = c.kill();
            let _ = c.wait();
            say("window closed");
        }
    }
}

fn window() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([420.0, 640.0]),
        ..Default::default()
    };
    let rows = records();
    let started = Instant::now();
    let mut drawn = false;
    eframe::run_ui_native("Kibiina", options, move |ui, _| {
        if !drawn {
            drawn = true;
            say(&format!(
                "window drawn after {} ms",
                started.elapsed().as_millis()
            ));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(SENTENCE);
            ui.label(DETAIL);
            if ui.button("Add a note").clicked() {
                say("add note");
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for r in &rows {
                    ui.label(r);
                }
            });
        });
    })
    .map_err(|e| e.to_string())
}

fn main() {
    let result = if std::env::args().any(|a| a == "--window") {
        window()
    } else {
        tray::run(Shell { window: None })
    };
    if let Err(e) = result {
        say(&format!("failed: {e}"));
        std::process::exit(1);
    }
}
