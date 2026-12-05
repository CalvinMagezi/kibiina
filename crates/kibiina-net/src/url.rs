//! The address of a hub: `http://[token@]host[:port]`. The token rides in the
//! address so one pasted line is all a new device needs. It is taken out and
//! kept apart from the address as soon as the line is read.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubUrl {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
}

pub const DEFAULT_PORT: u16 = 8787;

impl HubUrl {
    pub fn parse(s: &str) -> Result<HubUrl, String> {
        let s = s.trim();
        let rest = s.strip_prefix("http://").ok_or_else(|| {
            if s.starts_with("https://") {
                "https:// is not supported by this build. Use http:// on your own network, or a tunnel or VPN that already encrypts the road (docs/HUB.md)".to_string()
            } else {
                "a hub address starts with http://".to_string()
            }
        })?;
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() || rest.contains(['/', '?', '#', ' ']) {
            return Err("a hub address looks like http://host:8787".into());
        }
        let (token, hostport) = match rest.rsplit_once('@') {
            Some((t, h)) if !t.is_empty() => (Some(t.to_string()), h),
            Some(_) => return Err("the token before @ is empty".into()),
            None => (None, rest),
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
        Ok(HubUrl { host, port, token })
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
        format!("http://{}", self.authority())
    }

    /// The address with the token in it: what a new device is given.
    pub fn with_token(&self, token: &str) -> String {
        format!("http://{token}@{}", self.authority())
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
    fn refuses_what_it_cannot_do_in_plain_words() {
        assert!(
            HubUrl::parse("https://x")
                .unwrap_err()
                .contains("not supported")
        );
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
