//! Blobs: photographs of paper record books and other big things (spec 07).
//!
//! A blob is cut into 64 KiB chunks. Each chunk is sealed under a key made from
//! the epoch key and the blob's own content hash, with a nonce made from that
//! key and the chunk's place, so the same photo added twice gives the same
//! sealed chunks and is stored once. A chunk is named by the hash of its sealed
//! bytes, so a fetched chunk is checked before use, and the store cannot tell
//! which known file a circle holds, since the key depends on the epoch key.
//!
//! The protocol never parses payloads (ADR-0004). This is a layer an app uses:
//! it hands the app a [`BlobRef`] to put in its own entry, and takes one back.

use kibiina_core::crypto::{Aead, Hasher};
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::{CircleId, Epoch};

/// Bytes in a chunk before sealing, for a large file.
pub const CHUNK_BYTES: usize = 64 * 1024;
/// Bytes in a chunk of a small file: a photographed page. A chunk is one request
/// that cannot resume part way, so on a link that drops every few tens of
/// kilobytes it must be short enough to finish between two drops (G-153).
pub const SMALL_CHUNK_BYTES: usize = 16 * 1024;
/// Files up to this size use the small chunk. Past it the list of chunk hashes
/// in the record would grow for no gain.
pub const SMALL_FILE_BYTES: usize = 2 << 20;

/// The chunk size the writer uses for a file of `len` bytes. Readers do not
/// need it: the record lists the chunks, so any size opens.
pub fn chunk_size(len: usize) -> usize {
    if len <= SMALL_FILE_BYTES {
        SMALL_CHUNK_BYTES
    } else {
        CHUNK_BYTES
    }
}
/// Largest blob we accept: a photographed page is a few hundred kilobytes.
pub const MAX_BLOB_BYTES: usize = 32 << 20;

/// Domain labels (spec 01).
pub const LABEL_BLOB_KEY: &str = "circle/v0/blob-key";
pub const LABEL_BLOB_CHUNK: &str = "circle/v0/blob-chunk";

/// Sealed chunks as `(hash, bytes)`, in order.
pub type SealedChunks = Vec<([u8; 32], Vec<u8>)>;

/// What an app keeps in its entry to find a blob again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobRef {
    pub epoch: Epoch,
    /// Size of the blob in bytes.
    pub size: u64,
    /// Hash of the whole plain blob.
    pub content: [u8; 32],
    /// Hash of each sealed chunk, in order. Also the chunk's name in the store.
    pub chunks: Vec<[u8; 32]>,
}

/// The directory of blob chunks for an epoch: derived from the epoch key, so a
/// store cannot link it to a circle.
pub fn blob_dir(hasher: &dyn Hasher, epoch_key: &[u8; 32], circle: &CircleId) -> String {
    let h = hasher.hash(LABEL_BLOB_KEY, &[b"dir", epoch_key, &circle.0]);
    format!("blobs/{}/", hex::encode(&h[..8]))
}

fn chunk_key(hasher: &dyn Hasher, epoch_key: &[u8; 32], content: &[u8; 32]) -> [u8; 32] {
    hasher.hash(LABEL_BLOB_KEY, &[b"key", epoch_key, content])
}

fn chunk_nonce(hasher: &dyn Hasher, key: &[u8; 32], index: u32) -> [u8; 24] {
    let h = hasher.hash(LABEL_BLOB_KEY, &[b"nonce", key, &index.to_be_bytes()]);
    h[..24].try_into().expect("32 bytes")
}

/// What binds a chunk to its place in this blob.
fn chunk_aad(content: &[u8; 32], index: u32, count: u32) -> Vec<u8> {
    let mut a = content.to_vec();
    a.extend_from_slice(&index.to_be_bytes());
    a.extend_from_slice(&count.to_be_bytes());
    a
}

