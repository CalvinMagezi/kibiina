//! Request proofs. The hub and its clients share one secret, the token. The
//! token itself never crosses the network. Each request carries
//!
//! ```text
//! Authorization: Kibiina-Proof <64 hex digits>
//! ```
//!
//! which is HMAC-SHA-256, under a key derived from the token, of this text:
//!
//! ```text
//! KIB1\n<METHOD>\n<target>\n<content-length>\n<sha256>\n<total>\n<offset>
//! ```
//!
//! where `target` is the path and query exactly as sent, and the last four
//! lines are the values of `Content-Length`, `X-Kibiina-Sha256`,
//! `X-Kibiina-Total` and `X-Kibiina-Offset`, or `-` when a header is absent.
//!
//! What this gives: someone who watches the road (open Wi-Fi, a shared
//! router) learns no token and cannot make a new request, change one, or
//! change what a write carries. What it does not give: secrecy of the request
//! (the names and sizes are visible, the contents are ciphertext anyway) and
//! protection from replay. A replay of a request can only repeat something
//! idempotent: a write of the same bytes under the same name (answered 412), or
//! a read of ciphertext the watcher already saw. That is why there is no clock
//! and no nonce, which a phone with a wrong date could not satisfy.
//!
//! Browsers send `Authorization: Bearer <token>`, which does put the token on
//! the road. The hub takes it only on loopback, or when told to (ADR-0021).

use kibiina_crypto::mac::{ct_eq, hmac_sha256, sha256};

use crate::http::{BadHeader, Head, hex};

pub const SCHEME: &str = "Kibiina-Proof";

/// Tokens shorter than this are refused: they can be guessed.
pub const MIN_TOKEN: usize = 16;

/// The key that proofs are made under.
pub fn derive_key(token: &str) -> [u8; 32] {
    hmac_sha256(b"kibiina-hub/v1", token.as_bytes())
}

/// The fields a proof covers beyond the method and target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covered {
    pub content_length: Option<u64>,
    pub sha256: Option<String>,
    pub total: Option<u64>,
    pub offset: Option<u64>,
}

impl Covered {
    /// Read the covered values out of a request head, as the sender wrote them.
    pub fn from_head(h: &Head) -> Result<Covered, BadHeader> {
        let num = |name: &str| -> Result<Option<u64>, BadHeader> {
            h.header(name)
                .map(|v| v.parse::<u64>().map_err(|_| BadHeader))
                .transpose()
        };
        Ok(Covered {
            content_length: h.content_length()?,
            sha256: h.header("x-kibiina-sha256").map(str::to_string),
            total: num("x-kibiina-total")?,
            offset: num("x-kibiina-offset")?,
        })
    }
}

fn or_dash(v: Option<String>) -> String {
    v.unwrap_or_else(|| "-".to_string())
}

pub fn proof(key: &[u8; 32], method: &str, target: &str, c: &Covered) -> String {
    let text = format!(
        "KIB1\n{method}\n{target}\n{}\n{}\n{}\n{}",
        or_dash(c.content_length.map(|n| n.to_string())),
        or_dash(c.sha256.clone()),
        or_dash(c.total.map(|n| n.to_string())),
        or_dash(c.offset.map(|n| n.to_string())),
    );
    hex(&hmac_sha256(key, text.as_bytes()))
}

/// The value of the `Authorization` header a client sends.
pub fn header_value(key: &[u8; 32], method: &str, target: &str, c: &Covered) -> String {
    format!("{SCHEME} {}", proof(key, method, target, c))
}

/// How a request was accepted, or why not.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The secure road: the handshake named the device and the roster allows it.
    Channel,
    Proof,
    Bearer,
    No,
}

