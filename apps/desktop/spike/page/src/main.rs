//! No window toolkit at all: a tray icon, and a page served to the browser the
//! computer already has. The server here is the least that measures fairly. It
//! is not the hardening a real one would need.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;

use spike_common::{DETAIL, SENTENCE, records, say, tray};

fn page() -> String {
    let rows: String = records().iter().map(|r| format!("<li>{r}</li>")).collect();
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'>\
         <title>Kibiina</title><style>body{{font:16px system-ui;max-width:26em;margin:1em auto}}</style>\
         <h1>{SENTENCE}</h1><p>{DETAIL}</p><button>Add a note</button><ul>{rows}</ul>"
    )
}

fn serve(listener: TcpListener, path: String) {
    let body = page();
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let mut line = String::new();
        let mut reader = BufReader::new(&mut s);
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let mut rest = String::new();
        while reader.read_line(&mut rest).is_ok_and(|n| n > 2) {
            rest.clear();
        }
        let reply = if line.split(' ').nth(1) == Some(path.as_str()) {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        } else {
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        };
        let _ = s.write_all(reply.as_bytes());
    }
}

struct Shell {
    url: String,
}

impl tray::Shell for Shell {
    fn open(&mut self) {
        say(&format!("page at {}", self.url));
        if std::env::var_os("SPIKE_NO_BROWSER").is_some() {
            return;
        }
        let mut c = if cfg!(target_os = "macos") {
            Command::new("open")
        } else if cfg!(windows) {
            let mut c = Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        } else {
            Command::new("xdg-open")
        };
        if let Err(e) = c.arg(&self.url).spawn() {
            say(&format!("no browser: {e}"));
        }
    }

    // The browser tab is the person's to close.
    fn close(&mut self) {}
}

fn main() {
    let result = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| e.to_string())
        .and_then(|listener| {
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            // A real app would draw this from the system's random source.
            let path = format!("/spike-{}", std::process::id());
            let url = format!("http://127.0.0.1:{port}{path}");
            std::thread::spawn(move || serve(listener, path));
            tray::run(Shell { url })
        });
    if let Err(e) = result {
        say(&format!("failed: {e}"));
        std::process::exit(1);
    }
}
