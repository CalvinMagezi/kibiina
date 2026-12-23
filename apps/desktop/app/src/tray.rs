//! The tray process: the icon and its menu, the engine, and the window it
//! starts when asked. It never loads the graphics stack. What to do is decided
//! in `kibiina_desktop_core::supervisor`; this file does it.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kibiina_desktop_core::engine::Engine;
use kibiina_desktop_core::keys::{self, KeyStore};
use kibiina_desktop_core::paths::Dirs;
use kibiina_desktop_core::prefs::Prefs;
use kibiina_desktop_core::supervisor::{
    Effect, Event, Menu, Setup, Supervisor, TrayIcon as Kind, TrayView,
};
use kibiina_desktop_core::words::Lang;
use kibiina_desktop_core::{autostart, instance, system};
use kibiina_engine::serve::Options;
use tray_icon::menu::{Menu as TrayMenu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::icon;

/// How often the app looks at the clock, to notice sleep.
const TICK: Duration = Duration::from_secs(60);
/// A crashed app starts again at most this many times in a row.
const CRASHES: i64 = 3;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(any(windows, target_os = "macos"))]
fn key_store(dirs: &Dirs) -> impl KeyStore + use<> {
    keys::SystemKeys {
        account: dirs.home().to_string_lossy().into_owned(),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn key_store(_: &Dirs) -> impl KeyStore + use<> {
    keys::NoKeys
}

pub fn run(background: bool, crashes: i64) -> Result<(), String> {
    let dirs = Dirs::from_env(|n| std::env::var_os(n)).ok_or("no folder for this user")?;
    let mut claimed = instance::claim(&dirs).map_err(|e| e.to_string())?;
    // After a crash the old process may still be on its way out.
    for _ in 0..50 {
        if claimed.is_some() || crashes == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        claimed = instance::claim(&dirs).map_err(|e| e.to_string())?;
    }
    let Some(_instance) = claimed else {
        if !background {
            instance::knock(&dirs).map_err(|e| format!("the app is already running: {e}"))?;
        }
        return Ok(());
    };
    restart_after_a_crash(crashes);

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut builder = EventLoop::<Message>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        // In the menu bar, not the Dock.
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let event_loop = builder.build().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();

    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let item = match e.id.0.as_str() {
            "send" => Menu::SendNow,
            "open" => Menu::Open,
            "pause" => Menu::PauseResume,
            "quit" => Menu::Quit,
            _ => return,
        };
        send(&menu_proxy, Event::Menu(item));
    })));
    // On Windows a left click opens, as tray icons do there. On a Mac a click
    // shows the menu.
    if cfg!(windows) {
        let click_proxy = proxy.clone();
        tray_icon::TrayIconEvent::set_event_handler(Some(move |e| {
            if let tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = e
            {
                send(&click_proxy, Event::Menu(Menu::Open));
            }
        }));
    }

    let knock_proxy = proxy.clone();
    if let Err(e) = instance::listen(&dirs, move || send(&knock_proxy, Event::OpenRequested)) {
        eprintln!("kibiina-app: a second start will not be heard: {e}");
    }
    let tick_proxy = proxy.clone();
    thread::spawn(move || watch_the_clock(&tick_proxy));

    let mut app = App {
        dirs,
        exe,
        proxy,
        background,
        supervisor: None,
        engine: None,
        engine_generation: 0,
        window: None,
        tray: None,
        shown: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}

/// A panic anywhere in this process stops syncing: start again, a few times.
fn restart_after_a_crash(crashes: i64) {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        if crashes < CRASHES
            && let Ok(exe) = std::env::current_exe()
        {
            let _ = Command::new(exe)
                .arg("--background")
                .args(["--after-crash", &(crashes + 1).to_string()])
                .spawn();
        }
        std::process::exit(101);
    }));
}

