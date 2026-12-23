//! The recovery pointer (spec 06): what a blank device finds in the store with
//! only the recovery words. It holds the circle id and every epoch key, sealed
//! to the recovery member's agreement key, so only the holder of the words can
//! open it. A device that is not the recovery member can still write one, since
//! sealing needs only the public key.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::{Entropy, Hasher, KeyAgreement};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, Epoch};

use crate::blind::{BlindStore, StoreError};
use crate::folder::Keys;

/// Domain label for where a blank device looks (spec 01).
pub const LABEL_RECOVERY_LOCATE: &str = "circle/v0/recovery-locate";

/// 32 hex characters derived from the recovery member's public agreement key.
/// The store sees the tag and nothing that links it to a circle or a person.
pub fn recovery_tag(hasher: &dyn Hasher, recovery_agreement_public: &[u8]) -> String {
    let h = hasher.hash(LABEL_RECOVERY_LOCATE, &[recovery_agreement_public]);
    kibiina_core::hex::encode(&h[..16])
}

/// One pointer per epoch. Each holds every key up to that epoch.
pub fn pointer_name(tag: &str, epoch: Epoch) -> String {
    format!("{tag}/{:08x}.ptr", epoch.0)
}

fn seal(
    boxes: &dyn KeyAgreement,
    recipient: &[u8],
    circle: &CircleId,
    keys: &Keys,
    entropy: &dyn Entropy,
) -> Result<Vec<u8>, StoreError> {
    let mut e = Enc::new();
    e.array(2).bytes(&circle.0).array(keys.count() as u64);
    for (epoch, key) in keys {
        e.array(2).uint(u64::from(epoch.0)).bytes(key);
    }
    boxes
        .seal_to(recipient, &e.finish(), entropy)
        .ok_or_else(unsealable)
}

fn unsealable() -> StoreError {
    StoreError::Io("the recovery key is not a key we can seal to".into())
}

/// What a pointer file says once opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pointer {
    /// The circle and every epoch key up to the file's epoch.
    Circle(CircleId, Keys),
    /// These recovery words were replaced. Written over the old words' directory
    /// by whoever replaced them, so a restore with the old card says so at once,
    /// before it has taken anything from the store.
    Replaced,
}

pub(crate) fn open(
    boxes: &dyn KeyAgreement,
    secret: &[u8; 32],
    bytes: &[u8],
) -> Result<Pointer, Error> {
    let plain = boxes.open_sealed(secret, bytes).ok_or(Error::OpenFailed)?;
    let mut d = Dec::new(&plain);
    if d.array()? != 2 {
        return Err(Error::BadEncoding("pointer shape"));
    }
    let circle = CircleId(d.bytes_exact::<32>()?);
    let n = d.array()?;
    if n == 0 {
        d.end()?;
        return Ok(Pointer::Replaced);
    }
    if n > 4096 {
        return Err(Error::BadEncoding("pointer key count"));
    }
    let mut keys = Keys::new();
    for _ in 0..n {
        if d.array()? != 2 {
            return Err(Error::BadEncoding("pointer key shape"));
        }
        let epoch = u32::try_from(d.uint()?).map_err(|_| Error::BadEncoding("epoch"))?;
        keys.insert(Epoch(epoch), d.bytes_exact::<32>()?);
    }
    d.end()?;
    Ok(Pointer::Circle(circle, keys))
}

/// The name that sorts after every real pointer, so a restore meets it first.
pub fn tombstone_name(tag: &str) -> String {
    format!("{tag}/ffffffff.ptr")
}

/// Mark old recovery words as replaced, in the directory they would look in.
/// Sealed to the old public key like any pointer, so only the old words can
/// read it, and it holds no key. Returns whether a file was written.
pub fn publish_tombstone(
    store: &dyn BlindStore,
    hasher: &dyn Hasher,
    boxes: &dyn KeyAgreement,
    old_recovery_public: &[u8],
    circle: &CircleId,
    entropy: &dyn Entropy,
) -> Result<bool, StoreError> {
    let mut e = Enc::new();
    e.array(2).bytes(&circle.0).array(0);
    let name = tombstone_name(&recovery_tag(hasher, old_recovery_public));
    let sealed = boxes
        .seal_to(old_recovery_public, &e.finish(), entropy)
        .ok_or_else(unsealable)?;
    store.put_if_absent(&name, &sealed)
}

