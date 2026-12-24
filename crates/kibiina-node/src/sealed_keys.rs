//! The circle keys in the database, sealed with the key an app keeps in the
//! system's key store (ADR-0051, G-500). Entries are stored as they travel,
//! sealed under the circle keys, so sealing those keys keeps the records from
//! someone who copies the files without the phone's key.

use kibiina_core::Error;
use kibiina_core::crypto::{Aead, Entropy};
use kibiina_crypto::{OsEntropy, Suite};

/// How a sealed value begins. A plain key is 32 bytes and nothing else.
const SEALED: &[u8; 4] = b"ek1\0";
const AAD: &[u8] = b"kibiina/v0/circle-key/";
const NONCE: usize = 24;

/// Bound to the name it is stored under, so one key cannot pass for another.
fn aad(name: &str) -> Vec<u8> {
    [AAD, name.as_bytes()].concat()
}

/// What to store for `key` under `name`.
pub(crate) fn store_as(wrap: Option<&[u8; 32]>, name: &str, key: &[u8; 32]) -> Vec<u8> {
    let Some(wrap) = wrap else {
        return key.to_vec();
    };
    let mut nonce = [0u8; NONCE];
    OsEntropy.fill(&mut nonce);
    let sealed = Suite::default().aead.seal(wrap, &nonce, &aad(name), key);
    [SEALED.as_slice(), &nonce, &sealed].concat()
}

/// The key stored under `name`, and whether it was stored plain.
pub(crate) fn read(
    wrap: Option<&[u8; 32]>,
    name: &str,
    value: &[u8],
) -> Result<([u8; 32], bool), Error> {
    let damaged = Error::BadEncoding("a stored key is damaged");
    if let Ok(plain) = <[u8; 32]>::try_from(value) {
        return Ok((plain, true));
    }
    let rest = value
        .strip_prefix(SEALED.as_slice())
        .ok_or(damaged.clone())?;
    let wrap = wrap.ok_or(Error::Refused(LOCKED))?;
    let (nonce, sealed) = rest.split_first_chunk::<NONCE>().ok_or(damaged.clone())?;
    let plain = Suite::default()
        .aead
        .open(wrap, nonce, &aad(name), sealed)
        .ok_or(Error::Refused(BAD_KEY))?;
    Ok((plain.as_slice().try_into().map_err(|_| damaged)?, false))
}

/// The same words the device key uses, so that a screen reads both alike.
pub(crate) const LOCKED: &str = "this device's key is locked by the Kibiina app";
pub(crate) const BAD_KEY: &str = "that key does not open this device's secrets";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_key_opens_only_with_its_wrap_and_under_its_name() {
        let (wrap, key) = ([1u8; 32], [2u8; 32]);
        let stored = store_as(Some(&wrap), "key/3", &key);
        assert!(!stored.windows(32).any(|w| w == key));
        assert_eq!(read(Some(&wrap), "key/3", &stored), Ok((key, false)));
        assert_eq!(read(None, "key/3", &stored), Err(Error::Refused(LOCKED)));
        assert!(read(Some(&[9u8; 32]), "key/3", &stored).is_err());
        assert!(read(Some(&wrap), "key/4", &stored).is_err());
        assert!(read(Some(&wrap), "key/3", &stored[..40]).is_err());
        assert_eq!(store_as(None, "key/3", &key), key);
        assert_eq!(read(Some(&wrap), "key/3", &key), Ok((key, true)));
    }
}
