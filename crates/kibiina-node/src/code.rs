//! Text a person can paste into a chat: join requests and invites.
//!
//! `kib1-` then base32 in groups of five, with a four-byte check at the end so
//! a mistyped or cut-off code is caught before anything is done with it. The
//! check is not security: invites carry only sealed keys and public values.

use std::net::{IpAddr, SocketAddr};

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::Hasher;
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, Epoch};
use kibiina_core::suite::{AgreementPublic, MAX_AGREEMENT_LEN, check_public};

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const CHECK_LABEL: &str = "circle/v0/invite-check";
/// Domain of the number two people compare before a device is let in (spec 02).
const JOIN_CHECK_LABEL: &str = "circle/v0/join-check";
/// Domain of the number of an invite, compared before a device joins (spec 02).
const INVITE_CHECK_LABEL: &str = "circle/v0/invite-number";
/// Longest code we will read, in characters. An invite for a long-lived circle
/// carries one sealed key per epoch, so this leaves room for hundreds.
/// Longest sealed key in an invite: a hybrid box around a 32 byte key is 1,193 bytes.
const MAX_SEALED_KEY: usize = 2048;
pub const MAX_CODE_CHARS: usize = 64 * 1024;

/// Make a code whole after a phone or a chat has handled it (G-220).
///
/// Takes out everything that is not part of a code and that an app may add:
/// spaces and line breaks from wrapping, straight and curly quotes and angle
/// brackets from an example, the invisible marks a word processor or a file
/// saved by a text editor leaves (a byte order mark, a zero width space, a soft
/// hyphen, direction marks), and turns the dashes a chat app swaps in (a
/// non-breaking hyphen, an en dash) back into `-`. Upper case becomes lower
/// case, because a phone keyboard capitalises the first letter of a pasted line.
///
/// The result is only ever as good as what was left: it is still checked by its
/// four check bytes before anything is done with it.
pub fn clean_pasted(raw: &str) -> String {
    raw.chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => None,
            '"' | '\'' | '<' | '>' | '`' => None,
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2018}' | '\u{2019}' | '\u{201A}'
            | '\u{00AB}' | '\u{00BB}' | '\u{2039}' | '\u{203A}' => None,
            '\u{FEFF}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{00AD}' => None,
            '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FE63}' | '\u{FF0D}' => Some('-'),
            c => Some(c.to_ascii_lowercase()),
        })
        .collect()
}

/// The text of a file that holds a code. Windows tools write UTF-16 with a
/// byte order mark (a PowerShell `>` does, so does Notepad's "Unicode"), and
/// many editors put a UTF-8 mark in front. Anything else must be UTF-8.
pub fn text_of_file(bytes: &[u8]) -> Result<String, &'static str> {
    let utf16 = |rest: &[u8], le: bool| -> Result<String, &'static str> {
        if rest.len() % 2 != 0 {
            return Err("that file is cut off in the middle of a letter");
        }
        let units = rest.chunks_exact(2).map(|p| {
            if le {
                u16::from_le_bytes([p[0], p[1]])
            } else {
                u16::from_be_bytes([p[0], p[1]])
            }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| "that is not text, so it is not a code")
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => String::from_utf8(bytes.to_vec()).map_err(|_| "that is not text, so it is not a code"),
    }
}

pub fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 8 / 5 + 2);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((acc >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Decode base32, ignoring dashes and spaces and upper case. `None` on any
/// other character, and on non-zero padding bits (so one value has one text).
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    for c in text.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let v = ALPHABET
            .iter()
            .position(|&a| a as char == c.to_ascii_lowercase())? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((acc >> (bits - 8)) as u8);
            bits -= 8;
        }
        acc &= (1 << bits) - 1;
    }
    (acc == 0).then_some(out)
}

fn check(hasher: &dyn Hasher, kind: &str, body: &[u8]) -> [u8; 4] {
    let h = hasher.hash(CHECK_LABEL, &[kind.as_bytes(), body]);
    [h[0], h[1], h[2], h[3]]
}

pub(crate) fn wrap(hasher: &dyn Hasher, kind: &str, body: Vec<u8>) -> String {
    let mut all = body.clone();
    all.extend_from_slice(&check(hasher, kind, &body));
    let text = base32_encode(&all);
    let groups: Vec<&str> = text
        .as_bytes()
        .chunks(5)
        .map(|c| std::str::from_utf8(c).expect("ascii"))
        .collect();
    format!("kib1-{kind}-{}", groups.join("-"))
}

