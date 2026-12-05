//! The address of a hub. Two shapes:
//!
//! * `http://[token@]host[:port]`: the plain road, with a shared token.
//! * `khub://<hub key>[:<secret>]@host[:port]`: the secure road (ADR-0023).
//!   The hub key is its public key, 64 hex digits, pinned by the device. The
//!   secret is 64 hex digits and is mixed into every key of the channel.
//!
//! The secret rides in the address so one pasted line is all a new device
//! needs. It is taken out and kept apart from the address as soon as the line
//! is read. The hub key is public and stays in the address.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubUrl {
    pub host: String,
    pub port: u16,
    /// The plain road's token, or the secure road's secret in hex.
    pub token: Option<String>,
    /// Set for a `khub://` address: the hub's public key.
    pub hub_public: Option<[u8; 32]>,
}

pub const DEFAULT_PORT: u16 = 8787;

impl HubUrl {
    pub fn parse(s: &str) -> Result<HubUrl, String> {
        let s = s.trim();
        let (rest, secure) = match (s.strip_prefix("khub://"), s.strip_prefix("http://")) {
            (Some(r), _) => (r, true),
            (None, Some(r)) => (r, false),
            _ if s.starts_with("https://") => {
                return Err("https:// is not supported by this build. Use the khub:// line the hub prints, or a tunnel or VPN that already encrypts the road (docs/HUB.md)".into());
            }
            _ => return Err("a hub address starts with khub:// (or http://)".into()),
        };
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() || rest.contains(['/', '?', '#', ' ']) {
            return Err("a hub address looks like http://host:8787".into());
        }
        let (userinfo, hostport) = match rest.rsplit_once('@') {
            Some((t, h)) if !t.is_empty() => (Some(t), h),
            Some(_) => return Err("the key before @ is empty".into()),
            None => (None, rest),
        };
        let (token, hub_public) = if secure {
            let info = userinfo.ok_or("a khub:// address needs the hub's key before the @")?;
            let (pubkey, psk) = match info.split_once(':') {
                Some((p, k)) => (p, Some(k)),
                None => (info, None),
            };
            let key = kibiina_core::hex::decode_array::<32>(pubkey)
                .map_err(|_| "the hub key in the address is not 64 hex digits")?;
            if psk.is_some_and(|k| kibiina_core::hex::decode_array::<32>(k).is_err()) {
                return Err("the secret in the address is not 64 hex digits".into());
            }
            (psk.map(str::to_string), Some(key))
        } else {
            (userinfo.map(str::to_string), None)
        };
        if token.as_deref().is_some_and(|t| {
            !t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            return Err("the token may only hold letters, digits, - and _".into());
        }
        let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
            let (h, tail) = v6.split_once(']').ok_or("an unclosed [ in the address")?;
            let port = match tail.strip_prefix(':') {
                Some(p) => p.parse().map_err(|_| "the port is not a number")?,
                None if tail.is_empty() => DEFAULT_PORT,
                None => return Err("text after ] in the address".into()),
            };
            (h.to_string(), port)
        } else if let Some((h, p)) = hostport.rsplit_once(':') {
            (
                h.to_string(),
                p.parse().map_err(|_| "the port is not a number")?,
            )
        } else {
            (hostport.to_string(), DEFAULT_PORT)
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'_'))
        {
            return Err("the host name has odd characters".into());
        }
        if port == 0 {
            return Err("the port cannot be 0".into());
        }
        Ok(HubUrl {
            host,
            port,
            token,
            hub_public,
        })
    }

    /// `host:port`, for connecting and for the `Host` header.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The address with no token in it: safe to keep, to show and to log.
    pub fn without_token(&self) -> String {
        match &self.hub_public {
            Some(k) => format!(
                "khub://{}@{}",
                kibiina_core::hex::encode(k),
                self.authority()
            ),
            None => format!("http://{}", self.authority()),
        }
    }

    /// The secure road's secret, when the address carried one.
    pub fn psk(&self) -> Option<[u8; 32]> {
        self.token
            .as_deref()
            .and_then(|t| kibiina_core::hex::decode_array::<32>(t).ok())
    }

    /// The address with the token in it: what a new device is given.
    pub fn with_token(&self, token: &str) -> String {
        match &self.hub_public {
            Some(k) => format!(
                "khub://{}:{token}@{}",
                kibiina_core::hex::encode(k),
                self.authority()
            ),
            None => format!("http://{token}@{}", self.authority()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_shapes_people_paste() {
        let u = HubUrl::parse("http://abc123@192.168.1.5:8787/").unwrap();
        assert_eq!(u.host, "192.168.1.5");
        assert_eq!(u.port, 8787);
        assert_eq!(u.token.as_deref(), Some("abc123"));
        assert_eq!(u.without_token(), "http://192.168.1.5:8787");
        assert_eq!(
            HubUrl::parse("http://hub.example").unwrap().port,
            DEFAULT_PORT
        );
        let v6 = HubUrl::parse("http://[::1]:9000").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("::1", 9000));
        assert_eq!(v6.authority(), "[::1]:9000");
    }

    #[test]
    fn reads_the_secure_line_and_keeps_the_secret_out_of_the_stored_address() {
        let (k, p) = ("ab".repeat(32), "cd".repeat(32));
        let u = HubUrl::parse(&format!("khub://{k}:{p}@192.168.1.5:8787")).unwrap();
        assert_eq!(u.hub_public, Some([0xab; 32]));
        assert_eq!(u.psk(), Some([0xcd; 32]));
        let kept = u.without_token();
        assert_eq!(kept, format!("khub://{k}@192.168.1.5:8787"));
        assert!(!kept.contains(&p));
        let back = HubUrl::parse(&kept).unwrap();
        assert_eq!((back.hub_public, back.psk()), (Some([0xab; 32]), None));
        assert_eq!(u.with_token(&p), format!("khub://{k}:{p}@192.168.1.5:8787"));
    }

    #[test]
    fn refuses_what_it_cannot_do_in_plain_words() {
        assert!(
            HubUrl::parse("https://x")
                .unwrap_err()
                .contains("not supported")
        );
        assert!(HubUrl::parse("khub://x@h").is_err());
        assert!(HubUrl::parse("khub://h").is_err());
        assert!(HubUrl::parse("ftp://x").is_err());
        assert!(HubUrl::parse("http://").is_err());
        assert!(HubUrl::parse("http://x:0").is_err());
        assert!(HubUrl::parse("http://x:99999").is_err());
        assert!(HubUrl::parse("http://@x").is_err());
        assert!(HubUrl::parse("http://a b@x").is_err());
        assert!(HubUrl::parse("http://x/path").is_err());
        assert!(HubUrl::parse("http://x y").is_err());
    }
}
