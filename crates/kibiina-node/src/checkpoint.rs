//! Checkpoints and proofs (spec 08): a signed statement of what a circle held at
//! one moment, so a partner can later check that history was not rewritten,
//! without seeing any of the data.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::codec::{decode_header, encode_header};
use kibiina_core::crypto::{Signer, Verifier};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, EntryId};
use kibiina_core::seal::LABEL_ENTRY_ID;
use kibiina_crypto::{Ed25519Verifier, Suite};

use crate::code::{unwrap_code, wrap};
use crate::profile::{Profile, now_ms};
use crate::recover::h;

/// Domain label for checkpoints (spec 01).
pub const LABEL_CHECKPOINT: &str = "circle/v0/checkpoint";
const MAX_AUTHORS: u64 = 4096;
const MAX_CHAIN: u64 = 5_000_000;

/// The short, signed statement a partner keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub circle: CircleId,
    pub moment_ms: u64,
    pub count: u64,
    pub root: [u8; 32],
    pub signer: DeviceId,
    pub signature: Vec<u8>,
}

pub(crate) type Heads = Vec<(DeviceId, u64, EntryId)>;

pub(crate) fn heads_root(heads: &Heads) -> [u8; 32] {
    let parts: Vec<Vec<u8>> = heads
        .iter()
        .map(|(a, s, i)| [a.0.as_slice(), &s.to_be_bytes(), &i.0].concat())
        .collect();
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    h(
        LABEL_CHECKPOINT,
        &[&[b"heads".as_slice()], refs.as_slice()].concat(),
    )
}

pub(crate) fn statement(circle: &CircleId, ms: u64, count: u64, root: &[u8; 32]) -> [u8; 32] {
    h(
        LABEL_CHECKPOINT,
        &[
            b"statement",
            &circle.0,
            &ms.to_be_bytes(),
            &count.to_be_bytes(),
            root,
        ],
    )
}

impl Checkpoint {
    pub fn to_code(&self) -> String {
        let mut e = Enc::new();
        e.array(6)
            .bytes(&self.circle.0)
            .uint(self.moment_ms)
            .uint(self.count)
            .bytes(&self.root)
            .bytes(&self.signer.0)
            .bytes(&self.signature);
        wrap(&Suite::default().hasher, "chk", e.finish())
    }

    pub fn from_code(code: &str) -> Result<Self, Error> {
        let body = unwrap_code(&Suite::default().hasher, "chk", code)?;
        let mut d = Dec::new(&body);
        if d.array()? != 6 {
            return Err(Error::BadEncoding("checkpoint shape"));
        }
        let c = Self {
            circle: CircleId(d.bytes_exact::<32>()?),
            moment_ms: d.uint()?,
            count: d.uint()?,
            root: d.bytes_exact::<32>()?,
            signer: DeviceId(d.bytes_exact::<32>()?),
            signature: d.bytes_exact::<64>()?.to_vec(),
        };
        d.end()?;
        Ok(c)
    }

    /// Does the signature fit the statement?
    pub fn signature_ok(&self) -> bool {
        Ed25519Verifier.verify(
            &self.signer,
            &statement(&self.circle, self.moment_ms, self.count, &self.root),
            &self.signature,
        )
    }
}

fn put_heads(e: &mut Enc, heads: &Heads) {
    e.array(heads.len() as u64);
    for (a, s, i) in heads {
        e.array(3).bytes(&a.0).uint(*s).bytes(&i.0);
    }
}

pub(crate) fn get_heads(d: &mut Dec) -> Result<Heads, Error> {
    let n = d.array()?;
    if n > MAX_AUTHORS {
        return Err(Error::BadEncoding("too many authors"));
    }
    (0..n)
        .map(|_| {
            if d.array()? != 3 {
                return Err(Error::BadEncoding("head shape"));
            }
            Ok((
                DeviceId(d.bytes_exact::<32>()?),
                d.uint()?,
                EntryId(d.bytes_exact::<32>()?),
            ))
        })
        .collect()
}

impl Profile {
    fn current_heads(&self) -> Result<Heads, Error> {
        let c = self.need_circle()?;
        let mut heads: Heads = c
            .log()
            .authors()
            .filter_map(|a| c.log().chain(a).last().map(|e| (*a, e.header.seq, e.id)))
            .collect();
        heads.sort_by_key(|(a, _, _)| *a);
        Ok(heads)
    }

