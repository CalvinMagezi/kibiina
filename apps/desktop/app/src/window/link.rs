//! The window's two pipes.

use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use eframe::egui;
use kibiina_desktop_core::client::Client;
use kibiina_desktop_core::relay;
use kibiina_engine::json::Json;

/// What a request was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Status,
    Send,
    Other,
}

pub struct Link {
    pub client: Client<Tag>,
    lines: Receiver<Option<String>>,
}

impl Link {
    /// Read standard input on a thread and wake the window for each line.
    pub fn start(id_base: i64, ctx: egui::Context) -> Self {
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
        Self {
            client: Client::new(id_base),
            lines,
        }
    }

    pub fn next(&mut self) -> Option<Option<String>> {
        self.lines.try_recv().ok()
    }

    fn write(line: &str) {
        let mut out = std::io::stdout().lock();
        // A tray that is gone also ends our input, which closes the window.
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    }

    pub fn ask(&mut self, cmd: &str, params: Json, tag: Tag) {
        let (_, line) = self.client.request(cmd, params, tag);
        Self::write(&line);
    }

    /// A word to the tray itself.
    pub fn tell(&self, host: &str, mut fields: Vec<(&str, Json)>) {
        fields.insert(0, ("host", Json::str(host)));
        Self::write(&relay::object(fields).to_string());
    }
}
