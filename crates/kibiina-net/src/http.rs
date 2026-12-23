//! The small slice of HTTP/1.1 the hub and its client both need: read a head,
//! read a body of known length, write a head. No chunked bodies, no upgrades,
//! no compression. Everything is bounded, because the other end is not trusted.

use std::io::{self, BufRead, BufReader, Write};
use std::time::{Duration, Instant};

/// On a page of a listing: there are names after the last one here.
pub const MORE_HEADER: &str = "x-kibiina-more";
/// On a 507, which limit was met: `share` or `records-only`. Absent when the
/// hub is simply full.
pub const WHY_HEADER: &str = "x-kibiina-why";
/// A request or response head is never longer than this.
pub const MAX_HEAD: usize = 8 * 1024;
/// A head never has more header lines than this.
pub const MAX_HEADERS: usize = 40;

/// A number in a header that is not a number, or is given twice with two values.
#[derive(Debug, PartialEq, Eq)]
pub struct BadHeader;

/// A parsed head. Header names are lower case.
#[derive(Debug, Clone, Default)]
pub struct Head {
    /// The request line or the status line, as sent.
    pub first: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// `Content-Length`, when present and a plain number. `Err` when it is
    /// present and wrong (or given twice with different values).
    pub fn content_length(&self) -> Result<Option<u64>, BadHeader> {
        let mut found: Option<u64> = None;
        for (k, v) in &self.headers {
            if k == "content-length" {
                let n: u64 = v.trim().parse().map_err(|_| BadHeader)?;
                if found.is_some_and(|f| f != n) {
                    return Err(BadHeader);
                }
                found = Some(n);
            }
        }
        Ok(found)
    }
}

#[derive(Debug)]
pub enum HeadError {
    /// The other side closed before sending anything.
    Closed,
    /// Too long, too many lines, not text, or not shaped like HTTP.
    Bad(&'static str),
    TimedOut,
    Io(io::Error),
}

impl From<io::Error> for HeadError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => HeadError::TimedOut,
            _ => HeadError::Io(e),
        }
    }
}

/// Anything that can have its read timeout changed while we hold it.
pub trait Timed {
    fn set_read_limit(&self, d: Duration) -> io::Result<()>;
}

impl Timed for BufReader<crate::wire::Wire> {
    fn set_read_limit(&self, d: Duration) -> io::Result<()> {
        self.get_ref()
            .set_read_timeout(Some(d.max(Duration::from_millis(1))))
    }
}

/// Read one head. The whole head must arrive within `within`, so a client that
/// sends a byte a second cannot hold the connection (slowloris).
pub fn read_head<R: BufRead + Timed>(r: &mut R, within: Duration) -> Result<Head, HeadError> {
    let start = Instant::now();
    let mut raw: Vec<u8> = Vec::with_capacity(512);
    loop {
        let left = within
            .checked_sub(start.elapsed())
            .ok_or(HeadError::TimedOut)?;
        r.set_read_limit(left)?;
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Err(if raw.is_empty() {
                HeadError::Closed
            } else {
                HeadError::Bad("the connection closed in the middle of a head")
            });
        }
        // Take bytes up to and including the blank line, no further: the body
        // (or the next request) stays in the buffer.
        let mut used = 0;
        let mut done = false;
        for &b in buf {
            raw.push(b);
            used += 1;
            if raw.len() > MAX_HEAD {
                return Err(HeadError::Bad("head too long"));
            }
            if raw.ends_with(b"\r\n\r\n") {
                done = true;
                break;
            }
        }
        r.consume(used);
        if done {
            break;
        }
    }
    parse_head(&raw)
}

fn parse_head(raw: &[u8]) -> Result<Head, HeadError> {
    let text = std::str::from_utf8(raw).map_err(|_| HeadError::Bad("head is not text"))?;
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or("").to_string();
    if first.is_empty() {
        return Err(HeadError::Bad("empty request line"));
    }
    let mut head = Head {
        first,
        headers: Vec::new(),
    };
    for line in lines {
        if line.is_empty() {
            break;
        }
        if head.headers.len() >= MAX_HEADERS {
            return Err(HeadError::Bad("too many headers"));
        }
        // A folded line (starting with a space) is old HTTP and a smuggling
        // trick. Refuse it.
        let (k, v) = line
            .split_once(':')
            .filter(|(k, _)| {
                !k.is_empty() && !k.starts_with([' ', '\t']) && !k.ends_with([' ', '\t'])
            })
            .ok_or(HeadError::Bad("bad header line"))?;
        if !k.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(HeadError::Bad("bad header name"));
        }
        head.headers
            .push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    Ok(head)
}

