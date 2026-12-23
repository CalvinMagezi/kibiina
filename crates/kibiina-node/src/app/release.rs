//! The signed release (ADR-0033): what a publisher says about one version of
//! one app, and the carried file that holds it with its bytes.
//!
//! ```text
//! manifest  = [ "kibiina-app/1", app, version, created_ms, prev | null, entry,
//!               [ [path, size, hash] ... sorted by path ] ]
//! release   = [ manifest bytes, ed25519 public key, ed25519 signature,
//!               1 (ML-DSA-65), ml-dsa public key, ml-dsa signature ]
//! carried   = [ "kibiina-app-file/1", release bytes, [ file bytes ... ] ]
//! ```
//!
//! Both signatures must verify. The publisher's key is a seed of its own, not
//! a device key: a phone that holds a circle can write data, never a release.
//! Nothing here reads a file or a clock, so a release can be checked on any
//! device that has the two signature libraries.

use std::collections::BTreeSet;

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::{Entropy, Hasher, Signer, Verifier};
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::{Ed25519Signer, Ed25519Verifier, Suite, pq_sign};

use super::page::{START_PATH, WORKER_PATH};
use super::secrets::find_secrets;
use crate::blob::{MAX_BLOB_BYTES, content_hash};
use crate::keep::check_path;

/// Domain label for everything in this module (spec 01).
pub const LABEL: &str = "circle/v0/app";
const MAGIC: &str = "kibiina-app/1";
const MAGIC_FILE: &str = "kibiina-app-file/1";
/// Most files in one release. A release entry must fit one entry (spec 03).
pub const MAX_FILES: usize = 1000;
/// Most bytes in one release, all files together (G-236).
pub const MAX_APP_BYTES: u64 = 64 << 20;
const MAX_MANIFEST: usize = 256 << 10;
const MAX_APP_NAME: usize = 48;

fn bad(why: &'static str) -> Error {
    Error::BadEncoding(why)
}

fn h(parts: &[&[u8]]) -> [u8; 32] {
    Suite::default().hasher.hash(LABEL, parts)
}

/// An app name: lower case letters, digits and single dashes, so it is safe as
/// a folder name and easy to say aloud.
pub fn check_app_name(name: &str) -> Result<(), &'static str> {
    let ok = !name.is_empty()
        && name.len() <= MAX_APP_NAME
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err("an app name is lower case letters, digits and single dashes, up to 48 characters")
    }
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    /// `content_hash` of the plain bytes, the same hash a blob reference holds.
    pub hash: [u8; 32],
}

/// What the publisher signs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub app: String,
    /// Goes up with every release of one app. A device never goes down (ADR-0033).
    pub version: u64,
    pub created_ms: u64,
    /// The release this one follows, as the publisher knew it. Not enforced:
    /// a phone may have missed one.
    pub prev: Option<[u8; 32]>,
    /// The file a browser opens first.
    pub entry: String,
    pub files: Vec<FileEntry>,
}

impl Manifest {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(7)
            .text(MAGIC)
            .text(&self.app)
            .uint(self.version)
            .uint(self.created_ms);
        match &self.prev {
            Some(p) => e.bytes(p),
            None => e.null(),
        };
        e.text(&self.entry).array(self.files.len() as u64);
        for f in &self.files {
            e.array(3).text(&f.path).uint(f.size).bytes(&f.hash);
        }
        e.finish()
    }

    /// Read a manifest. Strict: the bytes must be exactly what `encode` makes
    /// (so what was signed is what was read), the files sorted and distinct,
    /// every path safe and the entry among the files.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_MANIFEST {
            return Err(bad("the release list is too big"));
        }
        let mut d = Dec::new(bytes);
        if d.array()? != 7 || d.text(32)? != MAGIC {
            return Err(bad("not a release list this version reads"));
        }
        let app = d.text(MAX_APP_NAME)?.to_string();
        check_app_name(&app).map_err(bad)?;
        let version = d.uint()?;
        let created_ms = d.uint()?;
        let prev = if d.null() {
            None
        } else {
            Some(d.bytes_exact::<32>()?)
        };
        let entry = d.text(240)?.to_string();
        let n = d.array()?;
        if n == 0 || n > MAX_FILES as u64 {
            return Err(bad("a release holds between 1 and 1000 files"));
        }
        let mut files = Vec::with_capacity(n as usize);
        let mut total = 0u64;
        for _ in 0..n {
            if d.array()? != 3 {
                return Err(bad("a file line is not three items"));
            }
            let path = d.text(240)?.to_string();
            check_path(&path).map_err(bad)?;
            let size = d.uint()?;
            if size > MAX_BLOB_BYTES as u64 {
                return Err(bad("a file is bigger than 32 MiB"));
            }
            total = total.saturating_add(size);
            files.push(FileEntry {
                path,
                size,
                hash: d.bytes_exact::<32>()?,
            });
        }
        d.end()?;
        if version == 0 {
            return Err(bad("versions start at 1"));
        }
        if total > MAX_APP_BYTES {
            return Err(bad("a release is bigger than 64 MiB"));
        }
        if files.windows(2).any(|w| w[0].path >= w[1].path) {
            return Err(bad("files are not sorted and distinct"));
        }
        if !files.iter().any(|f| f.path == entry) {
            return Err(bad("the first page is not one of the files"));
        }
        let m = Manifest {
            app,
            version,
            created_ms,
            prev,
            entry,
            files,
        };
        if m.encode() != bytes {
            return Err(bad("the release list is not in its one exact form"));
        }
        Ok(m)
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Who signed: the two public keys. Their hash is the **pin** a device keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub ed: [u8; 32],
    pub pq: Vec<u8>,
}

