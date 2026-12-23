//! Start the app when the person signs in: a LaunchAgent on macOS, the `Run`
//! key on Windows, an autostart file elsewhere. Per user, no admin rights.

use std::io;
use std::path::Path;

/// Passed by the system at sign in, so no window opens.
pub const BACKGROUND: &str = "--background";

/// The name the system knows the app by.
pub const ID: &str = "org.kibiina.app";

/// A path that will not be there next time: a mounted disk image, or the copy
/// macOS runs a downloaded app from until it is moved.
pub fn is_temporary(exe: &Path) -> bool {
    let p = exe.to_string_lossy();
    cfg!(target_os = "macos") && (p.starts_with("/Volumes/") || p.contains("/AppTranslocation/"))
}

#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn launch_agent(exe: &str) -> String {
    let exe = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\"><dict>\n\
<key>Label</key><string>{ID}</string>\n\
<key>ProgramArguments</key><array><string>{exe}</string><string>{BACKGROUND}</string></array>\n\
<key>RunAtLoad</key><true/>\n\
<key>LimitLoadToSessionType</key><string>Aqua</string>\n\
</dict></plist>\n"
    )
}

#[cfg_attr(not(any(test, windows)), allow(dead_code))]
fn run_value(exe: &str) -> String {
    format!("\"{exe}\" {BACKGROUND}")
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn desktop_entry(exe: &str) -> String {
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=Kibiina\nExec=\"{exe}\" {BACKGROUND}\nTerminal=false\n"
    )
}

fn text(exe: &Path) -> io::Result<&str> {
    exe.to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path is not text"))
}

#[cfg(unix)]
fn file() -> io::Result<std::path::PathBuf> {
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
    Ok(if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents")
            .join(format!("{ID}.plist"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("autostart/kibiina.desktop")
    })
}

#[cfg(unix)]
pub fn set(on: bool, exe: &Path) -> io::Result<()> {
    let path = file()?;
    if !on {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let exe = text(exe)?;
    let body = if cfg!(target_os = "macos") {
        launch_agent(exe)
    } else {
        desktop_entry(exe)
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, body)
}

#[cfg(unix)]
pub fn is_on() -> bool {
    file().is_ok_and(|p| p.exists())
}

#[cfg(windows)]
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
pub fn set(on: bool, exe: &Path) -> io::Result<()> {
    let key = windows_registry::CURRENT_USER
        .create(RUN)
        .map_err(io::Error::other)?;
    if on {
        key.set_string("Kibiina", run_value(text(exe)?))
            .map_err(io::Error::other)
    } else if key.get_string("Kibiina").is_ok() {
        key.remove_value("Kibiina").map_err(io::Error::other)
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub fn is_on() -> bool {
    windows_registry::CURRENT_USER
        .open(RUN)
        .and_then(|k| k.get_string("Kibiina"))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_odd_letters_are_written_safely() {
        let plist = launch_agent("/Applications/A & <B>/Kibiina.app/Contents/MacOS/kibiina-app");
        assert!(plist.contains("A &amp; &lt;B&gt;"));
        assert!(plist.contains("<string>--background</string>"));
        assert_eq!(
            run_value(r"C:\Programs\Example Name\kibiina-app.exe"),
            r#""C:\Programs\Example Name\kibiina-app.exe" --background"#
        );
        assert!(desktop_entry(r#"/opt/a"b"#).contains(r#"Exec="/opt/a\"b" --background"#));
    }
}