/// Read exactly `len` bytes of body. Each read gets `per_read`, and the whole
/// body must arrive within `total`. `on_chunk` sees each piece as it comes, so
/// a caller can keep what arrived when the link drops.
pub fn read_body<R: BufRead + Timed>(
    r: &mut R,
    len: u64,
    per_read: Duration,
    total: Duration,
    mut on_chunk: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<(), io::Error> {
    let start = Instant::now();
    let mut left = len;
    while left > 0 {
        let remaining = total
            .checked_sub(start.elapsed())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "body too slow"))?;
        r.set_read_limit(per_read.min(remaining))?;
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the connection closed before the body ended",
            ));
        }
        let n = (buf.len() as u64).min(left) as usize;
        on_chunk(&buf[..n])?;
        r.consume(n);
        left -= n as u64;
    }
    Ok(())
}

/// Throw away `len` bytes of body, if they arrive soon. Used so a connection
/// can stay open after an early answer to a small mistake.
pub fn skip_body<R: BufRead + Timed>(r: &mut R, len: u64, within: Duration) -> io::Result<()> {
    read_body(r, len, within, within, |_| Ok(()))
}

/// Write a head and, when given, a body. `headers` are `(name, value)` and
/// must not hold line breaks; callers pass fixed names and values they built.
pub fn write_message<W: Write>(
    w: &mut W,
    first: &str,
    headers: &[(&str, String)],
    body: &[u8],
) -> io::Result<()> {
    let mut out = String::with_capacity(256);
    out.push_str(first);
    out.push_str("\r\n");
    for (k, v) in headers {
        debug_assert!(!k.contains(['\r', '\n']) && !v.contains(['\r', '\n']));
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    w.write_all(out.as_bytes())?;
    w.write_all(body)?;
    w.flush()
}

pub fn hex(b: &[u8]) -> String {
    kibiina_core::hex::encode(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor, Read};

    struct T<R>(R);
    impl<R: Read> Read for T<R> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl<R: Read> Timed for BufReader<T<R>> {
        fn set_read_limit(&self, _: Duration) -> io::Result<()> {
            Ok(())
        }
    }
    fn reader(s: &[u8]) -> BufReader<T<Cursor<Vec<u8>>>> {
        BufReader::new(T(Cursor::new(s.to_vec())))
    }

    #[test]
    fn reads_a_head_and_leaves_the_body() {
        let mut r = reader(b"PUT /a HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabcNEXT");
        let h = read_head(&mut r, Duration::from_secs(1)).unwrap();
        assert_eq!(h.first, "PUT /a HTTP/1.1");
        assert_eq!(h.header("host"), Some("x"));
        assert_eq!(h.content_length(), Ok(Some(3)));
        let mut got = Vec::new();
        read_body(
            &mut r,
            3,
            Duration::from_secs(1),
            Duration::from_secs(1),
            |c| {
                got.extend_from_slice(c);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(got, b"abc");
        let mut rest = String::new();
        r.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "NEXT");
    }

    #[test]
    fn refuses_bad_heads() {
        for bad in [
            &b"GET / HTTP/1.1\r\n bad: folded\r\n\r\n"[..],
            b"GET / HTTP/1.1\r\nnocolon\r\n\r\n",
            b"GET / HTTP/1.1\r\nBad Name: x\r\n\r\n",
            b"\xff\xfe / HTTP/1.1\r\n\r\n",
        ] {
            let mut r = reader(bad);
            assert!(matches!(
                read_head(&mut r, Duration::from_secs(1)),
                Err(HeadError::Bad(_))
            ));
        }
        let mut long = b"GET / HTTP/1.1\r\nx: ".to_vec();
        long.extend(std::iter::repeat_n(b'a', MAX_HEAD));
        assert!(matches!(
            read_head(&mut reader(&long), Duration::from_secs(1)),
            Err(HeadError::Bad("head too long"))
        ));
        let mut many = b"GET / HTTP/1.1\r\n".to_vec();
        for i in 0..=MAX_HEADERS {
            many.extend(format!("h{i}: v\r\n").bytes());
        }
        many.extend(b"\r\n");
        assert!(matches!(
            read_head(&mut reader(&many), Duration::from_secs(1)),
            Err(HeadError::Bad("too many headers"))
        ));
    }

    #[test]
    fn closed_before_anything_is_not_an_error_of_the_head() {
        assert!(matches!(
            read_head(&mut reader(b""), Duration::from_secs(1)),
            Err(HeadError::Closed)
        ));
    }

    #[test]
    fn two_different_content_lengths_are_refused() {
        let mut r = reader(b"PUT /a HTTP/1.1\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\n");
        let h = read_head(&mut r, Duration::from_secs(1)).unwrap();
        assert_eq!(h.content_length(), Err(BadHeader));
    }
}
