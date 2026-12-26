//! Serve a release to strangers, behind a forwarder on the same machine
//! (ADR-0070).
//!
//! `app serve` runs an app for the person holding the device. Public serving is
//! for a website: the pages are meant for anyone. The server still binds the
//! loopback address only. Something on the same machine that ends TLS brings
//! the visitors, so every request is treated as a stranger's:
//!
//! * the `Host` header must be one of the names given at start,
//! * GET and HEAD only: nothing a visitor sends is written anywhere, no opening
//!   is counted and no version can be put aside by a visitor,
//! * no service worker, which would copy the whole release into every
//!   visitor's browser over their own data,
//! * files are still served only if the signed list names them, and are hashed
//!   again before they are sent.
//!
//! What a visitor on a poor connection gets: clean addresses, a `304` for a
//! file they already hold, and the `.br` or `.gz` copy of a file when the
//! release carries one.

use std::io::Write;
use std::net::TcpStream;

use kibiina_release::release::FileEntry;

use super::install::Installed;
use super::page::{START_PATH, WORKER_PATH, remove_worker_script};
use super::serve::{Shared, content_type, installer, percent_decode, running};

/// More than the local server's 16: a few visitors' browsers open six each.
pub(super) const MAX_CONNECTIONS: usize = 64;

/// The page a release may carry for an address it does not have.
const NOT_FOUND_PAGE: &str = "404.html";

/// The files under this folder carry a hash in their name (the build tool's
/// promise), so a browser may keep them for good.
const HASHED_DIR: &str = "_next/static/";

/// Is `name` a host name a browser can ask for? No scheme, port or path.
pub(super) fn is_host_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name != "localhost"
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// One request from a stranger, already read and split.
pub(super) struct Request<'a> {
    pub method: &'a str,
    pub target: &'a str,
    pub headers: &'a [(String, String)],
}

impl Request<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// An answer. The body is left out for HEAD and for `304`.
struct Answer {
    code: u16,
    why: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn plain(code: u16, why: &'static str, text: &str) -> Self {
        Self {
            code,
            why,
            headers: vec![
                ("Content-Type", "text/plain; charset=utf-8".into()),
                ("Cache-Control", "no-cache".into()),
            ],
            body: text.as_bytes().to_vec(),
        }
    }

    fn write(&self, conn: &mut TcpStream, head_only: bool) -> std::io::Result<()> {
        let mut out = format!(
            "HTTP/1.1 {} {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\n",
            self.code, self.why
        );
        // A 304 stands for the copy the browser holds, so it names no length.
        if self.code != 304 {
            out.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        }
        for (k, v) in &self.headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str("\r\n");
        conn.write_all(out.as_bytes())?;
        if !head_only && self.code != 304 {
            conn.write_all(&self.body)?;
        }
        conn.flush()
    }
}

pub(super) fn answer(
    s: &Shared,
    hosts: &[String],
    conn: &mut TcpStream,
    request: &Request<'_>,
) -> std::io::Result<()> {
    let head_only = request.method == "HEAD";
    decide(s, hosts, request).write(conn, head_only)
}

fn decide(s: &Shared, hosts: &[String], request: &Request<'_>) -> Answer {
    if request.method != "GET" && request.method != "HEAD" {
        let mut no = Answer::plain(405, "Method Not Allowed", "read only");
        no.headers.push(("Allow", "GET, HEAD".into()));
        return no;
    }
    let host = request
        .header("host")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host);
    if !hosts.iter().any(|h| h == host) {
        return Answer::plain(421, "Misdirected Request", "wrong host");
    }
    let path = request.target.split(['?', '#']).next().unwrap_or("");
    let Some(path) = path
        .strip_prefix('/')
        .and_then(percent_decode)
        .filter(|p| !p.contains('\\'))
    else {
        return Answer::plain(404, "Not Found", "not found");
    };
    // What goes wrong on this machine is not a stranger's business, so the
    // reason stays here.
    let unavailable = || Answer::plain(503, "Service Unavailable", "not available right now");
    let inst = match running(s) {
        Ok(Some(i)) if !i.opened.manifest.sealed() => i,
        _ => return unavailable(),
    };
    if path == START_PATH {
        return script("window.kibiinaStarted = function () {};\n");
    }
    if path == WORKER_PATH {
        return script(remove_worker_script());
    }
    match resolve(&inst, &path) {
        Some(file) => send(s, &inst, file, request, 200).unwrap_or_else(unavailable),
        None => find(&inst, NOT_FOUND_PAGE)
            .and_then(|page| send(s, &inst, page, request, 404))
            .unwrap_or_else(|| Answer::plain(404, "Not Found", "not found")),
    }
}

