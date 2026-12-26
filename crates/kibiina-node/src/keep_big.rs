//! Files bigger than one blob (ADR-0036).
//!
//! A blob holds at most 32 MiB (spec 07). A backup of a database is bigger.
//! Rather than raise that limit, a big file is cut into parts of 32 MiB, each
//! sealed as an ordinary blob, and a small *manifest* (itself a blob) lists the
//! parts. The log entry holds only the manifest's reference, so an entry stays
//! far below its size limit however big the file is.
//!
//! The protocol reads none of this (ADR-0004). A device that does not know the
//! kind `keep.big` skips the entry, as it skips any kind it does not know.
//!
//! ```text
//! keep.big   keep/2 / path <p> / links / total <n> / size <m> / epoch <n> /
//!            content <hex> / identity <hex> / chunk <hex> ...
//! manifest   keepbig/1 / (part <size> <epoch> <content> / chunk <hex> ...)*
//! ```
//!
//! What keeps a hostile writer from harm. Every field is checked before a byte
//! is read or written:
//!
//! - The total, the part sizes and the number of parts must agree, and no file
//!   is declared bigger than [`MAX_BIG_BYTES`].
//! - The manifest is itself checked against its content hash, and the whole
//!   file against the identity in the entry, which covers every part's hash.
//! - A part is fetched, checked and written one at a time, so memory stays near
//!   one part (32 MiB) however big the file is.
//! - The file appears whole or not at all: it is written next to its place and
//!   renamed over it.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::Epoch;
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use crate::blob::{BlobRef, MAX_BLOB_BYTES, content_hash};
use crate::keep::{read_chunks, write_atomic, write_atomic_with};
use crate::keep_links::{self, Links};
use crate::profile::{Profile, io};

pub const KIND_BIG: &str = "keep.big";
const MANIFEST_MAGIC: &str = "keepbig/1";
/// Bytes in a part: the most one blob can hold.
pub const PART_BYTES: usize = MAX_BLOB_BYTES;
/// Largest file we keep. At 64 KiB pieces the manifest of such a file is under
/// 20 MiB, inside one blob.
pub const MAX_BIG_BYTES: u64 = 16 << 30;
const LABEL_IDENTITY: &str = "circle/v0/keep-big";

/// A big file as the circle holds it: where its manifest is, and what the whole
/// file must hash to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigRef {
    /// Bytes in the whole file.
    pub total: u64,
    /// Hash that covers the total and every part's content hash, in order.
    pub identity: [u8; 32],
    /// The manifest, sealed as a blob.
    pub manifest: BlobRef,
}

/// What `keep` did with one big file.
pub(crate) enum Kept {
    Unchanged,
    /// Sealed and written: the plain bytes sealed, the entry's number in this
    /// device's log, and what identifies the file.
    Written(u64, u64, [u8; 32]),
    Skipped(String),
}

fn bad() -> Error {
    Error::BadEncoding("a kept file's record is not valid")
}

fn field<'a>(line: Option<&'a str>, name: &str) -> Result<&'a str, Error> {
    line.and_then(|l| l.strip_prefix(name))
        .and_then(|l| l.strip_prefix(' '))
        .ok_or_else(bad)
}

/// What identifies a big file: its total and each part's content hash.
pub(crate) fn identity(total: u64, contents: &[[u8; 32]]) -> [u8; 32] {
    use kibiina_core::crypto::Hasher;
    let total = total.to_be_bytes();
    let mut parts: Vec<&[u8]> = vec![b"identity", &total];
    parts.extend(contents.iter().map(|c| c.as_slice()));
    Suite::default().hasher.hash(LABEL_IDENTITY, &parts)
}

/// Read up to `buf.len()` bytes, fewer only at the end of the file.
fn fill(file: &mut fs::File, buf: &mut [u8]) -> Result<usize, Error> {
    let mut at = 0;
    while at < buf.len() {
        let n = file.read(&mut buf[at..]).map_err(io)?;
        if n == 0 {
            break;
        }
        at += n;
    }
    Ok(at)
}

/// The identity of a file on disk, as `keep` and `fetch` compare it. A file that
/// fits one blob is its content hash; a bigger one is read a part at a time.
pub(crate) fn identity_of_file(path: &Path) -> Result<[u8; 32], Error> {
    let suite = Suite::default();
    let mut f = fs::File::open(path).map_err(io)?;
    // A small file needs a small buffer, not a part's worth.
    let len = f.metadata().map_err(io)?.len();
    let mut buf = vec![0u8; (len as usize).clamp(1, PART_BYTES)];
    let mut contents = Vec::new();
    let mut total = 0u64;
    loop {
        let n = fill(&mut f, &mut buf)?;
        if n == 0 && !contents.is_empty() {
            break;
        }
        total += n as u64;
        contents.push(content_hash(&suite.hasher, &buf[..n]));
        // A file that grew after we measured it is read as it was: the next
        // run sees the change.
        if n < buf.len() || buf.len() < PART_BYTES {
            break;
        }
    }
    Ok(match contents.as_slice() {
        [one] => *one,
        _ => identity(total, &contents),
    })
}

