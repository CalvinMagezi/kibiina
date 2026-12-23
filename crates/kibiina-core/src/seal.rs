//! Sealing, signing and opening one entry. See `spec/03-entry-format.md`.

use crate::codec::{MAX_PAYLOAD, NONCE_LEN, encode_header};
use crate::crypto::{Aead, Entropy, Hasher, Signer};
use crate::entry::{Entry, Header};
use crate::error::Error;
use crate::ids::EntryId;

/// Domain label for entry ids (spec 01).
pub const LABEL_ENTRY_ID: &str = "circle/v0/entry-id";
/// Domain label for the signature input (spec 01).
pub const LABEL_HEADER_SIG: &str = "circle/v0/header-sig";

/// Domain label for the circle id (spec 01).
pub const LABEL_CIRCLE_ID: &str = "circle/v0/circle-id";

/// Domain label for the check of an epoch key (spec 01, ADR-0039).
pub const LABEL_KEY_CHECK: &str = "circle/v0/key-check";

/// What a sealed epoch key is named by: a hash of the key, its epoch and its
/// circle. A member that opens a box hashes what it found and knows whether it
/// is the key the entry said it was (G-252). The key is 32 random bytes, so the
/// check gives nothing away.
pub fn key_check(
    hasher: &dyn Hasher,
    circle: &crate::ids::CircleId,
    epoch: crate::ids::Epoch,
    key: &[u8; 32],
) -> [u8; 32] {
    hasher.hash(LABEL_KEY_CHECK, &[&circle.0, &epoch.0.to_be_bytes(), key])
}

/// The circle id is the hash of its genesis entry's id. The genesis header
/// carries 32 zero bytes where the circle id would go, since the id cannot
/// name itself.
pub fn circle_id_of(hasher: &dyn Hasher, genesis: &EntryId) -> crate::ids::CircleId {
    crate::ids::CircleId(hasher.hash(LABEL_CIRCLE_ID, &[&genesis.0]))
}

/// The id of an entry: `H(label, header_bytes, H(label, ciphertext))`.
pub fn entry_id(hasher: &dyn Hasher, header_bytes: &[u8], ciphertext: &[u8]) -> EntryId {
    let ct_hash = hasher.hash(LABEL_ENTRY_ID, &[ciphertext]);
    EntryId(hasher.hash(LABEL_ENTRY_ID, &[header_bytes, &ct_hash]))
}

/// The canonical header bytes that go into an entry id. Same as
/// [`crate::codec::encode_header`], named for what the id hashes.
pub fn encode_header_for_id(header: &crate::entry::Header) -> Vec<u8> {
    encode_header(header)
}

/// What the device key signs: the label, then the entry id.
pub fn signing_message(id: &EntryId) -> Vec<u8> {
    let mut m = Vec::with_capacity(LABEL_HEADER_SIG.len() + 32);
    m.extend_from_slice(LABEL_HEADER_SIG.as_bytes());
    m.extend_from_slice(&id.0);
    m
}

/// Seal `payload` under the epoch key, derive the id and sign it.
///
/// The header's author must be the signer. The nonce comes from `entropy`, is
/// 24 bytes and travels in front of the ciphertext. The header is the
/// associated data, so changing any header field breaks opening as well as the
/// signature.
pub fn seal_entry(
    hasher: &dyn Hasher,
    signer: &dyn Signer,
    aead: &dyn Aead,
    entropy: &dyn Entropy,
    epoch_key: &[u8; 32],
    header: Header,
    payload: &[u8],
) -> Result<Entry, Error> {
    if header.author != signer.device_id() {
        return Err(Error::BadEncoding("header author is not the signer"));
    }
    // An entry over the limit would be written here but refused by every reader,
    // this device's own database included on the next start (G-132).
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::BadEncoding(
            "that record is too big: the limit is 1 MiB, send a file as a picture or a kept file",
        ));
    }
    let header_bytes = encode_header(&header);
    let mut nonce = [0u8; NONCE_LEN];
    entropy.fill(&mut nonce);
    let mut ciphertext = nonce.to_vec();
    ciphertext.extend(aead.seal(epoch_key, &nonce, &header_bytes, payload));
    let id = entry_id(hasher, &header_bytes, &ciphertext);
    let signature = signer.sign(&signing_message(&id));
    Ok(Entry {
        id,
        header,
        ciphertext,
        signature,
    })
}

/// Open an entry's payload. Any failure is `OpenFailed`, never more detail.
pub fn open_payload(
    aead: &dyn Aead,
    epoch_key: &[u8; 32],
    entry: &Entry,
) -> Result<Vec<u8>, Error> {
    let (nonce, ct) = entry
        .ciphertext
        .split_at_checked(NONCE_LEN)
        .ok_or(Error::OpenFailed)?;
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::OpenFailed)?;
    aead.open(epoch_key, &nonce, &encode_header(&entry.header), ct)
        .ok_or(Error::OpenFailed)
}
