//! Lock a small secret under a passphrase (ADR-0060), for the publisher key file.
//!
//! Argon2id turns the passphrase and a random salt into a 256-bit key, and
//! XChaCha20-Poly1305 seals the secret with it. Both are the constructions the
//! rest of Kibiina already uses (ADR-0006). There is no public key step, so a
//! quantum computer has nothing to take apart: what stands between a stolen
//! file and its contents is the passphrase and the cost of each guess.

use argon2::{Algorithm, Argon2, Params, Version};
use kibiina_core::crypto::{Aead, Entropy};

use crate::XChaChaAead;
use crate::recovery::Argon;

/// What a new publisher key file costs to open, once per try: 256 MiB and three
/// passes. About a second on a laptop. The publisher opens it a few times a
/// month, on a computer; no phone ever does.
pub const PUBLISHER: Argon = Argon {
    m_kib: 256 * 1024,
    t: 3,
    p: 1,
};

/// The most a file may ask a reader to spend, so a damaged or planted file
/// cannot make the command take all of the memory or run for hours.
pub const MAX_M_KIB: u32 = 1024 * 1024;
pub const MAX_T: u32 = 10;
pub const MAX_P: u32 = 4;

pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;

/// A sealed secret and what is needed to open it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub cost: Argon,
    pub salt: [u8; SALT_LEN],
    pub nonce: [u8; NONCE_LEN],
    pub sealed: Vec<u8>,
}

/// Is this a cost a reader will agree to pay?
pub fn cost_ok(cost: Argon) -> bool {
    (1..=MAX_P).contains(&cost.p)
        && (1..=MAX_T).contains(&cost.t)
        && cost.m_kib >= 8 * cost.p
        && cost.m_kib <= MAX_M_KIB
}

fn derive(passphrase: &[u8], salt: &[u8], cost: Argon) -> Option<[u8; 32]> {
    if !cost_ok(cost) {
        return None;
    }
    let params = Params::new(cost.m_kib, cost.t, cost.p, Some(32)).ok()?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase, salt, &mut key)
        .ok()?;
    Some(key)
}

/// The bytes the seal is bound to: the caller's label and every setting.
fn bound(context: &[u8], cost: Argon, salt: &[u8; SALT_LEN]) -> Vec<u8> {
    let mut out = Vec::with_capacity(context.len() + 8 + 12 + SALT_LEN);
    out.extend_from_slice(&(context.len() as u64).to_be_bytes());
    out.extend_from_slice(context);
    for n in [cost.m_kib, cost.t, cost.p] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(salt);
    out
}

/// Seal `secret` under `passphrase`. `context` names what the secret is, and
/// opening needs the same one. `None` only for a cost out of range.
pub fn lock(
    passphrase: &[u8],
    context: &[u8],
    secret: &[u8],
    cost: Argon,
    entropy: &dyn Entropy,
) -> Option<Locked> {
    let mut salt = [0u8; SALT_LEN];
    entropy.fill(&mut salt);
    let mut nonce = [0u8; NONCE_LEN];
    entropy.fill(&mut nonce);
    let key = derive(passphrase, &salt, cost)?;
    let sealed = XChaChaAead.seal(&key, &nonce, &bound(context, cost, &salt), secret);
    Some(Locked {
        cost,
        salt,
        nonce,
        sealed,
    })
}

/// Open what [`lock`] made. `None` for a wrong passphrase, a wrong context, a
/// changed file or a cost out of range: nobody can tell these apart.
pub fn open(passphrase: &[u8], context: &[u8], locked: &Locked) -> Option<Vec<u8>> {
    let key = derive(passphrase, &locked.salt, locked.cost)?;
    XChaChaAead.open(
        &key,
        &locked.nonce,
        &bound(context, locked.cost, &locked.salt),
        &locked.sealed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OsEntropy;
    use crate::recovery::TEST_ONLY_WEAK;

    fn locked() -> Locked {
        lock(
            b"a throwaway test phrase",
            b"test",
            b"the secret",
            TEST_ONLY_WEAK,
            &OsEntropy,
        )
        .unwrap()
    }

    #[test]
    fn opens_only_with_the_passphrase_and_the_context_it_was_locked_with() {
        let l = locked();
        assert_eq!(
            open(b"a throwaway test phrase", b"test", &l).unwrap(),
            b"the secret"
        );
        assert!(open(b"a throwaway test phrasE", b"test", &l).is_none());
        assert!(open(b"a throwaway test phrase", b"tesu", &l).is_none());
    }

    #[test]
    fn any_change_to_what_is_stored_stops_it_opening() {
        let good = locked();
        let tries: [fn(&mut Locked); 5] = [
            |l| l.salt[0] ^= 1,
            |l| l.nonce[0] ^= 1,
            |l| l.sealed[0] ^= 1,
            |l| l.cost.t += 1,
            |l| l.cost.m_kib += 8,
        ];
        for change in tries {
            let mut l = good.clone();
            change(&mut l);
            assert!(open(b"a throwaway test phrase", b"test", &l).is_none());
        }
    }

    #[test]
    fn a_file_cannot_ask_for_more_than_a_reader_agrees_to() {
        // Refused before any memory is taken: these would take minutes or fail.
        for cost in [
            Argon {
                m_kib: u32::MAX,
                t: 3,
                p: 1,
            },
            Argon {
                m_kib: 64,
                t: u32::MAX,
                p: 1,
            },
            Argon {
                m_kib: 64,
                t: 1,
                p: 0,
            },
            Argon {
                m_kib: 1,
                t: 1,
                p: 1,
            },
        ] {
            assert!(!cost_ok(cost), "{cost:?}");
            let mut l = locked();
            l.cost = cost;
            assert!(open(b"a throwaway test phrase", b"test", &l).is_none());
        }
        assert!(cost_ok(PUBLISHER));
    }

    #[test]
    fn two_locks_of_one_secret_share_nothing() {
        let (a, b) = (locked(), locked());
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.sealed, b.sealed);
    }
}