/// Write the pointer for the newest epoch we hold, unless it is already there.
/// Returns whether a file was written.
pub fn publish_pointer(
    store: &dyn BlindStore,
    hasher: &dyn Hasher,
    boxes: &dyn KeyAgreement,
    recovery_agreement_public: &[u8],
    circle: &CircleId,
    keys: &Keys,
    entropy: &dyn Entropy,
) -> Result<bool, StoreError> {
    let Some(newest) = keys.newest() else {
        return Ok(false);
    };
    let name = pointer_name(&recovery_tag(hasher, recovery_agreement_public), newest);
    let sealed = seal(boxes, recovery_agreement_public, circle, keys, entropy)?;
    store.put_if_absent(&name, &sealed)
}

/// Find the newest pointer that opens with these keys. Anything that does not
/// open is skipped: junk in the directory never stops a restore. `Ok(None)`
/// means nothing opened, which is also what a wrong word looks like.
pub fn find_pointer(
    store: &dyn BlindStore,
    hasher: &dyn Hasher,
    boxes: &dyn KeyAgreement,
    secret: &[u8; 32],
    public: &[u8],
) -> Result<Option<Pointer>, StoreError> {
    let tag = recovery_tag(hasher, public);
    let mut names = store.list(&format!("{tag}/"))?;
    names.sort();
    for name in names.iter().rev() {
        if !name.ends_with(".ptr") {
            continue;
        }
        let Some(bytes) = store.get(name)? else {
            continue;
        };
        if let Ok(found) = open(boxes, secret, &bytes) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

// ---- key drops (ADR-0039) ------------------------------------------------------
//
// A member that misses a key cannot name the folders sealed under it, so it may
// not be able to read far enough into an admin's chain to reach the carry that
// holds the key. An admin therefore also leaves the key where the member can
// find it knowing only its own public key. The box is the recovery pointer's:
// the circle id and keys, sealed to one member.
//
// Anyone who can write to the store can leave such a file, so what is in it is
// only a hint. It says which folders to read. A device believes a key once an
// entry in its own log bears it out.

/// Domain label for where a member looks for keys left for it (spec 01).
pub const LABEL_KEY_DROP: &str = "circle/v0/key-drop";

/// Most files a member reads from its directory, and most keys it takes.
const MAX_DROP_FILES: usize = 64;
const MAX_DROP_BYTES: usize = 64 * 1024;
const MAX_DROP_KEYS: usize = 128;

/// The directory a member looks in: 32 hex characters.
pub fn drop_tag(hasher: &dyn Hasher, circle: &CircleId, member_agreement_public: &[u8]) -> String {
    let h = hasher.hash(LABEL_KEY_DROP, &[&circle.0, member_agreement_public]);
    kibiina_core::hex::encode(&h[..16])
}

/// The name of a drop. It says which keys are inside (by a hash of their
/// checks), so writing the same keys twice finds the name taken.
pub fn drop_name(hasher: &dyn Hasher, tag: &str, checks: &[[u8; 32]]) -> String {
    let mut sorted = checks.to_vec();
    sorted.sort_unstable();
    let parts: Vec<&[u8]> = sorted.iter().map(|c| c.as_slice()).collect();
    let h = hasher.hash(LABEL_KEY_DROP, &parts);
    format!("{tag}/{}.ptr", kibiina_core::hex::encode(&h[..8]))
}

/// Leave `keys` for the member who holds `recipient`'s secret.
pub fn publish_key_drop(
    store: &dyn BlindStore,
    name: &str,
    boxes: &dyn KeyAgreement,
    recipient: &[u8],
    circle: &CircleId,
    keys: &Keys,
    entropy: &dyn Entropy,
) -> Result<bool, StoreError> {
    let sealed = seal(boxes, recipient, circle, keys, entropy)?;
    store.put_if_absent(name, &sealed)
}

/// Every key left in `tag` that opens with `secret` and names `circle`. Junk is
/// skipped.
pub fn find_key_drops(
    store: &dyn BlindStore,
    boxes: &dyn KeyAgreement,
    tag: &str,
    secret: &[u8; 32],
    circle: &CircleId,
) -> Result<Keys, StoreError> {
    let mut found = Keys::new();
    let names = store.list(&format!("{tag}/"))?;
    for name in names
        .iter()
        .filter(|n| n.ends_with(".ptr"))
        .take(MAX_DROP_FILES)
    {
        let Some(bytes) = store.get(name)? else {
            continue;
        };
        if bytes.len() > MAX_DROP_BYTES {
            continue;
        }
        if let Ok(Pointer::Circle(c, keys)) = open(boxes, secret, &bytes) {
            if c != *circle {
                continue;
            }
            for (epoch, key) in &keys {
                if found.count() < MAX_DROP_KEYS {
                    found.insert(*epoch, *key);
                }
            }
        }
    }
    Ok(found)
}
