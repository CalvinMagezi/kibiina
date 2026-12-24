//! The signed release (ADR-0033): what a publisher says about one version of
//! one app, and the carried file that holds it with its bytes.
//!
//! ```text
//! manifest  = [ "kibiina-app/2", app, version, created_ms, prev | null, entry,
//!               keys of the spare key,
//!               [ [path, size, hash] ... sorted by path ] ]
//!           | [ "kibiina-app/3", app, version, created_ms, prev | null, entry,
//!               keys of the spare key, rule,
//!               [ [path, size, hash] ... sorted by path ] ]
//! release   = [ manifest bytes, ed25519 public key, ed25519 signature,
//!               1 (ML-DSA-65), ml-dsa public key, ml-dsa signature,
//!               [ approval ... sorted by key ] (only when there is one) ]
//! carried   = [ "kibiina-app-file/2", release bytes, [ key change bytes ... ],
//!               [ file bytes ... ] ]
//! ```
//!
//! Both signatures must verify. The publisher's key is a seed of its own, not
//! a device key: a phone that holds a circle can write data, never a release.
//! Nothing here reads a file or a clock, so a release can be checked on any
//! device that has the two signature libraries.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::Verifier;
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::{Ed25519Verifier, pq_sign};

use crate::keys::{Identity, KeyChange, MAX_CHANGE_BYTES, MAX_CHANGES};
use crate::rule::{Approval, MAX_WITNESSES, Rule};
use crate::{MAX_FILE_BYTES, bad, check_app_name, check_path, file_hash, h};

// Version 2 names the publisher's spare key (ADR-0044). Version 1 was never
// pinned by a real phone and is not read.
const MAGIC: &str = "kibiina-app/2";
// Version 3 is version 2 with a rule: who else must approve (ADR-0063).
const MAGIC_RULED: &str = "kibiina-app/3";
const MAGIC_FILE: &str = "kibiina-app-file/2";
/// Most files in one release. A release entry must fit one entry (spec 03).
pub const MAX_FILES: usize = 1000;
/// Most bytes in one release, all files together (G-236).
pub const MAX_APP_BYTES: u64 = 64 << 20;
const MAX_MANIFEST: usize = 256 << 10;
/// Most bytes of one signed release, approvals and all.
const MAX_SIGNED: usize = MAX_MANIFEST + 8192 + MAX_WITNESSES * 6000;
/// Said when a release has a rule that not enough witnesses met.
pub const NOT_APPROVED: &str =
    "not enough of the people who must approve this release have signed it";
pub const MAX_APP_NAME: usize = 48;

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
    /// Keys hash of the publisher's spare key. It is part of the pin, so only
    /// that spare can ever move a device to another key (ADR-0044).
    pub spare: [u8; 32],
    /// Who else must approve this release, if anyone. Part of the pin.
    pub rule: Option<Rule>,
    pub files: Vec<FileEntry>,
}

