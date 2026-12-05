//! Suite 2: the X-Wing hybrid sealed box (ADR-0019, spec 01).
//!
//! X-Wing is X25519 and ML-KEM-768 joined by a fixed hash, as written in
//! draft-connolly-cfrg-xwing-kem. Nothing here is invented: the key
//! expansion, the combiner and the byte layouts follow that draft, and the
//! draft's own test vectors are checked in `tests/xwing.rs`. Our part is the
//! framing around it, which is the same as any KEM-based sealed box:
//!
//! ```text
//! sealed = 0x02 || ct_M (1088) || ct_X (32) || nonce (24) || XChaCha20-Poly1305(plaintext)
//! key    = SHA-256("circle/v0/wrap-key", ss)     ss = the X-Wing shared secret
//! aad    = 0x02 || ct_M || ct_X
//! ```
//!
//! Breaking X25519 alone, or ML-KEM alone, does not open a box. A flaw in the
//! newer ML-KEM cannot make us weaker than the X25519 box we had.
//!
//! The device's 32 byte agreement secret is the X-Wing secret key. The public
//! key is `0x02 || pk_M (1184) || pk_X (32)`. The recovery member's secret
//! comes from the eight words, so its ML-KEM key does too (ADR-0014).

use chacha20poly1305::aead::{Aead as _, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use curve25519_dalek::montgomery::MontgomeryPoint;
use kibiina_core::crypto::{Entropy, Hasher};
use kibiina_core::suite::SUITE_HYBRID;
use libcrux_ml_kem::mlkem768::{self, MlKem768Ciphertext, MlKem768PublicKey};

use crate::Sha256Hasher;

const PK_M: usize = 1184;
const CT_M: usize = 1088;
const NONCE: usize = 24;
const TAG: usize = 16;
/// Domain label for the key that seals the plaintext under the X-Wing secret.
pub const LABEL_WRAP_KEY: &str = "circle/v0/wrap-key";
/// Spells `\./` and `/^\`, from the X-Wing draft.
const XWING_LABEL: [u8; 6] = [0x5c, 0x2e, 0x2f, 0x2f, 0x5e, 0x5c];

/// Everything a secret key expands to.
struct Expanded {
    mlkem: mlkem768::MlKem768KeyPair,
    x_secret: [u8; 32],
    x_public: [u8; 32],
}

fn expand(sk: &[u8; 32]) -> Expanded {
    let e = libcrux_sha3::shake256::<96>(sk);
    let mut seed = [0u8; 64];
    seed.copy_from_slice(&e[..64]);
    let mut x_secret = [0u8; 32];
    x_secret.copy_from_slice(&e[64..]);
    Expanded {
        mlkem: mlkem768::generate_key_pair(seed),
        x_public: MontgomeryPoint::mul_base_clamped(x_secret).to_bytes(),
        x_secret,
    }
}

/// The X25519 secret inside an X-Wing secret key. The hub road uses it as a
/// device's channel key, so the key the hub sees is the one in the circle log
/// (ADR-0023).
pub(crate) fn x25519_secret(sk: &[u8; 32]) -> [u8; 32] {
    expand(sk).x_secret
}

fn combiner(ss_m: &[u8; 32], ss_x: &[u8; 32], ct_x: &[u8; 32], pk_x: &[u8; 32]) -> [u8; 32] {
    let mut m = Vec::with_capacity(32 * 4 + 6);
    m.extend_from_slice(ss_m);
    m.extend_from_slice(ss_x);
    m.extend_from_slice(ct_x);
    m.extend_from_slice(pk_x);
    m.extend_from_slice(&XWING_LABEL);
    libcrux_sha3::sha256(&m)
}

fn wrap_key(ss: &[u8; 32]) -> [u8; 32] {
    Sha256Hasher.hash(LABEL_WRAP_KEY, &[ss])
}

/// The public key for a secret: `0x02 || pk_M || pk_X`, 1,217 bytes.
pub fn public_from_secret(sk: &[u8; 32]) -> Vec<u8> {
    let e = expand(sk);
    let mut out = Vec::with_capacity(1 + PK_M + 32);
    out.push(SUITE_HYBRID);
    out.extend_from_slice(e.mlkem.public_key().as_slice());
    out.extend_from_slice(&e.x_public);
    out
}

/// X-Wing encapsulation with the randomness given, as in the draft's
/// `EncapsulateDerand`: `pk` is `pk_M || pk_X` (1,216 bytes), `eseed` is
/// 64 bytes. Returns the shared secret and `ct_M || ct_X` (1,120 bytes).
/// `None` if `pk` is not a valid X-Wing key.
pub fn encapsulate_derand(pk: &[u8], eseed: &[u8; 64]) -> Option<([u8; 32], Vec<u8>)> {
    if pk.len() != PK_M + 32 {
        return None;
    }
    let pk_m = MlKem768PublicKey::try_from(&pk[..PK_M]).ok()?;
    if !mlkem768::validate_public_key(&pk_m) {
        return None;
    }
    let mut pk_x = [0u8; 32];
    pk_x.copy_from_slice(&pk[PK_M..]);
    let mut m = [0u8; 32];
    m.copy_from_slice(&eseed[..32]);
    let mut ek_x = [0u8; 32];
    ek_x.copy_from_slice(&eseed[32..]);
    let ct_x = MontgomeryPoint::mul_base_clamped(ek_x).to_bytes();
    let ss_x = MontgomeryPoint(pk_x).mul_clamped(ek_x).to_bytes();
    let (ct_m, ss_m) = mlkem768::encapsulate(&pk_m, m);
    let ss = combiner(&ss_m, &ss_x, &ct_x, &pk_x);
    let mut ct = ct_m.as_slice().to_vec();
    ct.extend_from_slice(&ct_x);
    Some((ss, ct))
}

/// X-Wing decapsulation, as in the draft. `ct` is 1,120 bytes.
pub fn decapsulate(sk: &[u8; 32], ct: &[u8]) -> Option<[u8; 32]> {
    if ct.len() != CT_M + 32 {
        return None;
    }
    let e = expand(sk);
    let ct_m = MlKem768Ciphertext::try_from(&ct[..CT_M]).ok()?;
    let mut ct_x = [0u8; 32];
    ct_x.copy_from_slice(&ct[CT_M..]);
    let ss_m = mlkem768::decapsulate(e.mlkem.private_key(), &ct_m);
    let ss_x = MontgomeryPoint(ct_x).mul_clamped(e.x_secret).to_bytes();
    Some(combiner(&ss_m, &ss_x, &ct_x, &e.x_public))
}

/// Seal `plaintext` to a suite 2 public key. `None` if the key is not valid.
pub fn seal_to(recipient: &[u8], plaintext: &[u8], entropy: &dyn Entropy) -> Option<Vec<u8>> {
    if recipient.first() != Some(&SUITE_HYBRID) || recipient.len() != 1 + PK_M + 32 {
        return None;
    }
    let mut eseed = [0u8; 64];
    entropy.fill(&mut eseed);
    let (ss, ct) = encapsulate_derand(&recipient[1..], &eseed)?;
    let mut nonce = [0u8; NONCE];
    entropy.fill(&mut nonce);
    let mut out = Vec::with_capacity(1 + ct.len() + NONCE + plaintext.len() + TAG);
    out.push(SUITE_HYBRID);
    out.extend_from_slice(&ct);
    let sealed = XChaCha20Poly1305::new((&wrap_key(&ss)).into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: &out,
            },
        )
        .expect("encryption of an in-memory buffer cannot fail");
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Some(out)
}

/// Open a suite 2 box. `None` on any failure.
pub fn open_sealed(secret: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let head = 1 + CT_M + 32;
    if sealed.len() < head + NONCE + TAG || sealed[0] != SUITE_HYBRID {
        return None;
    }
    let ss = decapsulate(secret, &sealed[1..head])?;
    XChaCha20Poly1305::new((&wrap_key(&ss)).into())
        .decrypt(
            XNonce::from_slice(&sealed[head..head + NONCE]),
            Payload {
                msg: &sealed[head + NONCE..],
                aad: &sealed[..head],
            },
        )
        .ok()
}