pub(crate) fn unwrap_code(hasher: &dyn Hasher, kind: &str, code: &str) -> Result<Vec<u8>, Error> {
    if code.len() > MAX_CODE_CHARS {
        return Err(Error::BadEncoding("code is too long"));
    }
    // A code that went through a phone arrives with capitals, curly quotes or
    // invisible marks (G-220), so read it the way the command does.
    let code = clean_pasted(code);
    let rest = code
        .strip_prefix("kib1-")
        .and_then(|r| r.strip_prefix(kind))
        .and_then(|r| r.strip_prefix('-'))
        .ok_or(Error::BadEncoding("this is not the right kind of code"))?;
    let all = base32_decode(rest).ok_or(Error::BadEncoding("the code has a wrong character"))?;
    let (body, sum) = all
        .split_at_checked(all.len().saturating_sub(4))
        .filter(|(_, s)| s.len() == 4)
        .ok_or(Error::BadEncoding("the code is too short"))?;
    if sum != check(hasher, kind, body) {
        return Err(Error::BadEncoding(
            "the code does not add up: check it was copied whole",
        ));
    }
    Ok(body.to_vec())
}

/// A hash as sixteen digits in four groups, to read aloud.
fn sixteen_digits(h: [u8; 32]) -> String {
    let n = u64::from_be_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]])
        % 10_000_000_000_000_000;
    format!(
        "{:04} {:04} {:04} {:04}",
        n / 1_000_000_000_000,
        n / 100_000_000 % 10_000,
        n / 10_000 % 10_000,
        n % 10_000
    )
}

/// What a new device sends to an admin: who it is, never a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    pub device: DeviceId,
    pub agreement: AgreementPublic,
    pub label: String,
}

impl JoinRequest {
    pub fn to_code(&self, hasher: &dyn Hasher) -> String {
        let mut e = Enc::new();
        e.array(3)
            .bytes(&self.device.0)
            .bytes(&self.agreement)
            .text(&self.label);
        wrap(hasher, "req", e.finish())
    }

    /// The number the new device shows and the admin compares (spec 02). It
    /// covers the whole request, above all the key the circle's keys will be
    /// sealed to, so a request changed on the way gives another number. Sixteen
    /// digits, so that making a second request with the same number is out of
    /// reach, and digits because they read aloud in any language.
    pub fn check_number(&self, hasher: &dyn Hasher) -> String {
        sixteen_digits(hasher.hash(
            JOIN_CHECK_LABEL,
            &[&self.device.0, &self.agreement, self.label.as_bytes()],
        ))
    }

    pub fn from_code(hasher: &dyn Hasher, code: &str) -> Result<Self, Error> {
        let body = unwrap_code(hasher, "req", code)?;
        let mut d = Dec::new(&body);
        if d.array()? != 3 {
            return Err(Error::BadEncoding("request shape"));
        }
        let r = Self {
            device: DeviceId(d.bytes_exact::<32>()?),
            agreement: {
                let key = d.bytes(MAX_AGREEMENT_LEN)?.to_vec();
                check_public(&key)?;
                key
            },
            label: d.text(64)?.to_string(),
        };
        d.end()?;
        Ok(r)
    }
}

/// What an admin gives back: the circle and the epoch keys, each sealed to the
/// new device so only it can open them (G-021: the first key travels here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub circle: CircleId,
    pub tag: String,
    pub sealed_keys: Vec<(Epoch, Vec<u8>)>,
}

impl Invite {
    pub fn to_code(&self, hasher: &dyn Hasher) -> String {
        wrap(hasher, "inv", self.body())
    }

    fn body(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(3).bytes(&self.circle.0).text(&self.tag);
        e.array(self.sealed_keys.len() as u64);
        for (epoch, s) in &self.sealed_keys {
            e.array(2).uint(u64::from(epoch.0)).bytes(s);
        }
        e.finish()
    }

    /// The number the admin's software shows with an invite and the new device
    /// shows before joining (spec 02). It covers the whole invite, so an invite
    /// swapped on the way back, for example one into someone else's circle,
    /// gives another number (G-326).
    pub fn check_number(&self, hasher: &dyn Hasher) -> String {
        sixteen_digits(hasher.hash(INVITE_CHECK_LABEL, &[&self.body()]))
    }