impl Identity {
    /// All 256 bits of a hash over both keys, so a pin holds against a quantum
    /// search too (spec 08 does the same for checkpoints).
    pub fn fingerprint(&self) -> [u8; 32] {
        h(&[b"pin", &self.ed, &self.pq])
    }
}

/// Show a fingerprint in groups of four so it can be read aloud or compared.
pub fn show_fingerprint(fp: &[u8; 32]) -> String {
    let hex = kibiina_core::hex::encode(fp);
    hex.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or("????"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read a fingerprint someone typed or pasted: hex, with spaces or dashes allowed.
pub fn parse_fingerprint(text: &str) -> Result<[u8; 32], Error> {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    kibiina_core::hex::decode_array::<32>(&clean)
}

/// The publisher's secret: 32 bytes, kept offline (ADR-0033). It is not a device key.
pub struct ReleaseKey {
    seed: [u8; 32],
}

impl ReleaseKey {
    pub fn generate(entropy: &dyn Entropy) -> Self {
        let mut seed = [0u8; 32];
        entropy.fill(&mut seed);
        Self { seed }
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self { seed }
    }

    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    fn ed(&self) -> Ed25519Signer {
        Ed25519Signer::from_seed(h(&[b"ed-seed", &self.seed]))
    }

    pub fn identity(&self) -> Identity {
        Identity {
            ed: self.ed().device_id().0,
            pq: pq_sign::release_public(&self.seed),
        }
    }

    /// Sign a manifest with both keys. `None` only if the library cannot sign.
    pub fn sign(&self, manifest: &Manifest, entropy: &dyn Entropy) -> Option<SignedRelease> {
        let manifest_bytes = manifest.encode();
        let ed = self.ed();
        let ed_pub = ed.device_id().0;
        let ed_sig = ed.sign(&ed_message(&manifest_bytes));
        let pq_sig =
            pq_sign::release_sign(&self.seed, &pq_message(&manifest_bytes, &ed_pub), entropy)?;
        Some(SignedRelease {
            manifest_bytes,
            ed_pub,
            ed_sig,
            pq_pub: pq_sign::release_public(&self.seed),
            pq_sig,
        })
    }
}

fn ed_message(manifest: &[u8]) -> [u8; 32] {
    h(&[b"ed-statement", manifest])
}

/// The post-quantum signature covers the manifest, the Ed25519 key and the
/// scheme, so none of them can be swapped for another (as in spec 08).
fn pq_message(manifest: &[u8], ed_pub: &[u8; 32]) -> [u8; 32] {
    h(&[
        b"pq-statement",
        manifest,
        ed_pub,
        &pq_sign::PQ_SUITE_MLDSA65.to_be_bytes(),
    ])
}

/// A manifest with two signatures. Not yet checked: call [`SignedRelease::open`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedRelease {
    pub manifest_bytes: Vec<u8>,
    pub ed_pub: [u8; 32],
    pub ed_sig: Vec<u8>,
    pub pq_pub: Vec<u8>,
    pub pq_sig: Vec<u8>,
}

/// A release whose two signatures verified and whose manifest read cleanly.
/// It says nothing yet about whether the publisher is the one we trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub manifest: Manifest,
    pub identity: Identity,
    /// Names this release: its manifest and its publisher's key.
    pub id: [u8; 32],
}