    /// Make a signed checkpoint of what this device holds now, and keep the list
    /// of heads behind it so a proof can be made later.
    pub fn checkpoint(&mut self) -> Result<Checkpoint, Error> {
        let heads = self.current_heads()?;
        let circle = self.need_circle()?.id();
        let count: u64 = heads.iter().map(|(_, s, _)| s).sum();
        let root = heads_root(&heads);
        let ms = now_ms();
        let signature = self
            .device
            .signer
            .sign(&statement(&circle, ms, count, &root));
        let mut e = Enc::new();
        put_heads(&mut e, &heads);
        self.store.kv_set(
            &format!("checkpoint/{}", kibiina_core::hex::encode(&root)),
            &e.finish(),
        )?;
        Ok(Checkpoint {
            circle,
            moment_ms: ms,
            count,
            root,
            signer: self.device_id(),
            signature,
        })
    }

    /// For each author in a checkpoint, the links from the checkpoint to today,
    /// so a partner can see nothing was changed. Needs the checkpoint to have
    /// been made on this device.
    pub fn proof(&self, cp: &Checkpoint) -> Result<Vec<u8>, Error> {
        let stored = self
            .store
            .kv_get(&format!(
                "checkpoint/{}",
                kibiina_core::hex::encode(&cp.root)
            ))?
            .ok_or(Error::BadEncoding(
                "this device did not make that checkpoint",
            ))?;
        let heads = get_heads(&mut Dec::new(&stored))?;
        let c = self.need_circle()?;
        let mut e = Enc::new();
        e.array(2);
        put_heads(&mut e, &heads);
        e.array(heads.len() as u64);
        for (author, seq, _) in &heads {
            let chain = c.log().chain(author);
            let newer = chain.get(*seq as usize..).unwrap_or(&[]);
            e.array(2).bytes(&author.0).array(newer.len() as u64);
            for en in newer {
                let ct_hash = h(LABEL_ENTRY_ID, &[&en.ciphertext]);
                e.array(2).bytes(&encode_header(&en.header)).bytes(&ct_hash);
            }
        }
        Ok(e.finish())
    }
}

/// What a partner learns from a proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// Authors whose history from the checkpoint to now links up unchanged.
    pub authors_checked: usize,
    /// Entries added since the checkpoint, by those authors.
    pub entries_since: u64,
}

/// Check a checkpoint and a proof. Needs no account, no circle and no key
/// except the public key inside the checkpoint.
pub fn verify(cp: &Checkpoint, proof: &[u8]) -> Result<Verified, Error> {
    if !cp.signature_ok() {
        return Err(Error::BadSignature);
    }
    let mut d = Dec::new(proof);
    if d.array()? != 2 {
        return Err(Error::BadEncoding("proof shape"));
    }
    let heads = get_heads(&mut d)?;
    if heads_root(&heads) != cp.root {
        return Err(Error::BadEncoding(
            "the proof does not match the checkpoint",
        ));
    }
    if heads.iter().map(|(_, s, _)| s).sum::<u64>() != cp.count {
        return Err(Error::BadEncoding(
            "the entry count does not match the checkpoint",
        ));
    }
    if d.array()? != heads.len() as u64 {
        return Err(Error::BadEncoding("proof is missing authors"));
    }
    let mut since = 0u64;
    for (author, seq, id) in &heads {
        if d.array()? != 2 || d.bytes_exact::<32>()? != author.0 {
            return Err(Error::BadEncoding("proof lists authors in another order"));
        }
        let n = d.array()?;
        if n > MAX_CHAIN {
            return Err(Error::BadEncoding("proof chain is too long"));
        }
        let (mut at, mut prev) = (*seq, *id);
        for _ in 0..n {
            if d.array()? != 2 {
                return Err(Error::BadEncoding("proof link shape"));
            }
            let header_bytes = d.bytes(4096)?;
            let ct_hash = d.bytes_exact::<32>()?;
            let header = decode_header(header_bytes)?;
            at += 1;
            if header.author != *author
                || header.seq != at
                || header.prev != Some(prev)
                || header.circle != cp.circle
            {
                return Err(Error::BadChain {
                    author: *author,
                    seq: at,
                });
            }
            prev = EntryId(h(LABEL_ENTRY_ID, &[header_bytes, &ct_hash]));
            since += 1;
        }
    }
    d.end()?;
    Ok(Verified {
        authors_checked: heads.len(),
        entries_since: since,
    })
}