    pub fn from_code(hasher: &dyn Hasher, code: &str) -> Result<Self, Error> {
        let body = unwrap_code(hasher, "inv", code)?;
        let mut d = Dec::new(&body);
        if d.array()? != 3 {
            return Err(Error::BadEncoding("invite shape"));
        }
        let circle = CircleId(d.bytes_exact::<32>()?);
        let tag = d.text(64)?.to_string();
        let n = d.array()?;
        if n > 1024 {
            return Err(Error::BadEncoding("too many keys in an invite"));
        }
        let mut sealed_keys = Vec::new();
        for _ in 0..n {
            if d.array()? != 2 {
                return Err(Error::BadEncoding("invite key shape"));
            }
            let epoch = u32::try_from(d.uint()?).map_err(|_| Error::BadEncoding("epoch"))?;
            sealed_keys.push((Epoch(epoch), d.bytes(MAX_SEALED_KEY)?.to_vec()));
        }
        d.end()?;
        Ok(Self {
            circle,
            tag,
            sealed_keys,
        })
    }
}

/// What a pairing QR code holds (ADR-0053): a one time secret, the key the
/// inviting device answers with, and where it listens. No name and no circle,
/// and short, so that a cheap camera reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub secret: [u8; 32],
    pub inviter: [u8; 32],
    pub addresses: Vec<SocketAddr>,
}

/// The most ways in one ticket lists.
pub const MAX_TICKET_ADDRESSES: usize = 4;
const TICKET_VERSION: u64 = 1;

impl Ticket {
    /// One group with no dashes: every character left is in the set QR packs
    /// tightly once it is in capitals.
    pub fn to_code(&self, hasher: &dyn Hasher) -> String {
        let mut e = Enc::new();
        e.array(4)
            .uint(TICKET_VERSION)
            .bytes(&self.secret)
            .bytes(&self.inviter);
        let n = self.addresses.len().min(MAX_TICKET_ADDRESSES);
        e.array(n as u64);
        for a in self.addresses.iter().take(n) {
            e.array(2);
            match a.ip() {
                IpAddr::V4(v) => e.bytes(&v.octets()),
                IpAddr::V6(v) => e.bytes(&v.octets()),
            };
            e.uint(u64::from(a.port()));
        }
        let mut all = e.finish();
        let sum = check(hasher, "pair", &all);
        all.extend_from_slice(&sum);
        format!("kib1-pair-{}", base32_encode(&all))
    }

    pub fn from_code(hasher: &dyn Hasher, code: &str) -> Result<Self, Error> {
        let body = unwrap_code(hasher, "pair", code)?;
        let mut d = Dec::new(&body);
        if d.array()? != 4 {
            return Err(Error::BadEncoding("made by another version"));
        }
        if d.uint()? != TICKET_VERSION {
            return Err(Error::BadEncoding("made by another version"));
        }
        let secret = d.bytes_exact::<32>()?;
        let inviter = d.bytes_exact::<32>()?;
        let n = d.array()?;
        if n == 0 || n > MAX_TICKET_ADDRESSES as u64 {
            return Err(Error::BadEncoding("ticket addresses"));
        }
        let mut addresses = Vec::new();
        for _ in 0..n {
            if d.array()? != 2 {
                return Err(Error::BadEncoding("ticket address shape"));
            }
            let raw = d.bytes(16)?;
            let ip = if let Ok(v4) = <[u8; 4]>::try_from(raw) {
                IpAddr::from(v4)
            } else {
                IpAddr::from(
                    <[u8; 16]>::try_from(raw)
                        .map_err(|_| Error::BadEncoding("ticket address length"))?,
                )
            };
            let port = u16::try_from(d.uint()?)
                .ok()
                .filter(|p| *p != 0)
                .ok_or(Error::BadEncoding("ticket port"))?;
            addresses.push(SocketAddr::new(ip, port));
        }
        d.end()?;
        Ok(Self {
            secret,
            inviter,
            addresses,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_crypto::Sha256Hasher;

    #[test]
    fn base32_round_trips_and_ignores_dashes_and_case() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len as u8).map(|b| b.wrapping_mul(37)).collect();
            let t = base32_encode(&data);
            assert_eq!(base32_decode(&t).unwrap(), data);
            let dashed: String = t
                .to_uppercase()
                .chars()
                .enumerate()
                .flat_map(|(i, c)| {
                    if i % 5 == 0 && i > 0 {
                        vec!['-', c]
                    } else {
                        vec![c]
                    }
                })
                .collect();
            assert_eq!(base32_decode(&dashed).unwrap(), data);
        }
        assert!(base32_decode("abc!").is_none());
        assert!(base32_decode("b").is_none(), "non-zero padding bits");
    }

