//! A tray or menu bar icon on a bare winit loop. No window, no renderer, and
//! the loop sleeps until something happens.

use std::time::Instant;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::WindowId;

use crate::{ICON_SIDE, SENTENCE, Script, icon_rgba, say};

/// What a shell does when the menu or the script asks.
pub trait Shell {
    fn open(&mut self);
    fn close(&mut self);
}

struct App<S: Shell> {
    shell: S,
    tray: Option<TrayIcon>,
    start: Instant,
    script: Script,
}

impl<S: Shell> App<S> {
    fn build_tray(&mut self) {
        let menu = Menu::new();
        let built = menu
            .append_items(&[
                &MenuItem::with_id("status", SENTENCE, false, None),
                &MenuItem::with_id("sync", "Sync now", true, None),
                &MenuItem::with_id("open", "Open", true, None),
                &MenuItem::with_id("pause", "Pause", true, None),
                &PredefinedMenuItem::separator(),
                &MenuItem::with_id("quit", "Quit", true, None),
            ])
            .map_err(|e| e.to_string())
            .and_then(|()| {
                let icon = Icon::from_rgba(icon_rgba(), ICON_SIDE, ICON_SIDE)
                    .map_err(|e| e.to_string())?;
                TrayIconBuilder::new()
                    .with_menu(Box::new(menu))
                    .with_icon(icon)
                    .with_tooltip("Kibiina")
                    .build()
                    .map_err(|e| e.to_string())
            });
        match built {
            Ok(t) => {
                self.tray = Some(t);
                say("tray shown");
            }
            // Some desktops have no tray. Say so and keep running.
            Err(e) => say(&format!("no tray: {e}")),
        }
    }

    fn schedule(&mut self, el: &ActiveEventLoop) {
        let now = self.start.elapsed();
        if self.script.open_at.is_some_and(|t| now >= t) {
            self.script.open_at = None;
            self.shell.open();
        }
        if self.script.close_at.is_some_and(|t| now >= t) {
            self.script.close_at = None;
            self.shell.close();
        }
        let next = [self.script.open_at, self.script.close_at]
            .into_iter()
            .flatten()
            .min();
        el.set_control_flow(match next {
            Some(t) => ControlFlow::WaitUntil(self.start + t),
            None => ControlFlow::Wait,
        });
    }
}

impl<S: Shell> ApplicationHandler<String> for App<S> {
    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init {
            self.build_tray();
        }
        self.schedule(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, id: String) {
        match id.as_str() {
            "open" => self.shell.open(),
            "quit" => el.exit(),
            other => say(&format!("menu: {other}")),
        }
    }

    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

/// Show the icon and run until Quit.
pub fn run<S: Shell>(shell: S) -> Result<(), String> {
    let mut builder = EventLoop::<String>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let el = builder.build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = proxy.send_event(e.id.0);
    })));
    let mut app = App {
        shell,
        tray: None,
        start: Instant::now(),
        script: Script::from_env(),
    };
    say("ready");
    el.run_app(&mut app).map_err(|e| e.to_string())
}