fn watch_the_clock(proxy: &EventLoopProxy<Message>) {
    let mut wall = SystemTime::now();
    let mut steady = Instant::now();
    loop {
        thread::sleep(TICK);
        // A sleeping computer stops one clock or both: either way far more
        // than a minute has passed.
        let gap = wall.elapsed().unwrap_or_default().max(steady.elapsed());
        wall = SystemTime::now();
        steady = Instant::now();
        send(
            proxy,
            Event::Tick {
                woke: gap > TICK * 3,
            },
        );
    }
}

/// An event, and for the engine's the run it came from.
struct Message {
    engine: Option<u64>,
    event: Event,
}

fn send(proxy: &EventLoopProxy<Message>, event: Event) {
    // Fails only when the app is closing.
    let _ = proxy.send_event(Message {
        engine: None,
        event,
    });
}

struct Window {
    /// Lines for its input. Dropping it ends the input, and the window closes.
    input: Sender<String>,
}

struct Tray {
    icon: TrayIcon,
    status: MenuItem,
    send: MenuItem,
    open: MenuItem,
    pause: MenuItem,
    quit: MenuItem,
}

struct App {
    dirs: Dirs,
    exe: PathBuf,
    proxy: EventLoopProxy<Message>,
    background: bool,
    supervisor: Option<Supervisor>,
    engine: Option<Engine>,
    engine_generation: u64,
    window: Option<Window>,
    tray: Option<Tray>,
    shown: Option<TrayView>,
}

