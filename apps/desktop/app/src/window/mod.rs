//! The window process. It draws, and asks the tray for everything else: engine
//! requests go out on standard output, replies and events come in on standard
//! input. When its input ends the tray wants it gone, so it closes.

mod app;
mod fonts;
mod format;
mod link;
mod picker;
mod screens;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;

use eframe::egui::{self, ViewportCommand};

use app::App;
use link::Link;

struct Window {
    app: App,
    link: Link,
}

impl Window {
    fn send(&mut self) {
        for line in self.app.cx.out.drain(..) {
            Link::write(&line);
        }
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Some(line) = self.link.next() {
            match line {
                Some(line) => self.app.receive(ctx, &line),
                // The tray is gone or wants this window gone.
                None => {
                    self.app.closing = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.app.close_wanted() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        self.send();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.app.draw(ui);
        self.send();
    }
}

pub fn run(id_base: i64) -> Result<(), String> {
    let fonts = fonts::system()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kibiina")
            .with_inner_size([600.0, 720.0])
            .with_min_inner_size([440.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kibiina",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts);
            theme::apply(&cc.egui_ctx);
            let link = Link::start(cc.egui_ctx.clone());
            let app = App::new(id_base, Box::new(picker::System));
            Ok(Box::new(Window { app, link }))
        }),
    )
    .map_err(|e| format!("the window could not open: {e}"))
}