fn encode_big(path: &str, links: &Links, big: &BigRef) -> Vec<u8> {
    let m = &big.manifest;
    let mut s = keep_links::head(path, links);
    s += &format!(
        "total {}\nsize {}\nepoch {}\ncontent {}\nidentity {}\n",
        big.total,
        m.size,
        m.epoch.0,
        hex::encode(&m.content),
        hex::encode(&big.identity)
    );
    for c in &m.chunks {
        s.push_str(&format!("chunk {}\n", hex::encode(c)));
    }
    s.into_bytes()
}

/// A `keep.big` record. `links` is `None` for `keep/1`.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub path: String,
    pub links: Option<Links>,
    pub big: BigRef,
}

/// Read a `keep.big` payload. Strict: anything unexpected is refused.
pub(crate) fn decode(payload: &[u8]) -> Result<Decoded, Error> {
    let text = std::str::from_utf8(payload).map_err(|_| bad())?;
    let mut lines = text
        .strip_suffix('\n')
        .ok_or_else(bad)?
        .split('\n')
        .peekable();
    let (path, links) = keep_links::read_head(&mut lines)?;
    let total: u64 = field(lines.next(), "total")?.parse().map_err(|_| bad())?;
    let size: u64 = field(lines.next(), "size")?.parse().map_err(|_| bad())?;
    let epoch: u32 = field(lines.next(), "epoch")?.parse().map_err(|_| bad())?;
    let content = hex::decode_array::<32>(field(lines.next(), "content")?)?;
    let identity = hex::decode_array::<32>(field(lines.next(), "identity")?)?;
    // Only a file that does not fit one blob is written this way.
    if total <= PART_BYTES as u64 || total > MAX_BIG_BYTES {
        return Err(bad());
    }
    if size == 0 || size > MAX_BLOB_BYTES as u64 {
        return Err(bad());
    }
    let chunks = read_chunks(lines, size, bad)?;
    Ok(Decoded {
        path,
        links,
        big: BigRef {
            total,
            identity,
            manifest: BlobRef {
                epoch: Epoch(epoch),
                size,
                content,
                chunks,
            },
        },
    })
}

fn encode_manifest(parts: &[BlobRef]) -> Vec<u8> {
    encode_parts(MANIFEST_MAGIC, parts)
}

/// A list of parts, under the first line that says what kind of list it is.
pub(crate) fn encode_parts(magic: &str, parts: &[BlobRef]) -> Vec<u8> {
    let mut s = format!("{magic}\n");
    for p in parts {
        s.push_str(&format!(
            "part {} {} {}\n",
            p.size,
            p.epoch.0,
            hex::encode(&p.content)
        ));
        for c in &p.chunks {
            s.push_str(&format!("chunk {}\n", hex::encode(c)));
        }
    }
    s.into_bytes()
}

/// Read a manifest and check it against the entry that pointed at it: parts of
/// the right size, adding up to the total, hashing to the identity.
pub(crate) fn decode_manifest(bytes: &[u8], big: &BigRef) -> Result<Vec<BlobRef>, Error> {
    let parts = parse_manifest(bytes, big.total)?;
    let contents: Vec<[u8; 32]> = parts.iter().map(|p| p.content).collect();
    if identity(big.total, &contents) != big.identity {
        return Err(Error::BadEncoding(
            "the list of parts does not match the file that was saved",
        ));
    }
    Ok(parts)
}

/// The shape of a manifest for a file of `total` bytes: parts of the right
/// size, adding up to the total. The hashes are checked by [`decode_manifest`].
pub(crate) fn parse_manifest(bytes: &[u8], total: u64) -> Result<Vec<BlobRef>, Error> {
    parse_parts(bytes, MANIFEST_MAGIC, total, PART_BYTES, PART_BYTES)
}

