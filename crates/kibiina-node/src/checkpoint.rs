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
/// The post-quantum signature scheme in a checkpoint: ML-DSA-65 (spec 08).
pub const PQ_SUITE_MLDSA65: u64 = 1;
const PQ_PUBLIC_LEN: usize = 1952;
const PQ_SIGNATURE_LEN: usize = 3309;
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
    /// A second signature that a quantum computer cannot forge. Without it a
    /// checkpoint only stands as long as Ed25519 does (spec 08).
    pub pq: Option<PqSignature>,
}

/// The second, post-quantum signature of a checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PqSignature {
    pub suite: u64,
    pub public: Vec<u8>,
    pub signature: Vec<u8>,
}

/// What the second signature adds, as far as this program could check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durable {
    /// It carries a post-quantum signature and it verified. Holds the fingerprint of the key.
    Yes([u8; 32]),
    /// It has none: it stands only as long as Ed25519 does.
    No,
    /// It carries one, but this build cannot check it (the browser build). Not a pass.
    Unchecked([u8; 32]),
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

/// What the post-quantum signature covers: the statement, who signed with
/// Ed25519, and the scheme, so none of them can be swapped.
fn pq_statement(cp: &Checkpoint, suite: u64) -> [u8; 32] {
    h(
        LABEL_CHECKPOINT,
        &[
            b"pq-statement",
            &statement(&cp.circle, cp.moment_ms, cp.count, &cp.root),
            &cp.signer.0,
            &suite.to_be_bytes(),
        ],
    )
}

/// The fingerprint of a post-quantum public key: all 256 bits of a hash, so a
/// partner who keeps it is safe against a quantum search too.
pub fn pq_fingerprint(public: &[u8]) -> [u8; 32] {
    h(LABEL_CHECKPOINT, &[b"pq-key", public])
}

impl Checkpoint {
    /// The code. With a post-quantum signature it is long (about 10,500
    /// characters), so it is best kept and sent as a file.
    pub fn to_code(&self) -> String {
        let mut e = Enc::new();
        e.array(if self.pq.is_some() { 9 } else { 6 })
            .bytes(&self.circle.0)
            .uint(self.moment_ms)
            .uint(self.count)
            .bytes(&self.root)
            .bytes(&self.signer.0)
            .bytes(&self.signature);
        if let Some(pq) = &self.pq {
            e.uint(pq.suite).bytes(&pq.public).bytes(&pq.signature);
        }
        wrap(&Suite::default().hasher, "chk", e.finish())
    }

