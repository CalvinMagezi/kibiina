//! Open a circle app in the person's own web browser (ADR-0058).
//!
//! The address carries a one-time ticket. It is never put on a command line,
//! where other users of the computer can read it: it goes into a page of this
//! person's own, and the browser is asked to open that file.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The page that sends the browser on, or `None` for any address that is not
/// an app served by this computer.
pub fn redirect_page(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    let (port, ticket) = rest.split_once("/#kibiina=")?;
    port.parse::<u16>().ok()?;
    if ticket.is_empty() || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // Nothing in a checked address can end the quotes it sits in.
    Some(format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"refresh\" content=\"0;url={url}\">\n\
         <title>Kibiina</title>\n"
    ))
}

/// Write the page into `folder`, for this person only.
pub fn write_redirect(folder: &Path, url: &str) -> std::io::Result<PathBuf> {
    let page = redirect_page(url).ok_or(std::io::ErrorKind::InvalidInput)?;
    let path = folder.join("open-app.html");
    kibiina_sync::private::create(&path)?.write_all(page.as_bytes())?;
    Ok(path)
}

/// Ask the system to open a file with whatever opens files of its kind.
pub fn open(page: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        // By its full path, so that a program of the same name is not run.
        let root = std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?;
        Command::new(PathBuf::from(root).join("explorer.exe"))
    } else {
        Command::new("xdg-open")
    };
    let mut child = command.arg(page).spawn()?;
    // Collect it when it ends, so that it does not linger.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_app_on_this_computer_is_opened() {
        let url = format!("http://127.0.0.1:8787/#kibiina={}", "0a".repeat(32));
        assert!(redirect_page(&url).unwrap().contains(&url));
        for bad in [
            "https://example.com/",
            "http://127.0.0.1:8787/",
            "http://127.0.0.1:8787/#kibiina=",
            "http://127.0.0.1:8787@example.com/#kibiina=00",
            "http://127.0.0.1:8787/#kibiina=00\"><script>",
            "http://127.0.0.1:x/#kibiina=00",
        ] {
            assert_eq!(redirect_page(bad), None, "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_page_is_for_this_person_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kibiina-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = "http://127.0.0.1:8787/#kibiina=00";
        let path = write_redirect(&dir, url).unwrap();
        // A second time over the first.
        let path = write_redirect(&dir, url).map(|_| path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