/// [`parse_manifest`] for a list whose parts are `min` to `max` bytes long,
/// the last one any size up to `max`.
pub(crate) fn parse_parts(
    bytes: &[u8],
    magic: &str,
    total: u64,
    min: usize,
    max: usize,
) -> Result<Vec<BlobRef>, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let mut lines = text.strip_suffix('\n').ok_or_else(bad)?.split('\n');
    if lines.next() != Some(magic) {
        return Err(bad());
    }
    let mut parts: Vec<BlobRef> = Vec::new();
    let mut lines = lines.peekable();
    while let Some(head) = lines.next() {
        let mut f = head.strip_prefix("part ").ok_or_else(bad)?.split(' ');
        let size: u64 = f.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let epoch: u32 = f.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let content = hex::decode_array::<32>(f.next().ok_or_else(bad)?)?;
        if f.next().is_some() || size == 0 || size > max as u64 {
            return Err(bad());
        }
        // Every part but the last is at least `min`, so a hostile list cannot
        // hide short parts, and the part count is bounded by the total.
        if parts.last().is_some_and(|p| p.size < min as u64)
            || parts.len() as u64 >= total.div_ceil(min as u64)
        {
            return Err(bad());
        }
        let mut chunks = Vec::new();
        while let Some(l) = lines.next_if(|l| l.starts_with("chunk ")) {
            chunks.push(l);
        }
        let chunks = read_chunks(chunks.into_iter(), size, bad)?;
        parts.push(BlobRef {
            epoch: Epoch(epoch),
            size,
            content,
            chunks,
        });
    }
    let sum: u64 = parts.iter().map(|p| p.size).sum();
    if sum != total {
        return Err(Error::BadEncoding(
            "the list of parts does not match the file that was saved",
        ));
    }
    Ok(parts)
}

impl Profile {
    /// Seal one blob and keep its pieces on this device, ahead of the entry that
    /// names it.
    fn keep_stash(&self, bytes: &[u8]) -> Result<BlobRef, Error> {
        let (blob, chunks) = self.blob_seal(bytes)?;
        let dir = self.stash_dir(blob.epoch);
        fs::create_dir_all(&dir).map_err(io)?;
        for (hash, sealed) in &chunks {
            let at = dir.join(hex::encode(hash));
            if !at.exists() {
                write_atomic(&at, sealed)?;
            }
        }
        Ok(blob)
    }

    /// Keep one file bigger than a blob. `before` is what the circle holds for
    /// the path now. Reads the file twice when it changed (once to see that, once
    /// to seal) and holds one part in memory at a time.
    pub(crate) fn keep_big_file(
        &mut self,
        path: &str,
        full: &Path,
        before: Option<[u8; 32]>,
        links: &Links,
    ) -> Result<Kept, Error> {
        let now = identity_of_file(full)?;
        if before == Some(now) {
            return Ok(Kept::Unchanged);
        }
        let mut f = fs::File::open(full).map_err(io)?;
        let mut buf = vec![0u8; PART_BYTES];
        let mut parts: Vec<BlobRef> = Vec::new();
        let mut total = 0u64;
        loop {
            let n = fill(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_BIG_BYTES {
                return Ok(Kept::Skipped("bigger than 16 GiB".into()));
            }
            parts.push(self.keep_stash(&buf[..n])?);
            if n < PART_BYTES {
                break;
            }
        }
        let contents: Vec<[u8; 32]> = parts.iter().map(|p| p.content).collect();
        let id = identity(total, &contents);
        if total <= PART_BYTES as u64 || id != now {
            // The file was changed while it was being read: a half old, half
            // new copy is never kept. The next run will see it whole.
            return Ok(Kept::Skipped("it changed while being kept".into()));
        }
        let manifest = self.keep_stash(&encode_manifest(&parts))?;
        let big = BigRef {
            total,
            identity: id,
            manifest,
        };
        // The pieces are on this device before the entry that needs them.
        let written = self.write_entry(
            kibiina_core::entry::EntryClass::Data,
            KIND_BIG,
            &encode_big(path, links, &big),
        )?;
        Ok(Kept::Written(total, written.header.seq, id))
    }

    /// Write a big file to `dest`, fetching parts that are not on this device.
    /// Returns `false` when some part has not reached this device or the store
    /// yet (the ones that did are kept, so the next run only needs the rest).
    pub(crate) fn keep_big_fetch(
        &self,
        big: &BigRef,
        stores: &[&dyn BlindStore],
        dest: &Path,
    ) -> Result<bool, Error> {
        let Some(pieces) = self.keep_pieces(&big.manifest, stores)? else {
            return Ok(false);
        };
        let manifest = self.blob_open(&big.manifest, &pieces)?;
        let parts = decode_manifest(&manifest, big)?;
        // First make sure every part is here, one at a time.
        let mut all = true;
        for part in &parts {
            all &= self.keep_pieces(part, stores)?.is_some();
        }
        if !all {
            return Ok(false);
        }
        write_atomic_with(dest, |out| {
            for part in &parts {
                let pieces = self
                    .keep_pieces(part, &[])
                    .map_err(to_io)?
                    .ok_or_else(|| to_io(Error::Storage("a part went missing".into())))?;
                let bytes = self.blob_open(part, &pieces).map_err(to_io)?;
                out.write_all(&bytes)?;
            }
            Ok(())
        })?;
        Ok(true)
    }
}

fn to_io(e: Error) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(size: u64, chunks: usize, content: u8) -> BlobRef {
        BlobRef {
            epoch: Epoch(0),
            size,
            content: [content; 32],
            chunks: vec![[9; 32]; chunks],
        }
    }