    pub fn from_code(code: &str) -> Result<Self, Error> {
        let body = unwrap_code(&Suite::default().hasher, "chk", code)?;
        let mut d = Dec::new(&body);
        let items = d.array()?;
        if items != 6 && items != 9 {
            return Err(Error::BadEncoding("checkpoint shape"));
        }
        let mut c = Self {
            circle: CircleId(d.bytes_exact::<32>()?),
            moment_ms: d.uint()?,
            count: d.uint()?,
            root: d.bytes_exact::<32>()?,
            signer: DeviceId(d.bytes_exact::<32>()?),
            signature: d.bytes_exact::<64>()?.to_vec(),
            pq: None,
        };
        if items == 9 {
            let suite = d.uint()?;
            if suite != PQ_SUITE_MLDSA65 {
                return Err(Error::UnknownSuite(u8::try_from(suite).unwrap_or(u8::MAX)));
            }
            c.pq = Some(PqSignature {
                suite,
                public: d.bytes(PQ_PUBLIC_LEN)?.to_vec(),
                signature: d.bytes(PQ_SIGNATURE_LEN)?.to_vec(),
            });
            let pq = c.pq.as_ref().expect("just set");
            if pq.public.len() != PQ_PUBLIC_LEN || pq.signature.len() != PQ_SIGNATURE_LEN {
                return Err(Error::BadEncoding(
                    "post-quantum signature has the wrong size",
                ));
            }
        }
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

    /// What the second signature adds. An invalid one is an error: a checkpoint
    /// that claims to be durable and is not must never pass as an old one.
    pub fn durable(&self) -> Result<Durable, Error> {
        let Some(pq) = &self.pq else {
            return Ok(Durable::No);
        };
        let fp = pq_fingerprint(&pq.public);
        #[cfg(feature = "pq-checkpoint")]
        {
            if kibiina_crypto::pq_sign::verify(
                &pq.public,
                &pq_statement(self, pq.suite),
                &pq.signature,
            ) {
                Ok(Durable::Yes(fp))
            } else {
                Err(Error::BadSignature)
            }
        }
        #[cfg(not(feature = "pq-checkpoint"))]
        {
            Ok(Durable::Unchecked(fp))
        }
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
        let signer = self.device_id();
        let mut e = Enc::new();
        put_heads(&mut e, &heads);
        self.store.kv_set(
            &format!("checkpoint/{}", kibiina_core::hex::encode(&root)),
            &e.finish(),
        )?;
        #[allow(unused_mut)]
        let mut cp = Checkpoint {
            circle,
            moment_ms: ms,
            count,
            root,
            signer,
            signature,
            pq: None,
        };
        // The second signature, from a key made from this device's signing seed.
        #[cfg(feature = "pq-checkpoint")]
        {
            let msg = pq_statement(&cp, PQ_SUITE_MLDSA65);
            let sig =
                kibiina_crypto::pq_sign::sign(&self.device.seed, &msg, &kibiina_crypto::OsEntropy)
                    .ok_or(Error::BadEncoding(
                        "could not make the post-quantum signature",
                    ))?;
            cp.pq = Some(PqSignature {
                suite: PQ_SUITE_MLDSA65,
                public: kibiina_crypto::pq_sign::public_from_signing_seed(&self.device.seed),
                signature: sig,
            });
        }
        Ok(cp)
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
    /// Whether the checkpoint also stands against a quantum computer.
    pub durable: Durable,
}

/// Check a checkpoint and a proof. Needs no account, no circle and no key
/// except the public key inside the checkpoint.
pub fn verify(cp: &Checkpoint, proof: &[u8]) -> Result<Verified, Error> {
    verify_pinned(cp, proof, None)
}

/// As [`verify`], and when `pinned` is given (the fingerprint of the
/// post-quantum key from the first checkpoint this partner kept), the
/// checkpoint must be signed by that same key. Without a pin, a later forger
/// could bring a checkpoint under a key of their own. The pin is what makes the
/// second signature mean something, so a partner should keep the fingerprint of
/// the first one they get.
pub fn verify_pinned(
    cp: &Checkpoint,
    proof: &[u8],
    pinned: Option<[u8; 32]>,
) -> Result<Verified, Error> {
    if !cp.signature_ok() {
        return Err(Error::BadSignature);
    }
    let durable = cp.durable()?;
    if let Some(pin) = pinned {
        let seen = match durable {
            Durable::Yes(fp) | Durable::Unchecked(fp) => Some(fp),
            Durable::No => None,
        };
        if seen != Some(pin) {
            return Err(Error::BadEncoding(
                "this checkpoint is not signed by the long-term key you pinned",
            ));
        }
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
    // A proof may claim any numbers, so add without wrapping or panicking.
    let total = heads
        .iter()
        .try_fold(0u64, |sum, (_, seq, _)| sum.checked_add(*seq));
    if total != Some(cp.count) {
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
            at = at.checked_add(1).ok_or(Error::BadChain {
                author: *author,
                seq: at,
            })?;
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
        durable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_core::crypto::Signer;
    use kibiina_crypto::Ed25519Signer;

    /// A checkpoint signed by a throwaway key over exactly these heads.
    fn signed_for(heads: &Heads, count: u64) -> Checkpoint {
        let signer = Ed25519Signer::from_seed([5; 32]);
        let circle = CircleId([9; 32]);
        let root = heads_root(heads);
        Checkpoint {
            circle,
            moment_ms: 1,
            count,
            root,
            signer: signer.device_id(),
            signature: signer.sign(&statement(&circle, 1, count, &root)),
            pq: None,
        }
    }

    fn proof_of(heads: &Heads) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(2);
        put_heads(&mut e, heads);
        e.array(heads.len() as u64);
        for (a, _, _) in heads {
            e.array(2).bytes(&a.0).array(0);
        }
        e.finish()
    }

    /// G-172: heads whose numbers add past 64 bits used to panic a debug build
    /// and wrap in a release build.
    #[test]
    fn a_proof_with_huge_numbers_is_refused_not_wrapped() {
        let heads: Heads = vec![
            (DeviceId([1; 32]), u64::MAX, EntryId([7; 32])),
            (DeviceId([2; 32]), 5, EntryId([8; 32])),
        ];
        // The count a wrapping sum would give: 5 - 1.
        let cp = signed_for(&heads, 4);
        assert!(matches!(
            verify(&cp, &proof_of(&heads)),
            Err(Error::BadEncoding(_))
        ));
        let one: Heads = vec![(DeviceId([1; 32]), 3, EntryId([7; 32]))];
        let cp = signed_for(&one, 3);
        assert_eq!(verify(&cp, &proof_of(&one)).unwrap().entries_since, 0);
    }

    /// A chain that starts at the last possible seq has no next entry.
    #[test]
    fn a_chain_cannot_continue_past_the_last_seq() {
        let heads: Heads = vec![(DeviceId([1; 32]), u64::MAX, EntryId([7; 32]))];
        let cp = signed_for(&heads, u64::MAX);
        let mut e = Enc::new();
        e.array(2);
        put_heads(&mut e, &heads);
        e.array(1).array(2).bytes(&[1; 32]).array(1);
        let header = kibiina_core::codec::encode_header(&kibiina_core::entry::Header {
            circle: cp.circle,
            author: DeviceId([1; 32]),
            seq: 1,
            prev: None,
            epoch: kibiina_core::ids::Epoch(0),
            class: kibiina_core::entry::EntryClass::Data,
            hlc: kibiina_core::entry::Hlc::default(),
            control_head: None,
            kind: "k".into(),
            schema: 0,
        });
        e.array(2).bytes(&header).bytes(&[0; 32]);
        assert!(matches!(
            verify(&cp, &e.finish()),
            Err(Error::BadChain { .. })
        ));
    }
}