/// Check a request. `allow_bearer` lets the browser's plain token through.
pub fn check(
    key: &[u8; 32],
    token: &str,
    allow_bearer: bool,
    method: &str,
    target: &str,
    head: &Head,
) -> Verdict {
    let Some(auth) = head.header("authorization") else {
        return Verdict::No;
    };
    if let Some(given) = auth.strip_prefix(&format!("{SCHEME} ")) {
        let Ok(c) = Covered::from_head(head) else {
            return Verdict::No;
        };
        let want = proof(key, method, target, &c);
        return if ct_eq(given.trim().as_bytes(), want.as_bytes()) {
            Verdict::Proof
        } else {
            Verdict::No
        };
    }
    if allow_bearer && let Some(given) = auth.strip_prefix("Bearer ") {
        // Compare digests so neither length nor content leaks by timing.
        return if ct_eq(&sha256(given.trim().as_bytes()), &sha256(token.as_bytes())) {
            Verdict::Bearer
        } else {
            Verdict::No
        };
    }
    Verdict::No
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(auth: &str, extra: &[(&str, &str)]) -> Head {
        let mut h = Head::default();
        h.headers.push(("authorization".into(), auth.into()));
        for (k, v) in extra {
            h.headers.push((k.to_string(), v.to_string()));
        }
        h
    }

    #[test]
    fn a_proof_fits_only_its_own_request() {
        let key = derive_key("0123456789abcdef0123");
        let c = Covered {
            content_length: Some(3),
            sha256: Some("ab".repeat(32)),
            total: None,
            offset: None,
        };
        let value = header_value(&key, "PUT", "/x/y.seg", &c);
        let h = head(
            &value,
            &[
                ("content-length", "3"),
                ("x-kibiina-sha256", &"ab".repeat(32)),
            ],
        );
        assert_eq!(
            check(&key, "t", false, "PUT", "/x/y.seg", &h),
            Verdict::Proof
        );
        // Another method, name, length or digest fails.
        assert_eq!(check(&key, "t", false, "GET", "/x/y.seg", &h), Verdict::No);
        assert_eq!(check(&key, "t", false, "PUT", "/x/z.seg", &h), Verdict::No);
        let h2 = head(
            &value,
            &[
                ("content-length", "4"),
                ("x-kibiina-sha256", &"ab".repeat(32)),
            ],
        );
        assert_eq!(check(&key, "t", false, "PUT", "/x/y.seg", &h2), Verdict::No);
        let h3 = head(
            &value,
            &[
                ("content-length", "3"),
                ("x-kibiina-sha256", &"cd".repeat(32)),
            ],
        );
        assert_eq!(check(&key, "t", false, "PUT", "/x/y.seg", &h3), Verdict::No);
        // A different token fails.
        let other = derive_key("another-token-123456");
        assert_eq!(
            check(&other, "t", false, "PUT", "/x/y.seg", &h),
            Verdict::No
        );
    }

    #[test]
    fn offset_and_total_are_covered() {
        let key = derive_key("0123456789abcdef0123");
        let c = Covered {
            content_length: Some(3),
            sha256: Some("ab".repeat(32)),
            total: Some(9),
            offset: Some(3),
        };
        let value = header_value(&key, "PUT", "/n", &c);
        let ok = [
            ("content-length", "3"),
            ("x-kibiina-total", "9"),
            ("x-kibiina-offset", "3"),
        ];
        let sha = "ab".repeat(32);
        let mut with = ok.to_vec();
        with.push(("x-kibiina-sha256", &sha));
        assert_eq!(
            check(&key, "t", false, "PUT", "/n", &head(&value, &with)),
            Verdict::Proof
        );
        let mut moved = with.clone();
        moved[2] = ("x-kibiina-offset", "0");
        assert_eq!(
            check(&key, "t", false, "PUT", "/n", &head(&value, &moved)),
            Verdict::No
        );
    }

    #[test]
    fn bearer_only_when_allowed() {
        let key = derive_key("0123456789abcdef0123");
        let tok = "0123456789abcdef0123";
        let h = head(&format!("Bearer {tok}"), &[]);
        assert_eq!(check(&key, tok, true, "GET", "/", &h), Verdict::Bearer);
        assert_eq!(check(&key, tok, false, "GET", "/", &h), Verdict::No);
        let wrong = head("Bearer nope-nope-nope-nope", &[]);
        assert_eq!(check(&key, tok, true, "GET", "/", &wrong), Verdict::No);
        assert_eq!(
            check(&key, tok, true, "GET", "/", &Head::default()),
            Verdict::No
        );
    }
}