    #[test]
    fn a_ticket_round_trips_and_stays_small_enough_for_a_cheap_camera() {
        let h = Sha256Hasher;
        let t = Ticket {
            secret: [7; 32],
            inviter: [9; 32],
            addresses: vec![
                "192.168.43.1:40123".parse().unwrap(),
                "10.1.2.3:40123".parse().unwrap(),
            ],
        };
        let code = t.to_code(&h);
        assert!(code.starts_with("kib1-pair-"));
        assert!(code.len() <= 160, "{}", code.len());
        // Every character of the capitals is in QR's tight set.
        assert!(
            code.to_uppercase()
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
        );
        assert_eq!(Ticket::from_code(&h, &code).unwrap(), t);
        // As a scanner hands it over.
        assert_eq!(Ticket::from_code(&h, &code.to_uppercase()).unwrap(), t);
        assert!(JoinRequest::from_code(&h, &code).is_err());
        assert!(Ticket::from_code(&h, &code[..code.len() - 3]).is_err());
        let six = Ticket {
            addresses: vec!["[fd00::1]:9".parse().unwrap()],
            ..t.clone()
        };
        assert_eq!(Ticket::from_code(&h, &six.to_code(&h)).unwrap(), six);
        // A later shape says so, and is not read as damage.
        let mut e = Enc::new();
        e.array(4).uint(2);
        let mut body = e.finish();
        body.extend_from_slice(&[0x40, 0x40, 0x80]);
        let later = wrap(&h, "pair", body);
        assert_eq!(
            Ticket::from_code(&h, &later),
            Err(Error::BadEncoding("made by another version"))
        );
    }

    #[test]
    fn a_swapped_invite_gives_another_number() {
        let h = Sha256Hasher;
        let ours = Invite {
            circle: CircleId([3; 32]),
            tag: "farm".into(),
            sealed_keys: vec![(Epoch(0), vec![7; 80])],
        };
        let n = ours.check_number(&h);
        assert_eq!(n.len(), 19);
        // Read back from the code, the number is the same.
        let read = Invite::from_code(&h, &ours.to_code(&h)).unwrap();
        assert_eq!(read.check_number(&h), n);
        let other_circle = Invite {
            circle: CircleId([4; 32]),
            ..ours.clone()
        };
        let other_key = Invite {
            sealed_keys: vec![(Epoch(0), vec![8; 80])],
            ..ours.clone()
        };
        assert_ne!(other_circle.check_number(&h), n);
        assert_ne!(other_key.check_number(&h), n);
    }

    #[test]
    fn request_and_invite_round_trip() {
        let h = Sha256Hasher;
        let r = JoinRequest {
            device: DeviceId([1; 32]),
            agreement: [&[1u8][..], &[2u8; 32]].concat(),
            label: "farm iPad".into(),
        };
        let code = r.to_code(&h);
        assert!(code.starts_with("kib1-req-"));
        assert_eq!(JoinRequest::from_code(&h, &code).unwrap(), r);
        // A suite 2 key is 1,217 bytes, so the code is long, and still round trips.
        let big = JoinRequest {
            agreement: [&[2u8][..], &[7u8; 1216]].concat(),
            ..r.clone()
        };
        let big_code = big.to_code(&h);
        assert!(
            big_code.len() > 1900 && big_code.len() < 2600,
            "{}",
            big_code.len()
        );
        assert_eq!(JoinRequest::from_code(&h, &big_code).unwrap(), big);
        // An unknown suite or a wrong length is refused before anything uses it.
        let odd = JoinRequest {
            agreement: [&[9u8][..], &[7u8; 32]].concat(),
            ..r.clone()
        };
        assert!(JoinRequest::from_code(&h, &odd.to_code(&h)).is_err());
        let i = Invite {
            circle: CircleId([3; 32]),
            tag: "farm".into(),
            sealed_keys: vec![(Epoch(0), vec![9; 80]), (Epoch(1), vec![8; 80])],
        };
        assert_eq!(Invite::from_code(&h, &i.to_code(&h)).unwrap(), i);
    }