/// The hash that names a blob's plain bytes. An app can compare it with a
/// reference's `content` to tell whether a file changed, without sealing it.
pub fn content_hash(hasher: &dyn Hasher, bytes: &[u8]) -> [u8; 32] {
    hasher.hash(LABEL_BLOB_KEY, &[b"content", bytes])
}

/// Seal a blob. Returns the reference and the sealed chunks as
/// `(hash, bytes)`, in order. Nothing is stored here.
pub fn seal_blob(
    hasher: &dyn Hasher,
    aead: &dyn Aead,
    epoch_key: &[u8; 32],
    epoch: Epoch,
    bytes: &[u8],
) -> Result<(BlobRef, SealedChunks), Error> {
    if bytes.is_empty() {
        return Err(Error::BadEncoding("an empty file is not a record"));
    }
    if bytes.len() > MAX_BLOB_BYTES {
        return Err(Error::BadEncoding(
            "that file is too big: make the photo smaller",
        ));
    }
    let content = content_hash(hasher, bytes);
    let key = chunk_key(hasher, epoch_key, &content);
    let size = chunk_size(bytes.len());
    let count = bytes.len().div_ceil(size) as u32;
    let mut chunks = Vec::with_capacity(count as usize);
    let mut sealed = Vec::with_capacity(count as usize);
    for (i, part) in bytes.chunks(size).enumerate() {
        let i = i as u32;
        let nonce = chunk_nonce(hasher, &key, i);
        let ct = aead.seal(&key, &nonce, &chunk_aad(&content, i, count), part);
        let hash = hasher.hash(LABEL_BLOB_CHUNK, &[&ct]);
        chunks.push(hash);
        sealed.push((hash, ct));
    }
    Ok((
        BlobRef {
            epoch,
            size: bytes.len() as u64,
            content,
            chunks,
        },
        sealed,
    ))
}

