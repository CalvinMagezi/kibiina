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
//!
//! Beside the release it serves `kibiina-start.js` and `kibiina-sw.js`
//! (`page.rs`) and takes two words from the page on this device, both POSTs
//! under `/.kibiina/` that name the release: "opening" and "started"
//! (`trial.rs`). They need a header of our own, which a page from another
//! origin cannot send without a preflight this server refuses.
//!
//! None of that holds for a website, whose visitors are strangers. Public
//! serving is a separate road through this server (`public.rs`, ADR-0070).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::install::{Installed, Installer, Refusal};
use super::page::{START_PATH, WORKER_PATH, remove_worker_script, start_script, worker_script};
use super::public;
use super::sandbox::{self, Sandbox};
use super::sealed;
use super::trial::Opening;
use crate::keep::write_atomic;

const MAX_HEAD: usize = 16 << 10;
const MAX_CONNECTIONS: usize = 16;
/// How long a stranger has to send the request head.
const PUBLIC_HEAD_TIME: Duration = Duration::from_secs(10);
/// The page may run only scripts that are files of the signed release (no
/// inline script, no `eval`), so text from another device that reaches the page
/// as HTML cannot run. Styles may be inline, pictures may be data or blob
/// addresses (photos of records), and the page may talk to a store or hub over
/// the network. The signed list cannot carry its own policy yet (G-241).
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' http: https:; \
object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

/// The first port tried for an app.
pub const FIRST_PORT: u16 = 8787;

/// The port this app was last served on.
pub fn remembered_port(root: &Path, app: &str) -> Option<u16> {
    let text = std::fs::read_to_string(root.join(app).join("port")).ok()?;
    text.trim().parse().ok()
}

fn owner_of(root: &Path, port: u16, but: &str) -> Option<String> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|d| d.file_name().into_string().ok())
        .find(|name| name != but && remembered_port(root, name) == Some(port))
}

/// Which port to serve `app` on. A browser takes each port for a separate
/// site, so two apps on one port would share their cached pages and their
/// saved records (G-375). An app keeps the port it had.
pub fn choose_port(root: &Path, app: &str, asked: Option<u16>) -> Result<u16, Refusal> {
    if let Some(port) = asked {
        return match owner_of(root, port, app) {
            Some(other) if port != 0 => Err(Refusal::PortTaken(port, other)),
            _ => Ok(port),
        };
    }
    if let Some(port) = remembered_port(root, app) {
        return Ok(port);
    }
    Ok((FIRST_PORT..=u16::MAX)
        .find(|p| owner_of(root, *p, app).is_none())
        .unwrap_or(FIRST_PORT))
}

/// Keep the port for next time, once it is known to work.
pub fn remember_port(root: &Path, app: &str, port: u16) -> Result<(), Refusal> {
    if port == 0 {
        return Ok(());
    }
    write_atomic(&root.join(app).join("port"), port.to_string().as_bytes())
        .map_err(|e| Refusal::Disk(format!("{e:?}")))
}

