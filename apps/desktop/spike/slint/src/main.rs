//! Slint with its software renderer and its own tray icon, in one process. The
//! window is built when asked for and dropped when closed.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use slint::ComponentHandle;
use spike_common::{DETAIL, ICON_SIDE, SENTENCE, Script, icon_rgba, records, say};

slint::slint! {
    #[edition = "1.19"]
    import { Button, ListView, VerticalBox } from "std-widgets.slint";

    export component Home inherits Window {
        title: "Kibiina";
        preferred-width: 420px;
        preferred-height: 640px;
        in property <string> sentence;
        in property <string> detail;
        in property <[string]> rows;
        callback add-note();
        VerticalBox {
            Text { text: root.sentence; font-size: 22px; }
            Text { text: root.detail; wrap: word-wrap; }
            Button { text: "Add a note"; clicked => { root.add-note(); } }
            ListView {
                for row in root.rows: Text { text: row; height: 28px; }
            }
        }
    }

    export component Tray inherits SystemTrayIcon {
        in property <image> picture;
        in property <string> sentence;
        callback open();
        callback sync();
        callback pause();
        callback quit();
        icon: root.picture;
        tooltip: "Kibiina";
        Menu {
            MenuItem { title: root.sentence; enabled: false; }
            MenuItem { title: "Sync now"; activated => { root.sync(); } }
            MenuItem { title: "Open"; activated => { root.open(); } }
            MenuItem { title: "Pause"; activated => { root.pause(); } }
            MenuSeparator {}
            MenuItem { title: "Quit"; activated => { root.quit(); } }
        }
    }
}

type Window_ = Rc<RefCell<Option<Home>>>;

fn open(slot: &Window_) {
    if slot.borrow().is_some() {
        return;
    }
    let started = Instant::now();
    let Ok(home) = Home::new() else {
        say("no window");
        return;
    };
    home.set_sentence(SENTENCE.into());
    home.set_detail(DETAIL.into());
    let rows: Vec<slint::SharedString> = records().iter().map(Into::into).collect();
    home.set_rows(Rc::new(slint::VecModel::from(rows)).into());
    home.on_add_note(|| say("add note"));
    let drawn = std::cell::Cell::new(false);
    let _ = home.window().set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering) && !drawn.replace(true) {
            say(&format!(
                "window drawn after {} ms",
                started.elapsed().as_millis()
            ));
        }
    });
    // Closing by the title bar drops it too, once this turn of the loop ends.
    let weak = Rc::downgrade(slot);
    home.window().on_close_requested(move || {
        let weak = weak.clone();
        slint::Timer::single_shot(Default::default(), move || {
            if let Some(slot) = weak.upgrade() {
                close(&slot);
            }
        });
        slint::CloseRequestResponse::HideWindow
    });
    match home.show() {
        Ok(()) => say("window open"),
        Err(e) => say(&format!("no window: {e}")),
    }
    *slot.borrow_mut() = Some(home);
}

fn close(slot: &Window_) {
    if let Some(home) = slot.borrow_mut().take() {
        let _ = home.hide();
        say("window closed");
    }
}

fn run() -> Result<(), slint::PlatformError> {
    let tray = Tray::new()?;
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(ICON_SIDE, ICON_SIDE);
    pixels.make_mut_bytes().copy_from_slice(&icon_rgba());
    tray.set_picture(slint::Image::from_rgba8(pixels));
    tray.set_sentence(SENTENCE.into());

    let slot: Window_ = Rc::default();
    let s = slot.clone();
    tray.on_open(move || open(&s));
    tray.on_sync(|| say("menu: sync"));
    tray.on_pause(|| say("menu: pause"));
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    let script = Script::from_env();
    if let Some(at) = script.open_at {
        let s = slot.clone();
        slint::Timer::single_shot(at, move || open(&s));
    }
    if let Some(at) = script.close_at {
        let s = slot.clone();
        slint::Timer::single_shot(at, move || close(&s));
    }
    say("ready");
    slint::run_event_loop_until_quit()
}

fn main() {
    if let Err(e) = run() {
        say(&format!("failed: {e}"));
        std::process::exit(1);
    }
}
