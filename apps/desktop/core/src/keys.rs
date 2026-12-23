//! The key that seals this device's secrets, kept by the system: the macOS
//! keychain or the Windows Credential Manager (ADR-0051).
//!
//! The one rule that matters: once a home is sealed, a new key is never made.
//! A keychain that is locked or slow must not turn into records that can never
//! be opened again.

use std::fmt;

use kibiina_core::crypto::Entropy;
use kibiina_core::hex;
use kibiina_crypto::OsEntropy;

/// Where the system keeps the key.
pub trait KeyStore {
    /// `Ok(None)` only when the system says there is none.
    fn get(&self) -> Result<Option<[u8; 32]>, String>;
    fn set(&self, key: &[u8; 32]) -> Result<(), String>;
}

/// What the tray does about the key at start.
#[derive(Clone, PartialEq, Eq)]
pub enum WrapKey {
    /// Give it to the engine with `engine.unlock`.
    Use(String),
    /// The system keeps no keys here. The engine keeps today's file that only
    /// its owner can read. Carries why.
    Unsealed(String),
    /// The home is sealed and its key is not to be had. Carries why.
    Lost(String),
}

impl fmt::Debug for WrapKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // A key is never written to a log.
            WrapKey::Use(_) => f.write_str("Use(..)"),
            WrapKey::Unsealed(why) => write!(f, "Unsealed({why})"),
            WrapKey::Lost(why) => write!(f, "Lost({why})"),
        }
    }
}

/// Read the key, or make one for a home that is not sealed yet.
pub fn wrap_key(store: &dyn KeyStore, sealed: bool) -> WrapKey {
    let fail = |why: String| {
        if sealed {
            WrapKey::Lost(why)
        } else {
            WrapKey::Unsealed(why)
        }
    };
    match store.get() {
        Ok(Some(key)) => WrapKey::Use(hex::encode(&key)),
        Ok(None) if sealed => fail("the system no longer has this device's key".into()),
        Ok(None) => {
            let mut key = [0u8; 32];
            OsEntropy.fill(&mut key);
            // Read it back before anything is sealed with it.
            match store.set(&key).and_then(|()| store.get()) {
                Ok(Some(kept)) if kept == key => WrapKey::Use(hex::encode(&key)),
                Ok(_) => fail("the system did not keep the key".into()),
                Err(why) => fail(why),
            }
        }
        Err(why) => fail(why),
    }
}

/// The system's own store, for the home at `account`.
#[cfg(any(windows, target_os = "macos"))]
pub struct SystemKeys {
    pub account: String,
}

#[cfg(any(windows, target_os = "macos"))]
impl SystemKeys {
    fn entry(&self) -> Result<keyring_core::Entry, String> {
        const SERVICE: &str = "org.kibiina.app";
        #[cfg(target_os = "macos")]
        let entry = {
            let store = apple_native_keyring_store::keychain::Store::new().map_err(said)?;
            keyring_core::Entry::new_in_store(
                &(store as std::sync::Arc<keyring_core::CredentialStore>),
                SERVICE,
                &self.account,
            )
        };
        #[cfg(windows)]
        let entry = {
            let store = windows_native_keyring_store::Store::new().map_err(said)?;
            // This computer only: it never roams with a work account.
            let local = std::collections::HashMap::from([("persistence", "Local")]);
            keyring_core::Entry::new_in_store_with_modifiers(
                &(store as std::sync::Arc<keyring_core::CredentialStore>),
                SERVICE,
                &self.account,
                &local,
            )
        };
        entry.map_err(said)
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn said(e: keyring_core::Error) -> String {
    e.to_string()
}

#[cfg(any(windows, target_os = "macos"))]
impl KeyStore for SystemKeys {
    fn get(&self) -> Result<Option<[u8; 32]>, String> {
        match self.entry()?.get_secret() {
            Ok(bytes) => <[u8; 32]>::try_from(bytes)
                .map(Some)
                .map_err(|_| "the kept key has the wrong size".into()),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(said(e)),
        }
    }

    fn set(&self, key: &[u8; 32]) -> Result<(), String> {
        self.entry()?.set_secret(key).map_err(said)
    }
}

/// Systems without a store the app uses (Linux, for development).
pub struct NoKeys;

impl KeyStore for NoKeys {
    fn get(&self) -> Result<Option<[u8; 32]>, String> {
        Err("this system keeps no keys for the app".into())
    }

    fn set(&self, _: &[u8; 32]) -> Result<(), String> {
        Err("this system keeps no keys for the app".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        kept: RefCell<Option<[u8; 32]>>,
        broken: bool,
        forgets: bool,
    }

    impl KeyStore for Fake {
        fn get(&self) -> Result<Option<[u8; 32]>, String> {
            if self.broken {
                return Err("locked".into());
            }
            Ok(*self.kept.borrow())
        }

        fn set(&self, key: &[u8; 32]) -> Result<(), String> {
            if !self.forgets {
                *self.kept.borrow_mut() = Some(*key);
            }
            Ok(())
        }
    }

    #[test]
    fn a_key_is_made_once_and_read_after() {
        let s = Fake::default();
        let WrapKey::Use(a) = wrap_key(&s, false) else {
            panic!("no key")
        };
        assert_eq!(a.len(), 64);
        assert_eq!(wrap_key(&s, true), WrapKey::Use(a));
    }

    #[test]
    fn a_sealed_home_never_gets_a_new_key() {
        let none = Fake::default();
        assert!(matches!(wrap_key(&none, true), WrapKey::Lost(_)));
        assert!(none.kept.borrow().is_none());
        let locked = Fake {
            broken: true,
            ..Fake::default()
        };
        assert!(matches!(wrap_key(&locked, true), WrapKey::Lost(_)));
    }

    #[test]
    fn a_store_that_does_not_keep_leaves_the_home_unsealed() {
        let s = Fake {
            forgets: true,
            ..Fake::default()
        };
        assert!(matches!(wrap_key(&s, false), WrapKey::Unsealed(_)));
        assert!(matches!(wrap_key(&NoKeys, false), WrapKey::Unsealed(_)));
    }

    #[test]
    fn a_key_never_shows_in_a_log() {
        assert_eq!(format!("{:?}", WrapKey::Use("ab".repeat(32))), "Use(..)");
    }
}