impl Manifest {
    /// A sealed app (ADR-0068): the entry is a script, not a page. The shell
    /// runs it where it has no window, so it has no way to reach the network.
    pub fn sealed(&self) -> bool {
        self.entry.ends_with(".js")
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(if self.rule.is_some() { 9 } else { 8 })
            .text(if self.rule.is_some() {
                MAGIC_RULED
            } else {
                MAGIC
            })
            .text(&self.app)
            .uint(self.version)
            .uint(self.created_ms);
        match &self.prev {
            Some(p) => e.bytes(p),
            None => e.null(),
        };
        e.text(&self.entry).bytes(&self.spare);
        if let Some(rule) = &self.rule {
            rule.encode_into(&mut e);
        }
        e.array(self.files.len() as u64);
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
        let ruled = match (d.array()?, d.text(32)?) {
            (8, MAGIC) => false,
            (9, MAGIC_RULED) => true,
            _ => return Err(bad("not a release list this version reads")),
        };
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
        let spare = d.bytes_exact::<32>()?;
        let rule = if ruled {
            Some(Rule::decode_from(&mut d)?)
        } else {
            None
        };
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
            if size > MAX_FILE_BYTES as u64 {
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
            spare,
            rule,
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

/// A manifest with two signatures. Not yet checked: call [`SignedRelease::open`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedRelease {
    pub manifest_bytes: Vec<u8>,
    pub ed_pub: [u8; 32],
    pub ed_sig: Vec<u8>,
    pub pq_pub: Vec<u8>,
    pub pq_sig: Vec<u8>,
    /// Witnesses' approvals, sorted by key. Empty for a release with no rule.
    pub approvals: Vec<Approval>,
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
    pub(crate) fn ed_message(manifest: &[u8]) -> [u8; 32] {
        h(&[b"ed-statement", manifest])
    }

    /// The post-quantum signature covers the manifest, the Ed25519 key and the
    /// scheme, so none of them can be swapped for another (as in spec 08).
    pub(crate) fn pq_message(manifest: &[u8], ed_pub: &[u8; 32]) -> [u8; 32] {
        h(&[
            b"pq-statement",
            manifest,
            ed_pub,
            &pq_sign::PQ_SUITE_MLDSA65.to_be_bytes(),
        ])
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(if self.approvals.is_empty() { 6 } else { 7 })
            .bytes(&self.manifest_bytes)
            .bytes(&self.ed_pub)
            .bytes(&self.ed_sig)
            .uint(pq_sign::PQ_SUITE_MLDSA65)
            .bytes(&self.pq_pub)
            .bytes(&self.pq_sig);
        if !self.approvals.is_empty() {
            e.array(self.approvals.len() as u64);
            for a in &self.approvals {
                a.encode_into(&mut e);
            }
        }
        e.finish()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_SIGNED {
            return Err(bad("the signed release is too big"));
        }
        let mut d = Dec::new(bytes);
        let items = d.array()?;
        if items != 6 && items != 7 {
            return Err(bad("a signed release is six or seven items"));
        }
        let manifest_bytes = d.bytes(MAX_MANIFEST)?.to_vec();
        let ed_pub = d.bytes_exact::<32>()?;
        let ed_sig = d.bytes_exact::<64>()?.to_vec();
        if d.uint()? != pq_sign::PQ_SUITE_MLDSA65 {
            return Err(Error::UnknownSuite(0));
        }
        let pq_pub = d.bytes_exact::<{ pq_sign::PUBLIC_LEN }>()?.to_vec();
        let pq_sig = d.bytes_exact::<{ pq_sign::SIGNATURE_LEN }>()?.to_vec();
        let mut approvals = Vec::new();
        if items == 7 {
            let n = d.array()?;
            if n == 0 || n > MAX_WITNESSES as u64 {
                return Err(bad("between 1 and 8 approvals"));
            }
            for _ in 0..n {
                approvals.push(Approval::decode_from(&mut d)?);
            }
            if approvals
                .windows(2)
                .any(|w: &[Approval]| w[0].ed_pub >= w[1].ed_pub)
            {
                return Err(bad("approvals are not sorted and distinct"));
            }
        }
        d.end()?;
        Ok(Self {
            manifest_bytes,
            ed_pub,
            ed_sig,
            pq_pub,
            pq_sig,
            approvals,
        })
    }

    /// Who says they signed, with the spare its manifest names. Nothing is
    /// checked here: see [`SignedRelease::open`].
    pub fn identity(&self, manifest: &Manifest) -> Identity {
        Identity {
            ed: self.ed_pub,
            pq: self.pq_pub.clone(),
            spare: manifest.spare,
            rule: manifest.rule.clone(),
        }
    }

    /// Put a witness's approval on this release, replacing an earlier one of
    /// theirs.
    pub fn add_approval(&mut self, approval: Approval) {
        self.approvals.retain(|a| a.ed_pub != approval.ed_pub);
        self.approvals.push(approval);
        self.approvals.sort_by_key(|a| a.ed_pub);
    }

    /// Check both signatures, read the manifest, and see that enough witnesses
    /// approved it if it has a rule. `None` for a publisher signature that does
    /// not verify (either one), `Err` for a manifest that is not valid or a
    /// release not approved. This is the check before anything runs.
    pub fn open(&self) -> Result<Option<Opened>, Error> {
        let Some(opened) = self.open_unapproved()? else {
            return Ok(None);
        };
        if let Some(rule) = &opened.manifest.rule {
            if rule.approvals(&self.manifest_bytes, &self.approvals) < usize::from(rule.need()) {
                return Err(Error::Refused(NOT_APPROVED));
            }
        }
        Ok(Some(opened))
    }

    /// [`SignedRelease::open`] without the witnesses, for a witness about to
    /// approve and a publisher collecting approvals. Never for running a
    /// release.
    pub fn open_unapproved(&self) -> Result<Option<Opened>, Error> {
        let ok = Ed25519Verifier.verify(
            &DeviceId(self.ed_pub),
            &Self::ed_message(&self.manifest_bytes),
            &self.ed_sig,
        ) && pq_sign::release_verify(
            &self.pq_pub,
            &Self::pq_message(&self.manifest_bytes, &self.ed_pub),
            &self.pq_sig,
        );
        if !ok {
            return Ok(None);
        }
        let manifest = Manifest::decode(&self.manifest_bytes)?;
        Ok(Some(Opened {
            id: h(&[b"release", &self.manifest_bytes, &self.ed_pub]),
            identity: self.identity(&manifest),
            manifest,
        }))
    }
}

/// A signed release with the bytes of every file: one file that can travel by
/// any road (a chat, a memory card, a cable) and be checked on arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub release: SignedRelease,
    /// The publisher's key changes so far, so a phone that missed one learns
    /// it by the same road as the release (ADR-0044). Each proves itself.
    pub changes: Vec<KeyChange>,
    /// In manifest order.
    pub files: Vec<Vec<u8>>,
}

impl Carried {
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(4)
            .text(MAGIC_FILE)
            .bytes(&self.release.encode())
            .array(self.changes.len() as u64);
        for c in &self.changes {
            e.bytes(&c.encode());
        }
        e.array(self.files.len() as u64);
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
        if d.array()? != 4 || d.text(32)? != MAGIC_FILE {
            return Err(bad("not an app file this version reads"));
        }
        let release = SignedRelease::decode(d.bytes(MAX_SIGNED)?)?;
        let n = d.array()?;
        if n > MAX_CHANGES as u64 {
            return Err(bad("too many key changes"));
        }
        let mut changes = Vec::with_capacity(n as usize);
        for _ in 0..n {
            changes.push(KeyChange::decode(d.bytes(MAX_CHANGE_BYTES)?)?);
        }
        let n = d.array()?;
        if n > MAX_FILES as u64 {
            return Err(bad("too many files"));
        }
        let mut files = Vec::with_capacity(n as usize);
        for _ in 0..n {
            files.push(d.bytes(MAX_FILE_BYTES)?.to_vec());
        }
        d.end()?;
        Ok(Self {
            release,
            changes,
            files,
        })
    }

    /// Does every file match the manifest in count, size and hash? The first
    /// that does not is named.
    pub fn check_files(&self, opened: &Opened) -> Result<(), String> {
        let files = &opened.manifest.files;
        if self.files.len() != files.len() {
            return Err("the file count is not the list's".into());
        }
        for (entry, bytes) in files.iter().zip(&self.files) {
            if bytes.len() as u64 != entry.size || file_hash(bytes) != entry.hash {
                return Err(entry.path.clone());
            }
        }
        Ok(())
    }
}