    fn ref_for(parts: &[BlobRef], total: u64) -> BigRef {
        let contents: Vec<[u8; 32]> = parts.iter().map(|p| p.content).collect();
        BigRef {
            total,
            identity: identity(total, &contents),
            manifest: part(10, 1, 7),
        }
    }

    fn encode(path: &str, big: &BigRef) -> Vec<u8> {
        encode_big(path, &Links::default(), big)
    }

    /// 32 MiB at 64 KiB a piece.
    const FULL: usize = PART_BYTES / (64 * 1024);

    #[test]
    fn a_record_must_agree_with_itself() {
        let big = BigRef {
            total: PART_BYTES as u64 + 1,
            identity: [3; 32],
            manifest: part(100, 1, 7),
        };
        let ok = encode("backup/vault.db", &big);
        let got = decode(&ok).unwrap();
        assert_eq!(
            (got.path.as_str(), got.big),
            ("backup/vault.db", big.clone())
        );
        // A file that fits one blob is not written this way, nor one past the cap.
        for total in [0, 1, PART_BYTES as u64, MAX_BIG_BYTES + 1] {
            let mut b = big.clone();
            b.total = total;
            assert!(decode(&encode("a", &b)).is_err(), "{total}");
        }
        // A manifest of no size, one past a blob, the wrong number of pieces.
        for (size, chunks) in [(0, 0), (MAX_BLOB_BYTES as u64 + 1, 513), (100, 2), (100, 0)] {
            let mut b = big.clone();
            b.manifest = part(size, chunks, 7);
            assert!(decode(&encode("a", &b)).is_err(), "{size} {chunks}");
        }
        // Extra lines, a missing newline, another version, a bad path.
        let mut extra = ok.clone();
        extra.extend_from_slice(b"x y\n");
        assert!(decode(&extra).is_err());
        assert!(decode(&ok[..ok.len() - 1]).is_err());
        let v3 = String::from_utf8(ok.clone())
            .unwrap()
            .replacen("keep/2", "keep/3", 1);
        assert!(decode(v3.as_bytes()).is_err());
        assert!(decode(&encode("../a", &big)).is_err());
        assert!(decode(&encode(".hidden", &big)).is_err());
    }

    #[test]
    fn a_manifest_must_agree_with_its_entry() {
        let total = PART_BYTES as u64 * 2 + 5;
        let parts = vec![
            part(PART_BYTES as u64, FULL, 1),
            part(PART_BYTES as u64, FULL, 2),
            part(5, 1, 3),
        ];
        let big = ref_for(&parts, total);
        let ok = encode_manifest(&parts);
        assert_eq!(decode_manifest(&ok, &big).unwrap(), parts);

        // A short part in the middle, a part too many, one too few.
        let mut mid = parts.clone();
        mid.swap(1, 2);
        assert!(decode_manifest(&encode_manifest(&mid), &ref_for(&mid, total)).is_err());
        let mut many = parts.clone();
        many.push(part(5, 1, 4));
        assert!(decode_manifest(&encode_manifest(&many), &ref_for(&many, total + 5)).is_err());
        assert!(decode_manifest(&encode_manifest(&parts[..2]), &big).is_err());
        // A part whose hash was swapped no longer matches the identity.
        let mut swapped = parts.clone();
        swapped[1].content = [9; 32];
        assert!(decode_manifest(&encode_manifest(&swapped), &big).is_err());
        // A part past one blob, an empty part, wrong piece count, junk lines.
        let huge = vec![part(PART_BYTES as u64 + 1, FULL + 1, 1)];
        assert!(decode_manifest(&encode_manifest(&huge), &ref_for(&huge, total)).is_err());
        let few = vec![
            part(PART_BYTES as u64, FULL - 1, 1),
            part(PART_BYTES as u64, FULL, 2),
            part(5, 1, 3),
        ];
        assert!(decode_manifest(&encode_manifest(&few), &ref_for(&few, total)).is_err());
        let mut junk = ok.clone();
        junk.extend_from_slice(b"hello\n");
        assert!(decode_manifest(&junk, &big).is_err());
        assert!(decode_manifest(&ok[..ok.len() - 1], &big).is_err());
        assert!(decode_manifest(b"keepbig/1\n", &big).is_err());
    }

    #[test]
    fn identity_covers_order_and_size() {
        let a = [[1; 32], [2; 32]];
        let b = [[2; 32], [1; 32]];
        assert_ne!(identity(10, &a), identity(10, &b));
        assert_ne!(identity(10, &a), identity(11, &a));
        assert_ne!(identity(10, &a), identity(10, &a[..1]));
    }
}
