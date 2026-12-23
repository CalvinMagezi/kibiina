//! The window's two pipes.

use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use eframe::egui;

pub struct Link {
    lines: Receiver<Option<String>>,
}

impl Link {
    /// Read standard input on a thread and wake the window for each line.
    pub fn start(ctx: egui::Context) -> Self {
        let (tx, lines) = channel();
        thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(Some(line)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            let _ = tx.send(None);
            ctx.request_repaint();
        });
        Self { lines }
    }

    pub fn next(&mut self) -> Option<Option<String>> {
        self.lines.try_recv().ok()
    }

    pub fn write(line: &str) {
        let mut out = std::io::stdout().lock();
        // A tray that is gone also ends our input, which closes the window.
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    }
}