/// Open a blob from its reference and its sealed chunks (in the order of the
/// reference). Every chunk is checked against its name, then opened, and the
/// whole is checked against the content hash. Any failure is an error.
pub fn open_blob(
    hasher: &dyn Hasher,
    aead: &dyn Aead,
    epoch_key: &[u8; 32],
    blob: &BlobRef,
    sealed: &[Vec<u8>],
) -> Result<Vec<u8>, Error> {
    if sealed.len() != blob.chunks.len() || blob.chunks.is_empty() {
        return Err(Error::BadEncoding("the picture is missing pieces"));
    }
    if blob.size as usize > MAX_BLOB_BYTES {
        return Err(Error::BadEncoding("that file is too big"));
    }
    let key = chunk_key(hasher, epoch_key, &blob.content);
    let count = blob.chunks.len() as u32;
    let mut out = Vec::with_capacity(blob.size as usize);
    for (i, (ct, want)) in sealed.iter().zip(&blob.chunks).enumerate() {
        let i = i as u32;
        if hasher.hash(LABEL_BLOB_CHUNK, &[ct]) != *want {
            return Err(Error::BadEncoding(
                "a piece of the picture was damaged on the way",
            ));
        }
        let nonce = chunk_nonce(hasher, &key, i);
        let plain = aead
            .open(&key, &nonce, &chunk_aad(&blob.content, i, count), ct)
            .ok_or(Error::OpenFailed)?;
        out.extend_from_slice(&plain);
    }
    if out.len() as u64 != blob.size || content_hash(hasher, &out) != blob.content {
        return Err(Error::BadEncoding(
            "the picture does not match what was saved",
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_crypto::{Sha256Hasher, XChaChaAead};

    const KEY: [u8; 32] = [7; 32];

    fn photo(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn round_trip_across_chunk_sizes() {
        for n in [
            1,
            100,
            SMALL_CHUNK_BYTES - 1,
            SMALL_CHUNK_BYTES,
            SMALL_CHUNK_BYTES + 1,
            5 * SMALL_CHUNK_BYTES + 17,
            SMALL_FILE_BYTES,
            SMALL_FILE_BYTES + 1,
            CHUNK_BYTES + SMALL_FILE_BYTES + 17,
        ] {
            let data = photo(n);
            let (r, chunks) =
                seal_blob(&Sha256Hasher, &XChaChaAead, &KEY, Epoch(0), &data).unwrap();
            assert_eq!(r.chunks.len(), n.div_ceil(chunk_size(n)));
            let sealed: Vec<Vec<u8>> = chunks.into_iter().map(|(_, b)| b).collect();
            assert_eq!(
                open_blob(&Sha256Hasher, &XChaChaAead, &KEY, &r, &sealed).unwrap(),
                data
            );
        }
    }

    #[test]
    fn the_same_photo_twice_gives_the_same_chunks_and_another_circle_does_not() {
        let data = photo(200_000);
        let a = seal_blob(&Sha256Hasher, &XChaChaAead, &KEY, Epoch(0), &data)
            .unwrap()
            .0;
        let b = seal_blob(&Sha256Hasher, &XChaChaAead, &KEY, Epoch(0), &data)
            .unwrap()
            .0;
        assert_eq!(a, b, "so the store keeps it once");
        let c = seal_blob(&Sha256Hasher, &XChaChaAead, &[8; 32], Epoch(0), &data)
            .unwrap()
            .0;
        assert_ne!(
            a.chunks, c.chunks,
            "a store cannot tell that two circles hold one file"
        );
        assert_eq!(a.content, c.content);
    }

    #[test]
    fn damage_the_wrong_key_and_the_wrong_order_are_all_refused() {
        let data = photo(3 * SMALL_CHUNK_BYTES);
        let (r, chunks) = seal_blob(&Sha256Hasher, &XChaChaAead, &KEY, Epoch(0), &data).unwrap();
        let sealed: Vec<Vec<u8>> = chunks.into_iter().map(|(_, b)| b).collect();
        let open = |k: &[u8; 32], s: &[Vec<u8>], r: &BlobRef| {
            open_blob(&Sha256Hasher, &XChaChaAead, k, r, s)
        };
        let mut bad = sealed.clone();
        bad[1][5] ^= 1;
        assert!(open(&KEY, &bad, &r).is_err(), "a flipped bit");
        assert!(open(&[9; 32], &sealed, &r).is_err(), "the wrong key");
        let mut swapped = sealed.clone();
        swapped.swap(0, 2);
        assert!(
            open(&KEY, &swapped, &r).is_err(),
            "pieces in the wrong order"
        );
        assert!(open(&KEY, &sealed[..2], &r).is_err(), "a missing piece");
        // A chunk from a different blob under the right name is still refused.
        let other = seal_blob(
            &Sha256Hasher,
            &XChaChaAead,
            &KEY,
            Epoch(0),
            &photo(3 * SMALL_CHUNK_BYTES + 1),
        )
        .unwrap()
        .1;
        let mut mixed = sealed.clone();
        mixed[0] = other[0].1.clone();
        assert!(open(&KEY, &mixed, &r).is_err());
    }

    #[test]
    fn limits() {
        assert!(seal_blob(&Sha256Hasher, &XChaChaAead, &KEY, Epoch(0), &[]).is_err());
        assert!(
            seal_blob(
                &Sha256Hasher,
                &XChaChaAead,
                &KEY,
                Epoch(0),
                &vec![0; MAX_BLOB_BYTES + 1]
            )
            .is_err()
        );
    }

    #[test]
    fn the_directory_name_is_a_tag_and_depends_on_the_key() {
        let a = blob_dir(&Sha256Hasher, &KEY, &CircleId([1; 32]));
        assert!(a.starts_with("blobs/") && a.ends_with('/') && a.len() == "blobs/".len() + 17);
        assert_ne!(a, blob_dir(&Sha256Hasher, &[8; 32], &CircleId([1; 32])));
        assert!(kibiina_sync::validate_name(&format!("{a}{}", hex::encode(&[0u8; 32]))).is_ok());
    }
}