impl App {
    fn begin(&mut self, event_loop: &ActiveEventLoop) {
        self.tray = match build_tray() {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("kibiina-app: no tray here: {e}");
                None
            }
        };
        let prefs = Prefs::read(&self.dirs.prefs());
        let store = key_store(&self.dirs);
        let wrap = keys::wrap_key(&store, kibiina_node::keyseal::is_sealed(&self.dirs.home()));
        eprintln!("kibiina-app: device key: {wrap:?}");
        let has_tray = self.tray.is_some();
        let mut supervisor = Supervisor::new(Setup {
            prefs,
            wrap,
            system_lang: system::locale().map_or_else(Lang::default, |l| Lang::from_locale(&l)),
            autostart_on: autostart::is_on(),
            may_autostart: !autostart::is_temporary(&self.exe),
            has_tray,
            home: self.dirs.home(),
        });
        if let Err(e) = self.start_engine() {
            eprintln!("kibiina-app: could not start the engine: {e}");
            event_loop.exit();
            return;
        }
        let mut effects = supervisor.start(now_ms());
        // Started by the person: show the window. With no tray the window is
        // the only way in.
        if !self.background || !has_tray {
            effects.extend(supervisor.handle(Event::OpenRequested, now_ms()));
        }
        self.supervisor = Some(supervisor);
        self.apply(event_loop, effects);
    }

    fn start_engine(&mut self) -> std::io::Result<()> {
        self.engine_generation += 1;
        let generation = self.engine_generation;
        let proxy = self.proxy.clone();
        let options = Options::new(&self.dirs.home(), env!("CARGO_PKG_VERSION"));
        self.engine = Some(Engine::start(options, move |line| {
            let _ = proxy.send_event(Message {
                engine: Some(generation),
                event: Event::Engine(line),
            });
        })?);
        Ok(())
    }

    fn handle(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let Some(s) = &mut self.supervisor else {
            return;
        };
        let effects = s.handle(event, now_ms());
        self.apply(event_loop, effects);
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::ToEngine(line) => {
                    if let Some(e) = &mut self.engine {
                        e.send(&line);
                    }
                }
                Effect::ToWindow(line) => {
                    if let Some(w) = &self.window {
                        let _ = w.input.send(line);
                    }
                }
                Effect::OpenWindow {
                    generation,
                    id_base,
                } => match self.open_window(generation, id_base) {
                    Ok(w) => self.window = Some(w),
                    Err(e) => {
                        eprintln!("kibiina-app: no window: {e}");
                        self.handle(event_loop, Event::WindowFailed);
                    }
                },
                Effect::CloseWindow => self.window = None,
                Effect::Tray(view) => self.show(view),
                Effect::SetAutostart(on) => {
                    if let Err(e) = autostart::set(on, &self.exe) {
                        eprintln!("kibiina-app: could not set start at sign in: {e}");
                    }
                }
                Effect::SavePrefs(p) => {
                    if let Err(e) = p.write(&self.dirs.prefs()) {
                        eprintln!("kibiina-app: could not keep the choices: {e}");
                    }
                }
                Effect::RestartEngine => {
                    self.engine = None;
                    if let Err(e) = self.start_engine() {
                        eprintln!("kibiina-app: could not start the engine again: {e}");
                    }
                }
                Effect::Quit => {
                    self.window = None;
                    // Waits for the engine to finish what it is writing.
                    if let Some(e) = self.engine.take() {
                        e.stop();
                    }
                    self.tray = None;
                    event_loop.exit();
                }
            }
        }
    }

    fn open_window(&self, generation: i64, id_base: i64) -> std::io::Result<Window> {
        let mut child = Command::new(&self.exe)
            .args(["--window", "--id-base", &id_base.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        let output = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        // Writing from a thread of its own: a stuck window never stops the tray.
        let (tx, rx) = channel::<String>();
        thread::spawn(move || {
            for line in rx {
                if writeln!(input, "{line}")
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                send(
                    &proxy,
                    Event::Window {
                        generation,
                        line: Some(line),
                    },
                );
            }
            let _ = child.wait();
            send(
                &proxy,
                Event::Window {
                    generation,
                    line: None,
                },
            );
        });
        Ok(Window { input: tx })
    }

    fn show(&mut self, view: TrayView) {
        if self.shown.as_ref() == Some(&view) {
            return;
        }
        let Some(tray) = &self.tray else { return };
        tray.status.set_text(&view.status);
        tray.send.set_text(&view.send);
        tray.send.set_enabled(view.can_send);
        tray.open.set_text(&view.open);
        tray.pause.set_text(&view.pause);
        tray.pause.set_enabled(view.can_send);
        tray.quit.set_text(&view.quit);
        let _ = tray
            .icon
            .set_tooltip(Some(format!("Kibiina: {}", view.status)));
        if self.shown.as_ref().map(|v| v.icon) != Some(view.icon)
            && let Ok(i) = icon_of(view.icon)
        {
            #[cfg(target_os = "macos")]
            let _ = tray.icon.set_icon_templated(Some(i));
            #[cfg(not(target_os = "macos"))]
            let _ = tray.icon.set_icon(Some(i));
        }
        self.shown = Some(view);
    }
}

fn icon_of(kind: Kind) -> Result<Icon, String> {
    // A Mac paints a template icon itself. Elsewhere pick what shows on the
    // taskbar.
    let colour = if cfg!(target_os = "macos") || system::light_taskbar() {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    Icon::from_rgba(icon::rgba(kind, icon::SIDE, colour), icon::SIDE, icon::SIDE)
        .map_err(|e| e.to_string())
}

fn build_tray() -> Result<Tray, String> {
    let status = MenuItem::with_id("status", "Kibiina", false, None);
    let send = MenuItem::with_id("send", "...", false, None);
    let open = MenuItem::with_id("open", "...", true, None);
    let pause = MenuItem::with_id("pause", "...", false, None);
    let quit = MenuItem::with_id("quit", "...", true, None);
    let menu = TrayMenu::new();
    menu.append_items(&[
        &status,
        &PredefinedMenuItem::separator(),
        &send,
        &open,
        &pause,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .map_err(|e| e.to_string())?;
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(!cfg!(windows))
        .with_tooltip("Kibiina");
    let first = icon_of(Kind::Fine)?;
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(first);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(first);
    Ok(Tray {
        icon: builder.build().map_err(|e| e.to_string())?,
        status,
        send,
        open,
        pause,
        quit,
    })
}

impl ApplicationHandler<Message> for App {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        // macOS needs the loop running before an icon can be made.
        if cause == StartCause::Init {
            self.begin(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        // Lines of an engine that was replaced are old news.
        if message.engine.is_none_or(|g| g == self.engine_generation) {
            self.handle(event_loop, message.event);
        }
    }

    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}