fn script(text: &str) -> Answer {
    Answer {
        code: 200,
        why: "OK",
        headers: vec![
            ("Content-Type", content_type("x.js").into()),
            ("Cache-Control", "no-cache".into()),
        ],
        body: text.as_bytes().to_vec(),
    }
}

fn find<'a>(inst: &'a Installed, path: &str) -> Option<&'a FileEntry> {
    inst.opened.manifest.files.iter().find(|f| f.path == path)
}

/// The file an address means: the file itself, then `name.html`, then
/// `name/index.html`, which is how static site builders lay pages out.
fn resolve<'a>(inst: &'a Installed, path: &str) -> Option<&'a FileEntry> {
    if path.is_empty() {
        return find(inst, &inst.opened.manifest.entry);
    }
    let bare = path.strip_suffix('/');
    let name = bare.unwrap_or(path);
    let as_is = if bare.is_none() {
        find(inst, path)
    } else {
        None
    };
    as_is
        .or_else(|| find(inst, &format!("{name}.html")))
        .or_else(|| find(inst, &format!("{name}/index.html")))
}

/// Whether the request says it can read `coding`.
fn accepts(request: &Request<'_>, coding: &str) -> bool {
    request
        .header("accept-encoding")
        .unwrap_or_default()
        .split(',')
        .any(|offer| {
            let mut parts = offer.split(';').map(str::trim);
            let named = parts.next().is_some_and(|c| c.eq_ignore_ascii_case(coding));
            named && !parts.any(|p| p.replace(' ', "") == "q=0")
        })
}

/// The content type, with a look at the bytes for a picture that has no
/// extension (some site builders write their share pictures so). Only picture
/// types are guessed, never anything a browser would run.
fn kind_of(path: &str, bytes: &[u8]) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    if !name.contains('.') {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return "image/png";
        }
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return "image/jpeg";
        }
    }
    content_type(path)
}

/// The answer for one signed file. `None` if the disk no longer holds what was
/// signed.
fn send(
    s: &Shared,
    inst: &Installed,
    file: &FileEntry,
    request: &Request<'_>,
    code: u16,
) -> Option<Answer> {
    let kind = content_type(&file.path);
    let br = find(inst, &format!("{}.br", file.path));
    let gz = find(inst, &format!("{}.gz", file.path));
    let (held, coding) = match (br, gz) {
        (Some(f), _) if accepts(request, "br") => (f, Some("br")),
        (_, Some(f)) if accepts(request, "gzip") => (f, Some("gzip")),
        _ => (file, None),
    };
    let tag = format!("\"{}\"", kibiina_core::hex::encode(&held.hash));
    let keep = if code != 200 || kind.starts_with("text/html") {
        "no-cache"
    } else if file.path.starts_with(HASHED_DIR) {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };
    let mut headers = vec![("Cache-Control", keep.to_string()), ("ETag", tag.clone())];
    if br.is_some() || gz.is_some() {
        headers.push(("Vary", "Accept-Encoding".into()));
    }
    let unchanged = code == 200
        && request.header("if-none-match").is_some_and(|seen| {
            seen.split(',')
                .map(str::trim)
                .any(|t| t.strip_prefix("W/").unwrap_or(t) == tag)
        });
    if unchanged {
        return Some(Answer {
            code: 304,
            why: "Not Modified",
            headers,
            body: Vec::new(),
        });
    }
    let store = installer(s).ok()?;
    let body = store.read(inst, &held.path).ok()??;
    headers.push(("Content-Type", kind_of(&file.path, &body).to_string()));
    if let Some(coding) = coding {
        headers.push(("Content-Encoding", coding.into()));
    }
    if kind.starts_with("text/html") || kind == "image/svg+xml" {
        // The hashes are of the plain page, whichever copy is sent.
        let page = if coding.is_some() {
            store.read(inst, &file.path).ok()??
        } else {
            body.clone()
        };
        let hashes = if kind.starts_with("text/html") {
            script_hashes(&String::from_utf8_lossy(&page))
        } else {
            Vec::new()
        };
        headers.push(("Content-Security-Policy", policy(&hashes)));
    }
    Some(Answer {
        code,
        why: if code == 200 { "OK" } else { "Not Found" },
        headers,
        body,
    })
}

