//! The window process. It draws, and asks the tray for everything else: engine
//! requests go out on standard output, replies and events come in on standard
//! input. When its input ends the tray wants it gone, so it closes.

mod fonts;
mod home;
mod link;
mod theme;
mod widgets;

use eframe::egui::{self, ViewportCommand};
use kibiina_desktop_core::client::Incoming;
use kibiina_desktop_core::sentence::Status;
use kibiina_desktop_core::words::{self, Lang};
use kibiina_engine::json::Json;

use link::{Link, Tag};
use theme::Palette;

/// What the tray told the window at the start.
#[derive(Default)]
pub struct Told {
    pub lang: Lang,
    pub autostart: bool,
    pub may_autostart: bool,
    pub has_tray: bool,
    pub told_still_running: bool,
    pub key_lost: bool,
    pub unsent_since_ms: Option<u64>,
}

/// A question over the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Quit,
    StillRunning,
    KeepRunning,
}

struct Window {
    link: Link,
    told: Told,
    /// `None` until the first answer.
    status: Option<Status>,
    /// The last thing that went wrong, said once.
    error: Option<String>,
    sheet: Option<Sheet>,
    closing: bool,
}

impl Window {
    fn say(&self, key: &str) -> String {
        words::say(self.told.lang, key, &[])
    }

    fn ask_status(&mut self) {
        if !self.link.client.is_waiting_for(&Tag::Status) {
            self.link
                .ask("circle.status", Json::Obj(Vec::new()), Tag::Status);
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        self.closing = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn take_input(&mut self, ctx: &egui::Context) {
        while let Some(line) = self.link.next() {
            match line {
                Some(line) => {
                    if let Some(incoming) = self.link.client.take(&line) {
                        self.got(ctx, incoming);
                    }
                }
                // The tray is gone or wants this window gone.
                None => self.close(ctx),
            }
        }
    }

    fn got(&mut self, ctx: &egui::Context, incoming: Incoming<Tag>) {
        match incoming {
            Incoming::Host(v) => self.tray_said(ctx, &v),
            Incoming::Reply {
                tag: Tag::Status,
                result,
                ..
            } => match result {
                Ok(v) => self.status = Some(Status::read(&v)),
                Err((code, _)) => self.error = Some(code),
            },
            Incoming::Reply {
                tag: Tag::Send,
                result,
                ..
            } => self.error = result.err().map(|(code, _)| code),
            Incoming::Reply { result, .. } => {
                if let Err((code, _)) = result {
                    self.error = Some(code);
                }
            }
            Incoming::Event { name, .. } => {
                if matches!(
                    name.as_str(),
                    "status.changed" | "sync.done" | "records.changed" | "data.used"
                ) {
                    self.ask_status();
                }
            }
        }
    }

    fn tray_said(&mut self, ctx: &egui::Context, v: &Json) {
        let text = |k: &str| v.get(k).and_then(Json::as_str);
        let flag = |k: &str| v.get(k).and_then(Json::as_bool).unwrap_or(false);
        match text("host") {
            Some("prefs") => {
                self.told = Told {
                    lang: text("lang").and_then(Lang::from_code).unwrap_or_default(),
                    autostart: flag("autostart"),
                    may_autostart: flag("may_autostart"),
                    has_tray: flag("has_tray"),
                    told_still_running: flag("told_still_running"),
                    key_lost: flag("key_lost"),
                    unsent_since_ms: v
                        .get("unsent_since_ms")
                        .and_then(Json::as_int)
                        .and_then(|n| u64::try_from(n).ok()),
                };
            }
            Some("show") => {
                if text("screen") == Some("quit") {
                    self.sheet = Some(Sheet::Quit);
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            _ => {}
        }
    }

    /// The person pressed the window's close button.
    fn close_wanted(&mut self, ctx: &egui::Context) {
        if self.closing {
            return;
        }
        let ask = match self.sheet {
            Some(Sheet::Quit) => {
                self.link.tell("cancel_quit", Vec::new());
                None
            }
            Some(_) => None,
            None if !self.told.has_tray => Some(Sheet::KeepRunning),
            None if !self.told.told_still_running => Some(Sheet::StillRunning),
            None => None,
        };
        match ask {
            Some(sheet) => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.sheet = Some(sheet);
            }
            None => self.closing = true,
        }
    }

    fn sheet(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.sheet else { return };
        let mut done = false;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("sheet")).show(ctx, |ui| {
            ui.set_width(320.0);
            let (title, main, quiet) = match sheet {
                Sheet::Quit => (
                    "screen.tray.quit_body",
                    "screen.tray.quit",
                    Some("screen.common.cancel"),
                ),
                Sheet::StillRunning => ("screen.tray.still_running", "screen.common.close", None),
                Sheet::KeepRunning => (
                    "screen.tray.keep_running",
                    "screen.common.continue",
                    Some("screen.tray.quit"),
                ),
            };
            ui.label(egui::RichText::new(self.say(title)).size(theme::HEADING));
            ui.add_space(8.0);
            if widgets::main_button(ui, &self.say(main)) {
                done = true;
                match sheet {
                    Sheet::Quit => self.link.tell("quit", Vec::new()),
                    Sheet::StillRunning => {
                        self.told.told_still_running = true;
                        self.link.tell("told_still_running", Vec::new());
                        close = true;
                    }
                    Sheet::KeepRunning => close = true,
                }
            }
            if let Some(quiet) = quiet
                && widgets::quiet_button(ui, &self.say(quiet))
            {
                done = true;
                match sheet {
                    Sheet::Quit => self.link.tell("cancel_quit", Vec::new()),
                    Sheet::KeepRunning => self.link.tell("quit", Vec::new()),
                    Sheet::StillRunning => {}
                }
            }
        });
        if done {
            self.sheet = None;
        }
        if close {
            self.close(ctx);
        }
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.take_input(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            self.close_wanted(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let p = Palette::now(ui);
        egui::Frame::new()
            .fill(p.bg)
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        widgets::column(ui, |ui| home::show(self, ui));
                    });
            });
        let ctx = ui.ctx().clone();
        self.sheet(&ctx);
    }
}

pub fn run(id_base: i64) -> Result<(), String> {
    let fonts = fonts::system()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kibiina")
            .with_inner_size([480.0, 720.0])
            .with_min_inner_size([360.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kibiina",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts);
            theme::apply(&cc.egui_ctx);
            let link = Link::start(id_base, cc.egui_ctx.clone());
            let mut window = Window {
                link,
                told: Told::default(),
                status: None,
                error: None,
                sheet: None,
                closing: false,
            };
            window.link.tell("ready", Vec::new());
            window.ask_status();
            Ok(Box::new(window))
        }),
    )
    .map_err(|e| format!("the window could not open: {e}"))
}
