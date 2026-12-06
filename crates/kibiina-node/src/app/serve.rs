//! Run the installed version from the device's own storage (ADR-0034).
//!
//! A page from `http://127.0.0.1` or `http://localhost` is a secure context in
//! every current browser, so a service worker, `crypto.subtle` and "add to
//! home screen" work with no certificate and no outside host. That answers
//! BRIEF-04's question about a page served on the local network, for devices
//! that can run the command (a laptop, a phone with Termux). A device with only
//! a browser cannot use this road (G-232).
//!
//! The server is as small as it can be. It answers GET and HEAD only, binds
//! the loopback address only, checks the `Host` header (so a web page cannot
//! reach it through DNS rebinding, as in G-060), serves a path only if the
//! signed list names it, and hashes each file again before it sends it. A file
//! changed on the disk is refused with a 500, never served.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::install::{Installed, Installer, Refusal};

const MAX_HEAD: usize = 16 << 10;
const MAX_CONNECTIONS: usize = 16;
/// The page may run only scripts that are files of the signed release (no
/// inline script, no `eval`), so text from another device that reaches the page
/// as HTML cannot run. Styles may be inline, pictures may be data or blob
/// addresses (photos of records), and the page may talk to a store or hub over
/// the network. The signed list cannot carry its own policy yet (G-241).
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' http: https:; \
object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

struct Shared {
    root: PathBuf,
    app: String,
    port: u16,
    stop: AtomicBool,
    open: AtomicUsize,
    cache: Mutex<Option<(Vec<u8>, Installed)>>,
}

/// A running server. Dropping it stops it.
pub struct Server {
    shared: Arc<Shared>,
    addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
}

impl Server {
    /// Start on `127.0.0.1:port` (0 picks a free port).
    pub fn start(root: PathBuf, app: &str, port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            root,
            app: app.to_string(),
            port: addr.port(),
            stop: AtomicBool::new(false),
            open: AtomicUsize::new(0),
            cache: Mutex::new(None),
        });
        let s = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            while !s.stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        if s.open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                            s.open.fetch_sub(1, Ordering::SeqCst);
                            continue; // too many at once: drop it
                        }
                        let s2 = Arc::clone(&s);
                        std::thread::spawn(move || {
                            let _ = handle(&s2, conn);
                            s2.open.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        });
        Ok(Self {
            shared,
            addr,
            handle: Some(handle),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Wait until stopped (for the command, which runs until it is killed).
    pub fn wait(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn reply(
    conn: &mut TcpStream,
    code: u16,
    why: &str,
    extra: &[(&str, String)],
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let mut out = format!(
        "HTTP/1.1 {code} {why}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-cache\r\n",
        body.len()
    );
    for (k, v) in extra {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    conn.write_all(out.as_bytes())?;
    if !head_only {
        conn.write_all(body)?;
    }
    conn.flush()
}

/// The running version, read again only when the `state` file changed.
fn running(s: &Shared) -> Result<Option<Installed>, Refusal> {
    let inst = Installer::open(&s.root, &s.app)?;
    let state = std::fs::read(s.root.join(&s.app).join("state")).unwrap_or_default();
    let mut cache = s.cache.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((seen, i)) = cache.as_ref() {
        if *seen == state {
            return Ok(Some(i.clone()));
        }
    }
    let now = inst.current()?;
    if let Some(i) = &now {
        *cache = Some((state, i.clone()));
    }
    Ok(now)
}

fn handle(s: &Shared, mut conn: TcpStream) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    conn.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > MAX_HEAD {
            return reply(
                &mut conn,
                431,
                "Request Header Fields Too Large",
                &[],
                b"too big",
                false,
            );
        }
        let n = conn.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let (method, target, version) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    if !version.starts_with("HTTP/1.") || parts.next().is_some() {
        return reply(&mut conn, 400, "Bad Request", &[], b"bad request", false);
    }
    let head_only = method == "HEAD";
    if method != "GET" && !head_only {
        return reply(
            &mut conn,
            405,
            "Method Not Allowed",
            &[("Allow", "GET, HEAD".into())],
            b"read only",
            false,
        );
    }
    let host = lines
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("host")
                .then(|| v.trim().to_ascii_lowercase())
        })
        .unwrap_or_default();
    let ok_host =
        host == format!("127.0.0.1:{}", s.port) || host == format!("localhost:{}", s.port);
    if !ok_host {
        return reply(
            &mut conn,
            421,
            "Misdirected Request",
            &[],
            b"wrong host",
            false,
        );
    }
    let path = target.split(['?', '#']).next().unwrap_or("");
    if !path.starts_with('/') || path.contains(['%', '\\']) {
        return reply(&mut conn, 404, "Not Found", &[], b"not found", head_only);
    }
    let inst = match running(s) {
        Ok(Some(i)) => i,
        Ok(None) => {
            return reply(
                &mut conn,
                503,
                "Service Unavailable",
                &[],
                b"no version is installed",
                head_only,
            );
        }
        Err(e) => {
            return reply(
                &mut conn,
                500,
                "Internal Server Error",
                &[],
                e.to_string().as_bytes(),
                head_only,
            );
        }
    };
    let rel = if path == "/" {
        inst.opened.manifest.entry.as_str()
    } else {
        &path[1..]
    };
    let installer = match Installer::open(&s.root, &s.app) {
        Ok(i) => i,
        Err(e) => {
            return reply(
                &mut conn,
                500,
                "Internal Server Error",
                &[],
                e.to_string().as_bytes(),
                head_only,
            );
        }
    };
    match installer.read(&inst, rel) {
        Ok(Some(bytes)) => {
            let mut extra = vec![
                ("Content-Type", content_type(rel).to_string()),
                (
                    "X-Kibiina-Version",
                    inst.opened.manifest.version.to_string(),
                ),
            ];
            if content_type(rel).starts_with("text/html") {
                extra.push(("Content-Security-Policy", CSP.to_string()));
            }
            // A HEAD answer says the file's length and sends no body.
            reply(&mut conn, 200, "OK", &extra, &bytes, head_only)
        }
        Ok(None) => reply(&mut conn, 404, "Not Found", &[], b"not found", head_only),
        Err(e) => reply(
            &mut conn,
            500,
            "Internal Server Error",
            &[],
            e.to_string().as_bytes(),
            head_only,
        ),
    }
}