    /// G-325: the device id alone says nothing about the key the circle's keys
    /// will be sealed to.
    #[test]
    fn a_swapped_key_or_name_changes_the_check_number() {
        let h = Sha256Hasher;
        let r = JoinRequest {
            device: DeviceId([1; 32]),
            agreement: [&[1u8][..], &[2u8; 32]].concat(),
            label: "farm phone".into(),
        };
        let n = r.check_number(&h);
        assert_eq!(n.len(), 19, "{n}");
        assert!(n.chars().all(|c| c.is_ascii_digit() || c == ' '));
        let swapped = JoinRequest {
            agreement: [&[1u8][..], &[3u8; 32]].concat(),
            ..r.clone()
        };
        assert_eq!(swapped.device, r.device, "the device number stays the same");
        assert_ne!(swapped.check_number(&h), n);
        let renamed = JoinRequest {
            label: "farm iPad".into(),
            ..r.clone()
        };
        assert_ne!(renamed.check_number(&h), n);
        // It is read off the code that travelled, so both ends agree.
        let read = JoinRequest::from_code(&h, &r.to_code(&h)).unwrap();
        assert_eq!(read.check_number(&h), n);
    }

    #[test]
    fn a_mistyped_cut_or_wrong_kind_of_code_is_refused() {
        let h = Sha256Hasher;
        let r = JoinRequest {
            device: DeviceId([1; 32]),
            agreement: [&[1u8][..], &[2u8; 32]].concat(),
            label: "x".into(),
        };
        let code = r.to_code(&h);
        // Change one character after the prefix.
        let mut bad = code.clone().into_bytes();
        let at = bad.len() - 8;
        bad[at] = if bad[at] == b'a' { b'b' } else { b'a' };
        assert!(JoinRequest::from_code(&h, std::str::from_utf8(&bad).unwrap()).is_err());
        assert!(JoinRequest::from_code(&h, &code[..code.len() - 6]).is_err());
        assert!(Invite::from_code(&h, &code).is_err());
        assert!(JoinRequest::from_code(&h, "hello").is_err());
    }

    /// G-220: what a phone, a chat app or a Windows editor does to a code.
    #[test]
    fn a_code_handled_by_a_phone_or_an_editor_still_reads() {
        let h = Sha256Hasher;
        let r = JoinRequest {
            device: DeviceId([1; 32]),
            agreement: [&[1u8][..], &[2u8; 32]].concat(),
            label: "farm iPad".into(),
        };
        let code = r.to_code(&h);
        let want = Ok(r.clone());
        // The first letter capitalised, or all of it.
        let mut cap = code.clone();
        cap[..1].make_ascii_uppercase();
        assert_eq!(JoinRequest::from_code(&h, &cap), want);
        assert_eq!(JoinRequest::from_code(&h, &code.to_uppercase()), want);
        // Curly quotes, a byte order mark, zero width spaces, a soft hyphen,
        // non-breaking hyphens in place of dashes, a line break in the middle.
        let messy = format!(
            "\u{FEFF}\u{201C}{}\u{201D}\n",
            code.replace('-', "\u{2011}")
                .replacen('a', "a\u{200B}", 3)
                .replacen('b', "\u{00AD}b", 2)
                .replace("req", "re\nq")
        );
        assert_eq!(JoinRequest::from_code(&h, &messy), want);
        // A different kind of code is still refused, in any capitals.
        assert!(Invite::from_code(&h, &code.to_uppercase()).is_err());
    }

    #[test]
    fn a_file_saved_by_a_windows_tool_reads_as_text() {
        let utf8 = [&[0xEF, 0xBB, 0xBF][..], b"kib1-req-abc"].concat();
        assert_eq!(clean_pasted(&text_of_file(&utf8).unwrap()), "kib1-req-abc");
        let units: Vec<u16> = "kib1-req-\u{e9}\r\n".encode_utf16().collect();
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(units.iter().flat_map(|u| u.to_le_bytes()))
            .collect();
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain(units.iter().flat_map(|u| u.to_be_bytes()))
            .collect();
        assert_eq!(text_of_file(&le).unwrap(), "kib1-req-\u{e9}\r\n");
        assert_eq!(text_of_file(&be).unwrap(), "kib1-req-\u{e9}\r\n");
        // Half a letter, a lone surrogate and plain binary are refused.
        assert!(text_of_file(&[0xFF, 0xFE, 0x41]).is_err());
        assert!(text_of_file(&[0xFF, 0xFE, 0x00, 0xD8]).is_err());
        assert!(text_of_file(&[0x80, 0x81]).is_err());
    }
}
