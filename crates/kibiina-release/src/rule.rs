//! Releases that need more than the publisher (G-055, ADR-0063).
//!
//! A publisher may name up to eight **witnesses** and how many of them must
//! approve a release. The rule is part of the pin, so a device that pinned it
//! never runs a release the witnesses did not approve, even one signed with the
//! publisher's own working key. A witness key is a release key of its own, kept
//! by another person.
//!
//! ```text
//! rule     = [ need, [ witness keys hash ... sorted ] ]
//! approval = [ ed25519 public key, ed25519 signature,
//!              ml-dsa public key, ml-dsa signature ]
//! ```
//!
//! An approval signs the manifest bytes under its own labels, so it can never
//! be taken for the publisher's signature, nor the publisher's for it.

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::Verifier;
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::{Ed25519Verifier, pq_sign};

use crate::{bad, h};

/// Most witnesses one rule names.
pub const MAX_WITNESSES: usize = 8;

/// Who else must approve, and how many of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    need: u8,
    witnesses: Vec<[u8; 32]>,
}

impl Rule {
    /// `need` of `witnesses` (their keys hashes), in any order.
    pub fn new(need: u8, mut witnesses: Vec<[u8; 32]>) -> Result<Self, Error> {
        witnesses.sort_unstable();
        if witnesses.windows(2).any(|w| w[0] == w[1]) {
            return Err(bad("a witness is named twice"));
        }
        if witnesses.is_empty() || witnesses.len() > MAX_WITNESSES {
            return Err(bad("a rule names between 1 and 8 witnesses"));
        }
        if need == 0 || usize::from(need) > witnesses.len() {
            return Err(bad(
                "the number that must approve is between 1 and the number of witnesses",
            ));
        }
        Ok(Self { need, witnesses })
    }

    pub fn need(&self) -> u8 {
        self.need
    }

    /// Keys hashes, sorted.
    pub fn witnesses(&self) -> &[[u8; 32]] {
        &self.witnesses
    }

    /// The rule as the pin holds it.
    pub fn hash(&self) -> [u8; 32] {
        let mut e = Enc::new();
        self.encode_into(&mut e);
        h(&[b"rule", &e.finish()])
    }

    pub(crate) fn encode_into(&self, e: &mut Enc) {
        e.array(2)
            .uint(u64::from(self.need))
            .array(self.witnesses.len() as u64);
        for w in &self.witnesses {
            e.bytes(w);
        }
    }

    /// The caller re-encodes and compares, so the order read here is the order
    /// signed: [`Rule::new`] sorts, and an unsorted list will not match.
    pub(crate) fn decode_from(d: &mut Dec<'_>) -> Result<Self, Error> {
        if d.array()? != 2 {
            return Err(bad("a rule is two items"));
        }
        let need = u8::try_from(d.uint()?).map_err(|_| bad("too many must approve"))?;
        let n = d.array()?;
        if n > MAX_WITNESSES as u64 {
            return Err(bad("a rule names between 1 and 8 witnesses"));
        }
        let mut witnesses = Vec::with_capacity(n as usize);
        for _ in 0..n {
            witnesses.push(d.bytes_exact::<32>()?);
        }
        Self::new(need, witnesses)
    }

    /// How many different witnesses of this rule approved these manifest bytes.
    pub fn approvals(&self, manifest: &[u8], given: &[Approval]) -> usize {
        self.witnesses
            .iter()
            .filter(|w| {
                // The cheap check (is it this witness) before the costly one.
                given
                    .iter()
                    .any(|a| a.keys_hash() == **w && a.verify(manifest))
            })
            .count()
    }
}

/// One witness's yes to one release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub ed_pub: [u8; 32],
    pub ed_sig: Vec<u8>,
    pub pq_pub: Vec<u8>,
    pub pq_sig: Vec<u8>,
}

impl Approval {
    pub(crate) fn ed_message(manifest: &[u8]) -> [u8; 32] {
        h(&[b"ed-approve", manifest])
    }

    pub(crate) fn pq_message(manifest: &[u8], ed_pub: &[u8; 32]) -> [u8; 32] {
        h(&[
            b"pq-approve",
            manifest,
            ed_pub,
            &pq_sign::PQ_SUITE_MLDSA65.to_be_bytes(),
        ])
    }

    /// Who approved, as a rule names them.
    pub fn keys_hash(&self) -> [u8; 32] {
        crate::keys::keys_hash(&self.ed_pub, &self.pq_pub)
    }

    /// Both signatures must verify.
    pub fn verify(&self, manifest: &[u8]) -> bool {
        Ed25519Verifier.verify(
            &DeviceId(self.ed_pub),
            &Self::ed_message(manifest),
            &self.ed_sig,
        ) && pq_sign::release_verify(
            &self.pq_pub,
            &Self::pq_message(manifest, &self.ed_pub),
            &self.pq_sig,
        )
    }

    pub(crate) fn encode_into(&self, e: &mut Enc) {
        e.array(4)
            .bytes(&self.ed_pub)
            .bytes(&self.ed_sig)
            .bytes(&self.pq_pub)
            .bytes(&self.pq_sig);
    }

    pub(crate) fn decode_from(d: &mut Dec<'_>) -> Result<Self, Error> {
        if d.array()? != 4 {
            return Err(bad("an approval is four items"));
        }
        Ok(Self {
            ed_pub: d.bytes_exact::<32>()?,
            ed_sig: d.bytes_exact::<64>()?.to_vec(),
            pq_pub: d.bytes_exact::<{ pq_sign::PUBLIC_LEN }>()?.to_vec(),
            pq_sig: d.bytes_exact::<{ pq_sign::SIGNATURE_LEN }>()?.to_vec(),
        })
    }
}