/// The page policy for strangers: scripts that are files of the release, and
/// the inline scripts the publisher signed, each named by its hash. Anything
/// added to a page on the way cannot run.
fn policy(hashes: &[String]) -> String {
    let mut inline = String::new();
    for h in hashes {
        inline.push_str(&format!(" 'sha256-{h}'"));
    }
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'{inline}; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' https:; \
object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"
    )
}

/// The hash of every inline script in a page, as a browser would take it.
/// Reading a page wrong can only block a script, never let another one in: the
/// page is one the publisher signed.
fn script_hashes(page: &str) -> Vec<String> {
    // A browser turns every line ending into LF before it sees the script.
    let page = page.replace("\r\n", "\n").replace('\r', "\n");
    let low = page.to_ascii_lowercase();
    let bytes = low.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(open) = low[at..].find('<').map(|i| at + i) {
        if low[open..].starts_with("<!--") {
            at = low[open + 4..]
                .find("-->")
                .map_or(low.len(), |i| open + 4 + i + 3);
            continue;
        }
        let script = low[open..].starts_with("<script")
            && bytes
                .get(open + 7)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/');
        if !script {
            at = open + 1;
            continue;
        }
        // The end of the start tag: a `>` outside quotes.
        let mut quote = None;
        let mut end = None;
        let mut has_src = false;
        for i in open + 7..bytes.len() {
            let b = bytes[i];
            match quote {
                Some(q) if b == q => quote = None,
                Some(_) => {}
                None if b == b'"' || b == b'\'' => quote = Some(b),
                None if b == b'>' => {
                    end = Some(i + 1);
                    break;
                }
                None => {
                    if bytes[i - 1].is_ascii_whitespace() && low[i..].starts_with("src") {
                        has_src = low[i + 3..].trim_start().starts_with('=');
                    }
                }
            }
        }
        let Some(start) = end else { break };
        let close = low[start..]
            .find("</script")
            .map_or(low.len(), |i| start + i);
        if !has_src && close > start {
            let hash = base64(&kibiina_crypto::sha256(&page.as_bytes()[start..close]));
            if !out.contains(&hash) {
                out.push(hash);
            }
        }
        at = close;
    }
    out
}

/// Standard base64, the form a page policy takes a hash in.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut n = 0u32;
        for i in 0..3 {
            n = (n << 8) | u32::from(chunk.get(i).copied().unwrap_or(0));
        }
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_host_name_is_taken() {
        assert!(is_host_name("example.com"));
        assert!(is_host_name("www.example.com"));
        for bad in [
            "",
            "localhost",
            "Example.com",
            "example.com:443",
            "https://example.com",
            "example.com/",
            "a..b",
            "-a.example",
        ] {
            assert!(!is_host_name(bad), "{bad}");
        }
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn a_picture_with_no_extension_is_still_a_picture() {
        assert_eq!(
            kind_of("blog/x/opengraph-image", b"\x89PNG\r\n\x1a\nrest"),
            "image/png"
        );
        assert_eq!(kind_of("icon", &[0xFF, 0xD8, 0xFF, 0]), "image/jpeg");
        assert_eq!(kind_of("notes", b"<script>"), "application/octet-stream");
        assert_eq!(
            kind_of("a.txt", b"\x89PNG\r\n\x1a\n"),
            content_type("a.txt")
        );
    }

    #[test]
    fn a_page_names_each_inline_script_and_no_file_or_comment() {
        let page = "<!-- <script>no()</script> -->\r\n\
<script src=\"/a.js\"></script><scripts>no</scripts>\
<SCRIPT data-x='a>b'>one()\r\nmore()</SCRIPT><script>two()</script>\
<script data-src=\"x\">three()</script><script>two()</script>";
        let got = script_hashes(page);
        let want: Vec<String> = ["one()\nmore()", "two()", "three()"]
            .iter()
            .map(|s| base64(&kibiina_crypto::sha256(s.as_bytes())))
            .collect();
        assert_eq!(got, want);
    }
}
