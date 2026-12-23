//! A release is public code, copied to every phone and every chat it passes
//! through (ADR-0035 point 4). Refuse at pack time what looks like a secret
//! (G-240). This catches mistakes, not a person who means to hide one.

/// File endings that hold keys or settings with secrets.
const SECRET_ENDINGS: [&str; 7] = [".env", ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"];
const SECRET_NAMES: [&str; 4] = ["id_rsa", "id_ed25519", "id_ecdsa", "credentials.json"];

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// A PEM private key with its body, not only the header line (libraries that
/// read keys carry the header as a string).
fn has_private_key(bytes: &[u8]) -> bool {
    let mark = b"PRIVATE KEY-----";
    bytes
        .windows(mark.len())
        .enumerate()
        .filter(|(_, w)| *w == mark)
        .any(|(i, _)| {
            bytes[i + mark.len()..]
                .iter()
                // A key in a string has its line ends written as \n.
                .skip_while(|b| matches!(b, b'\r' | b'\n' | b'\\' | b'n' | b'r'))
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
                .count()
                >= 40
        })
}

/// Why this file should not be published, if it looks like a secret.
pub fn looks_secret(path: &str, bytes: &[u8]) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if SECRET_NAMES.contains(&name.as_str())
        || SECRET_ENDINGS.iter().any(|e| name.ends_with(e))
        || (name.starts_with("service-account") && name.ends_with(".json"))
    {
        return Some("its name is that of a key or a settings file with secrets");
    }
    // The publisher's own key is the worst thing that could be in the folder.
    if bytes.starts_with(b"kibiina-app-key/") {
        return Some("it is a publisher key");
    }
    if has_private_key(bytes) {
        return Some("it holds a private key");
    }
    // Built from parts so this file does not look like one.
    if contains(bytes, concat!("sk_", "live_").as_bytes()) {
        return Some("it holds what looks like a live payment key");
    }
    None
}

/// Every file of a release that looks like a secret, with the reason. Paths in
/// `allow` were looked at by the publisher and are left alone.
pub fn find_secrets(files: &[(String, Vec<u8>)], allow: &[String]) -> Vec<(String, &'static str)> {
    files
        .iter()
        .filter(|(p, _)| !allow.contains(p))
        .filter_map(|(p, b)| looks_secret(p, b).map(|why| (p.clone(), why)))
        .collect()
}