impl SignedRelease {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(6)
            .bytes(&self.manifest_bytes)
            .bytes(&self.ed_pub)
            .bytes(&self.ed_sig)
            .uint(pq_sign::PQ_SUITE_MLDSA65)
            .bytes(&self.pq_pub)
            .bytes(&self.pq_sig);
        e.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_MANIFEST + 8192 {
            return Err(bad("the signed release is too big"));
        }
        let mut d = Dec::new(bytes);
        if d.array()? != 6 {
            return Err(bad("a signed release is six items"));
        }
        let manifest_bytes = d.bytes(MAX_MANIFEST)?.to_vec();
        let ed_pub = d.bytes_exact::<32>()?;
        let ed_sig = d.bytes_exact::<64>()?.to_vec();
        if d.uint()? != pq_sign::PQ_SUITE_MLDSA65 {
            return Err(Error::UnknownSuite(0));
        }
        let pq_pub = d.bytes_exact::<{ pq_sign::PUBLIC_LEN }>()?.to_vec();
        let pq_sig = d.bytes_exact::<{ pq_sign::SIGNATURE_LEN }>()?.to_vec();
        d.end()?;
        Ok(Self {
            manifest_bytes,
            ed_pub,
            ed_sig,
            pq_pub,
            pq_sig,
        })
    }

    pub fn identity(&self) -> Identity {
        Identity {
            ed: self.ed_pub,
            pq: self.pq_pub.clone(),
        }
    }

    /// Check both signatures and read the manifest. `None` for a signature
    /// that does not verify (either one), `Err` for a manifest that is not valid.
    pub fn open(&self) -> Result<Option<Opened>, Error> {
        let ok = Ed25519Verifier.verify(
            &DeviceId(self.ed_pub),
            &ed_message(&self.manifest_bytes),
            &self.ed_sig,
        ) && pq_sign::release_verify(
            &self.pq_pub,
            &pq_message(&self.manifest_bytes, &self.ed_pub),
            &self.pq_sig,
        );
        if !ok {
            return Ok(None);
        }
        let manifest = Manifest::decode(&self.manifest_bytes)?;
        Ok(Some(Opened {
            id: h(&[b"release", &self.manifest_bytes, &self.ed_pub]),
            identity: self.identity(),
            manifest,
        }))
    }
}

/// A signed release with the bytes of every file: one file that can travel by
/// any road (a chat, a memory card, a cable) and be checked on arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub release: SignedRelease,
    /// In manifest order.
    pub files: Vec<Vec<u8>>,
}

impl Carried {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(3)
            .text(MAGIC_FILE)
            .bytes(&self.release.encode())
            .array(self.files.len() as u64);
        for f in &self.files {
            e.bytes(f);
        }
        e.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() as u64 > MAX_APP_BYTES + (1 << 20) {
            return Err(bad("the app file is too big"));
        }
        let mut d = Dec::new(bytes);
        if d.array()? != 3 || d.text(32)? != MAGIC_FILE {
            return Err(bad("not an app file this version reads"));
        }
        let release = SignedRelease::decode(d.bytes(MAX_MANIFEST + 8192)?)?;
        let n = d.array()?;
        if n > MAX_FILES as u64 {
            return Err(bad("too many files"));
        }
        let mut files = Vec::with_capacity(n as usize);
        for _ in 0..n {
            files.push(d.bytes(MAX_BLOB_BYTES)?.to_vec());
        }
        d.end()?;
        Ok(Self { release, files })
    }

    /// Does every file match the manifest in count, size and hash? The first
    /// that does not is named.
    pub fn check_files(&self, opened: &Opened) -> Result<(), String> {
        let files = &opened.manifest.files;
        if self.files.len() != files.len() {
            return Err("the file count is not the list's".into());
        }
        let hasher = Suite::default().hasher;
        for (entry, bytes) in files.iter().zip(&self.files) {
            if bytes.len() as u64 != entry.size || content_hash(&hasher, bytes) != entry.hash {
                return Err(entry.path.clone());
            }
        }
        Ok(())
    }
}

/// Everything `pack` needs besides the folder.
pub struct PackInput<'a> {
    pub app: &'a str,
    pub version: u64,
    pub created_ms: u64,
    pub prev: Option<[u8; 32]>,
    pub entry: &'a str,
    /// Paths that look like a secret and were looked at anyway (G-240).
    pub allow_secrets: &'a [String],
}

/// Build a signed, carried release from files already read: `(path, bytes)`.
pub fn pack(
    key: &ReleaseKey,
    input: &PackInput<'_>,
    mut files: Vec<(String, Vec<u8>)>,
    entropy: &dyn Entropy,
) -> Result<Carried, Error> {
    check_app_name(input.app).map_err(bad)?;
    if !find_secrets(&files, input.allow_secrets).is_empty() {
        return Err(bad(
            "a file looks like a key or a password, and a release is public",
        ));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let hasher = Suite::default().hasher;
    let mut seen = BTreeSet::new();
    let mut entries = Vec::with_capacity(files.len());
    for (path, bytes) in &files {
        check_path(path).map_err(bad)?;
        if path == START_PATH || path == WORKER_PATH {
            return Err(bad(
                "kibiina-start.js and kibiina-sw.js are added by app serve",
            ));
        }
        if !seen.insert(path.clone()) {
            return Err(bad("two files have one path"));
        }
        entries.push(FileEntry {
            path: path.clone(),
            size: bytes.len() as u64,
            hash: content_hash(&hasher, bytes),
        });
    }
    let manifest = Manifest {
        app: input.app.to_string(),
        version: input.version,
        created_ms: input.created_ms,
        prev: input.prev,
        entry: input.entry.to_string(),
        files: entries,
    };
    // Refuse here what a device would refuse later, so a bad release is never signed.
    Manifest::decode(&manifest.encode())?;
    let release = key
        .sign(&manifest, entropy)
        .ok_or(bad("the post-quantum signature could not be made"))?;
    Ok(Carried {
        release,
        files: files.into_iter().map(|(_, b)| b).collect(),
    })
}