pub(super) struct Shared {
    root: PathBuf,
    app: String,
    port: u16,
    stop: AtomicBool,
    open: AtomicUsize,
    cache: Mutex<Option<(Vec<u8>, Installed)>>,
    /// Openings and "started" words are read, changed and written one at a time.
    trial: Mutex<()>,
    /// Set when this server runs the app inside the Kibiina app (ADR-0058).
    sandbox: Option<Arc<Sandbox>>,
    /// Set when visitors are strangers: the host names they may ask for.
    public: Option<Vec<String>>,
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
        Self::serve(root, app, port, None, None)
    }

    /// Serve a website to strangers, for a forwarder on this machine that
    /// ends TLS for `hosts` (ADR-0070). Still the loopback address only.
    pub fn start_public(
        root: PathBuf,
        app: &str,
        port: u16,
        hosts: &[String],
    ) -> std::io::Result<Self> {
        if hosts.is_empty() || !hosts.iter().all(|h| public::is_host_name(h)) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a public host is a lower case name such as example.com, with no port",
            ));
        }
        Self::serve(root, app, port, None, Some(hosts.to_vec()))
    }

    /// The same for an app inside the Kibiina app: no network for its pages,
    /// no service worker, and the bridge to its records (ADR-0058).
    pub fn start_sandboxed(
        root: PathBuf,
        app: &str,
        port: u16,
        sandbox: Arc<Sandbox>,
    ) -> std::io::Result<Self> {
        Self::serve(root, app, port, Some(sandbox), None)
    }

    fn serve(
        root: PathBuf,
        app: &str,
        port: u16,
        sandbox: Option<Arc<Sandbox>>,
        public: Option<Vec<String>>,
    ) -> std::io::Result<Self> {
        let most = if public.is_some() {
            public::MAX_CONNECTIONS
        } else {
            MAX_CONNECTIONS
        };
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
            trial: Mutex::new(()),
            sandbox,
            public,
        });
        let s = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            while !s.stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        // Windows and macOS hand the listener's non-blocking
                        // mode on to the accepted socket, which would make the
                        // read timeout in `handle` do nothing (G-515).
                        if conn.set_nonblocking(false).is_err() {
                            continue;
                        }
                        if s.open.fetch_add(1, Ordering::SeqCst) >= most {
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

pub(super) fn content_type(path: &str) -> &'static str {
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
        "HTTP/1.1 {code} {why}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: origin, same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-cache\r\n",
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
pub(super) fn running(s: &Shared) -> Result<Option<Installed>, Refusal> {
    let inst = Installer::open(&s.root, &s.app)?;
    let mut state = std::fs::read(s.root.join(&s.app).join("state")).unwrap_or_default();
    state.extend(std::fs::read(s.root.join(&s.app).join("trial")).unwrap_or_default());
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

pub(super) fn installer(s: &Shared) -> Result<Installer, Refusal> {
    Installer::open(&s.root, &s.app)
}

fn handle(s: &Shared, mut conn: TcpStream) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    conn.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let began = Instant::now();
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        // A stranger sending a byte at a time may not hold a place for good.
        if s.public.is_some() && began.elapsed() > PUBLIC_HEAD_TIME {
            return Ok(());
        }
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
    let headers: Vec<(String, String)> = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    if let Some(hosts) = &s.public {
        let request = public::Request {
            method,
            target,
            headers: &headers,
        };
        return public::answer(s, hosts, &mut conn, &request);
    }
    let head_only = method == "HEAD";
    let word = match target {
        "/.kibiina/started" | "/.kibiina/starting" if method == "POST" => Some(target),
        _ => None,
    };
    let boxed = s
        .sandbox
        .as_deref()
        .filter(|_| method == "POST" && matches!(target, "/.kibiina/session" | "/.kibiina/call"));
    if method != "GET" && !head_only && word.is_none() && boxed.is_none() {
        return reply(
            &mut conn,
            405,
            "Method Not Allowed",
            &[("Allow", "GET, HEAD".into())],
            b"read only",
            false,
        );
    }
    let host = header("host").unwrap_or_default().to_ascii_lowercase();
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
    let foreign = header("origin").is_some_and(|o| o != format!("http://{host}"));
    if let Some(sandbox) = boxed {
        if foreign {
            return refuse_key(&mut conn);
        }
        if target == "/.kibiina/session" {
            return match header("x-kibiina-ticket").and_then(|t| sandbox.open(t)) {
                Some(key) => reply(&mut conn, 200, "OK", &[], key.as_bytes(), false),
                None => refuse_key(&mut conn),
            };
        }
        if !header("x-kibiina-key").is_some_and(|k| sandbox.knows(k)) {
            return refuse_key(&mut conn);
        }
        let call = header("x-kibiina-call").unwrap_or_default().to_string();
        let length = header("content-length")
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        let start = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map_or(0, |i| i + 4);
        if length > sandbox::MAX_BODY {
            return reply(&mut conn, 413, "Payload Too Large", &[], b"too big", false);
        }
        let mut body = buf[start..].to_vec();
        while body.len() < length {
            let n = conn.read(&mut chunk)?;
            if n == 0 {
                return Ok(());
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body.truncate(length);
        let (status, answer) = sandbox.call(&call, &body);
        let why = if status == 200 { "OK" } else { "Refused" };
        let kind = [("Content-Type", "application/json".to_string())];
        return reply(&mut conn, status, why, &kind, answer.as_bytes(), false);
    }
    if let Some(word) = word {
        // Inside the box only the opened page may say how it did: another
        // program must not confirm a broken version or condemn a good one.
        if let Some(sandbox) = s.sandbox.as_deref() {
            if !header("x-kibiina-key").is_some_and(|k| sandbox.knows(k)) {
                return refuse_key(&mut conn);
            }
        }
        let id =
            header("x-kibiina-release").and_then(|t| kibiina_core::hex::decode_array::<32>(t).ok());
        let (Some(id), false) = (id, foreign) else {
            return reply(
                &mut conn,
                403,
                "Forbidden",
                &[],
                b"not from this app",
                false,
            );
        };
        return match take_word(s, word == "/.kibiina/started", id) {
            Ok(true) => reply(&mut conn, 204, "No Content", &[], b"", false),
            Ok(false) => reply(&mut conn, 409, "Conflict", &[], b"another version", false),
            Err(e) => fail(&mut conn, &e, false),
        };
    }
    // A circle app may not register a worker of its own: it would sit between
    // the page and this server and could go on showing a version that was
    // stopped or rolled back (ADR-0058). Browsers mark that one request.
    let path = target.split(['?', '#']).next().unwrap_or("");
    let ours = path.strip_prefix('/') == Some(WORKER_PATH);
    if s.sandbox.is_some() && header("service-worker").is_some() && !ours {
        return reply(
            &mut conn,
            403,
            "Forbidden",
            &[],
            b"no workers in a circle app",
            false,
        );
    }
    let Some(path) = path
        .strip_prefix('/')
        .and_then(percent_decode)
        .filter(|p| !p.contains('\\'))
    else {
        return reply(&mut conn, 404, "Not Found", &[], b"not found", head_only);
    };
    let mut inst = match running(s) {
        Ok(Some(i)) => i,
        Ok(None) => {
            let taken_out = Installer::open(&s.root, &s.app)
                .ok()
                .and_then(|i| i.taken_out());
            if taken_out.is_some() && path == WORKER_PATH {
                return reply(
                    &mut conn,
                    200,
                    "OK",
                    &[("Content-Type", content_type(WORKER_PATH).to_string())],
                    remove_worker_script().as_bytes(),
                    head_only,
                );
            }
            let why: &[u8] = match taken_out {
                Some(_) => {
                    b"the publisher changed keys and this version no longer counts. Update the app."
                }
                None => b"no version is installed",
            };
            return reply(&mut conn, 503, "Service Unavailable", &[], why, head_only);
        }
        Err(e) => return fail(&mut conn, &e, head_only),
    };
    let installer = match Installer::open(&s.root, &s.app) {
        Ok(i) => i,
        Err(e) => return fail(&mut conn, &e, head_only),
    };
    let sealed = inst.opened.manifest.sealed();
    if sealed && s.sandbox.is_none() {
        // Without the box it has no way to draw or to reach its records.
        return reply(
            &mut conn,
            503,
            "Service Unavailable",
            &[],
            b"this app runs inside the Kibiina app",
            head_only,
        );
    }
    // A person opening the first page (not the worker filling its cache, not a
    // browser guessing ahead). It may be the opening that goes back.
    let opening = method == "GET"
        && (path.is_empty() || (path == inst.opened.manifest.entry && !sealed))
        && header("sec-fetch-mode").is_none_or(|m| m == "navigate")
        && header("x-kibiina-precache").is_none()
        && header("sec-purpose").is_none();
    if opening {
        let _one = s.trial.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(installer.note_opening(now_ms()), Ok(Opening::WentBack)) {
            inst = match running(s) {
                Ok(Some(i)) => i,
                Ok(None) => return fail(&mut conn, &Refusal::NothingBefore, head_only),
                Err(e) => return fail(&mut conn, &e, head_only),
            };
        }
    }
    let release = kibiina_core::hex::encode(&inst.opened.id);
    if sealed {
        if let Some(made) = sealed::shell_file(&path, &release, &inst.opened.manifest.entry) {
            let mut extra = vec![
                ("Content-Type", made.kind.to_string()),
                ("Content-Security-Policy", made.policy.to_string()),
            ];
            extra.extend(
                sandbox::HEADERS
                    .iter()
                    .skip(1)
                    .map(|(k, v)| (*k, v.to_string())),
            );
            return reply(
                &mut conn,
                200,
                "OK",
                &extra,
                made.body.as_bytes(),
                head_only,
            );
        }
    }
    let rel = if path.is_empty() {
        inst.opened.manifest.entry.clone()
    } else {
        path
    };
    let made = match (rel.as_str(), s.sandbox.is_some()) {
        (START_PATH, false) => Some(start_script(&release)),
        (START_PATH, true) => Some(sandbox::start_script(&release)),
        (WORKER_PATH, false) => {
            let back = installer.went_back(&inst).unwrap_or(false);
            Some(worker_script(&inst, &release, back))
        }
        // The engine holds every file: a second copy in the browser would only
        // get in the way of going back.
        (WORKER_PATH, true) => Some(remove_worker_script().to_string()),
        _ => None,
    };
    let found = match made {
        Some(text) => Ok(Some(text.into_bytes())),
        None => installer.read(&inst, &rel),
    };
    match found {
        Ok(Some(bytes)) => {
            let mut extra = vec![
                ("Content-Type", content_type(&rel).to_string()),
                (
                    "X-Kibiina-Version",
                    inst.opened.manifest.version.to_string(),
                ),
                ("X-Kibiina-Release", release),
            ];
            if sealed {
                extra[0].1 = sealed::app_content_type(content_type(&rel)).to_string();
                extra.push(("Content-Security-Policy", sealed::APP_CSP.to_string()));
                extra.extend(
                    sandbox::HEADERS
                        .iter()
                        .skip(1)
                        .map(|(k, v)| (*k, v.to_string())),
                );
            } else if s.sandbox.is_some() {
                // On every file: a picture can carry script too.
                extra.extend(sandbox::HEADERS.map(|(k, v)| (k, v.to_string())));
            } else if content_type(&rel).starts_with("text/html")
                || content_type(&rel) == "image/svg+xml"
            {
                extra.push(("Content-Security-Policy", CSP.to_string()));
            }
            // A HEAD answer says the file's length and sends no body.
            reply(&mut conn, 200, "OK", &extra, &bytes, head_only)
        }
        Ok(None) => reply(&mut conn, 404, "Not Found", &[], b"not found", head_only),
        Err(e) => fail(&mut conn, &e, head_only),
    }
}

fn refuse_key(conn: &mut TcpStream) -> std::io::Result<()> {
    let kind = [("Content-Type", "application/json".to_string())];
    reply(
        conn,
        403,
        "Forbidden",
        &kind,
        br#"{"code":"app.closed"}"#,
        false,
    )
}

fn fail(conn: &mut TcpStream, e: &Refusal, head_only: bool) -> std::io::Result<()> {
    reply(
        conn,
        500,
        "Internal Server Error",
        &[],
        e.to_string().as_bytes(),
        head_only,
    )
}

/// The device's clock, for spacing openings.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A word from the page about release `id`. False if that is not the release
/// it can be about.
fn take_word(s: &Shared, started: bool, id: [u8; 32]) -> Result<bool, Refusal> {
    let installer = Installer::open(&s.root, &s.app)?;
    let _one = s.trial.lock().unwrap_or_else(|p| p.into_inner());
    if started {
        return installer.note_started(id);
    }
    if running(s)?.map(|i| i.opened.id) != Some(id) {
        return Ok(false);
    }
    installer.note_opening(now_ms())?;
    Ok(true)
}

/// `%20` and friends, so a name with a space or a letter outside ASCII is
/// found (G-373). The result is only ever compared with the signed list.
pub(super) fn percent_decode(path: &str) -> Option<String> {
    let mut out = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let digit = |c: Option<u8>| (c? as char).to_digit(16);
            let (hi, lo) = (digit(bytes.next())?, digit(bytes.next())?);
            out.push((hi * 16 + lo) as u8);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}
