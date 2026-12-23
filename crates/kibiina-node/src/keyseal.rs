//! `device.key`: this device's two secrets, in a file only its owner can read.
//!
//! An app that has a key store (Android Keystore, macOS keychain, Windows
//! DPAPI) gives the engine a 32 byte wrap key, and the file is then sealed with
//! it (ADR-0051). Without one, the file holds the secrets as hex, as before.
//! Sealing covers this file only: the circle keys in `state.db` are not sealed
//! by it (G-500).

use std::fs;
use std::io::Write;
use std::path::Path;

use kibiina_core::crypto::{Aead, Entropy};
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_crypto::{OsEntropy, Suite};

use crate::profile::{io, random32};

/// The file's name inside a home folder.
pub const FILE: &str = "device.key";
/// The first word of a sealed file.
const SEALED: &str = "kibiina-sealed-key-1";
const AAD: &[u8] = b"kibiina/v0/device-key";

/// The key file is sealed and no key was given.
pub const LOCKED: &str = "this device's key is locked by the Kibiina app";
/// The key given does not open the file.
pub const BAD_KEY: &str = "that key does not open this device's secrets";

/// Whether the device key in `home` is sealed, so a wrap key is needed.
pub fn is_sealed(home: &Path) -> bool {
    fs::read_to_string(home.join(FILE)).is_ok_and(|t| t.starts_with(SEALED))
}

/// This device's `(signing seed, agreement secret)`, made on first use.
pub(crate) fn load_or_make(
    home: &Path,
    wrap: Option<&[u8; 32]>,
) -> Result<([u8; 32], [u8; 32]), Error> {
    let path = home.join(FILE);
    if !path.exists() {
        let (seed, secret) = (random32(), random32());
        write_new(&path, &render(&seed, &secret, wrap))?;
        return Ok((seed, secret));
    }
    // A key file another account could read is closed again, best effort.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    let text = fs::read_to_string(&path).map_err(io)?;
    let text = text.trim();
    if let Some(rest) = text.strip_prefix(SEALED) {
        let key = wrap.ok_or(Error::Refused(LOCKED))?;
        return open(rest, key);
    }
    let (seed, secret) = parse(text)?;
    if wrap.is_some() {
        replace(&path, &render(&seed, &secret, wrap))?;
    }
    Ok((seed, secret))
}

fn parse(text: &str) -> Result<([u8; 32], [u8; 32]), Error> {
    let (a, b) = text
        .trim()
        .split_once(' ')
        .ok_or(Error::BadEncoding("device.key is damaged"))?;
    Ok((hex::decode_array::<32>(a)?, hex::decode_array::<32>(b)?))
}

fn render(seed: &[u8; 32], secret: &[u8; 32], wrap: Option<&[u8; 32]>) -> String {
    let plain = format!("{} {}", hex::encode(seed), hex::encode(secret));
    let Some(key) = wrap else {
        return plain + "\n";
    };
    let mut nonce = [0u8; 24];
    OsEntropy.fill(&mut nonce);
    let sealed = Suite::default()
        .aead
        .seal(key, &nonce, AAD, plain.as_bytes());
    format!(
        "{SEALED} {} {}\n",
        hex::encode(&nonce),
        hex::encode(&sealed)
    )
}

fn open(rest: &str, key: &[u8; 32]) -> Result<([u8; 32], [u8; 32]), Error> {
    let damaged = || Error::BadEncoding("device.key is damaged");
    let (nonce, sealed) = rest.trim().split_once(' ').ok_or_else(damaged)?;
    let nonce = hex::decode_array::<24>(nonce)?;
    let sealed = hex::decode(sealed)?;
    let plain = Suite::default()
        .aead
        .open(key, &nonce, AAD, &sealed)
        .ok_or(Error::Refused(BAD_KEY))?;
    parse(std::str::from_utf8(&plain).map_err(|_| damaged())?)
}

/// Create the file, readable by its owner only. Fails if it is there.
fn write_new(path: &Path, text: &str) -> Result<(), Error> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(io)?;
    f.write_all(text.as_bytes()).map_err(io)?;
    f.sync_all().map_err(io)
}

/// Swap the file for a new one, so a stop half way leaves the old or the new.
fn replace(path: &Path, text: &str) -> Result<(), Error> {
    let tmp = path.with_extension(format!("key.new-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    write_new(&tmp, text)?;
    fs::rename(&tmp, path).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kibiina-keyseal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_sealed_key_opens_only_with_its_wrap_key() {
        let d = dir("seal");
        let key = [7u8; 32];
        let first = load_or_make(&d, Some(&key)).unwrap();
        assert!(is_sealed(&d));
        let text = fs::read_to_string(d.join(FILE)).unwrap();
        assert!(!text.contains(&hex::encode(&first.0)));
        assert_eq!(load_or_make(&d, Some(&key)).unwrap(), first);
        assert_eq!(load_or_make(&d, None).unwrap_err(), Error::Refused(LOCKED));
        assert_eq!(
            load_or_make(&d, Some(&[8u8; 32])).unwrap_err(),
            Error::Refused(BAD_KEY)
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_plain_key_is_sealed_in_place_and_stays_the_same() {
        let d = dir("plain");
        let first = load_or_make(&d, None).unwrap();
        assert!(!is_sealed(&d));
        assert_eq!(load_or_make(&d, Some(&[1u8; 32])).unwrap(), first);
        assert!(is_sealed(&d));
        fs::remove_dir_all(&d).unwrap();
    }
}
