//! Text a person can paste into a chat: join requests and invites.
//!
//! `kib1-` then base32 in groups of five, with a four-byte check at the end so
//! a mistyped or cut-off code is caught before anything is done with it. The
//! check is not security: invites carry only sealed keys and public values.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::Hasher;
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, Epoch};
use kibiina_core::suite::{AgreementPublic, MAX_AGREEMENT_LEN, check_public};

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const CHECK_LABEL: &str = "circle/v0/invite-check";
/// Longest code we will read, in characters. An invite for a long-lived circle
/// carries one sealed key per epoch, so this leaves room for hundreds.
/// Longest sealed key in an invite: a hybrid box around a 32 byte key is 1,193 bytes.
const MAX_SEALED_KEY: usize = 2048;
pub const MAX_CODE_CHARS: usize = 64 * 1024;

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
    let rest = code
        .trim()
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
        let mut e = Enc::new();
        e.array(3).bytes(&self.circle.0).text(&self.tag);
        e.array(self.sealed_keys.len() as u64);
        for (epoch, s) in &self.sealed_keys {
            e.array(2).uint(u64::from(epoch.0)).bytes(s);
        }
        wrap(hasher, "inv", e.finish())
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
}
