//! The hybrid suite against the X-Wing draft's own test vectors (V027), and
//! round trips through the sealed box. The vectors are copied unchanged from
//! draft-connolly-cfrg-xwing-kem, so a pass means we agree with other
//! implementations of the standard, not only with ourselves.

use kibiina_core::crypto::{Entropy, KeyAgreement};
use kibiina_core::suite::{SUITE_HYBRID, SUITE_X25519};
use kibiina_crypto::hybrid;
use kibiina_crypto::{OsEntropy, SealedBoxes};

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0);
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}

/// Every `"key": "value"` line in the file, in order.
fn fields(text: &str, key: &str) -> Vec<Vec<u8>> {
    let pat = format!("\"{key}\": \"");
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            l.strip_prefix(&pat)
                .map(|r| unhex(r.trim_end_matches(',').trim_end_matches('"')))
        })
        .collect()
}

#[test]
fn xwing_known_answers() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/vectors/V027.json");
    let text = std::fs::read_to_string(path).unwrap();
    let (seeds, eseeds) = (fields(&text, "seed_hex"), fields(&text, "eseed_hex"));
    let (pks, cts, sss) = (
        fields(&text, "public_key_hex"),
        fields(&text, "ciphertext_hex"),
        fields(&text, "shared_secret_hex"),
    );
    assert_eq!(seeds.len(), 3);
    for i in 0..3 {
        let sk: [u8; 32] = seeds[i].clone().try_into().unwrap();
        let eseed: [u8; 64] = eseeds[i].clone().try_into().unwrap();
        // Our wire form is the suite byte, then the draft's public key.
        let public = hybrid::public_from_secret(&sk);
        assert_eq!(public[0], SUITE_HYBRID);
        assert_eq!(&public[1..], &pks[i][..], "public key {i}");
        let (ss, ct) = hybrid::encapsulate_derand(&pks[i], &eseed).unwrap();
        assert_eq!(ct, cts[i], "ciphertext {i}");
        assert_eq!(ss.to_vec(), sss[i], "shared secret {i}");
        assert_eq!(hybrid::decapsulate(&sk, &cts[i]).unwrap().to_vec(), sss[i]);
    }
}

#[test]
fn hybrid_box_round_trip_and_tamper() {
    let sk = [0x42u8; 32];
    let public = SealedBoxes.agreement_public(&sk);
    assert_eq!(public.len(), 1217);
    assert_eq!(public[0], SUITE_HYBRID);
    let sealed = SealedBoxes
        .seal_to(&public, b"epoch key", &OsEntropy)
        .unwrap();
    assert_eq!(sealed[0], SUITE_HYBRID);
    assert_eq!(sealed.len(), 1 + 1088 + 32 + 24 + 9 + 16);
    assert_eq!(SealedBoxes.open_sealed(&sk, &sealed).unwrap(), b"epoch key");
    // Another recipient, a flipped bit anywhere, a cut-off box, an unknown suite.
    assert!(SealedBoxes.open_sealed(&[0x43; 32], &sealed).is_none());
    for at in [0usize, 1, 1000, 1100, 1130, 1145, sealed.len() - 1] {
        let mut bad = sealed.clone();
        bad[at] ^= 1;
        assert!(SealedBoxes.open_sealed(&sk, &bad).is_none(), "byte {at}");
    }
    assert!(
        SealedBoxes
            .open_sealed(&sk, &sealed[..sealed.len() - 1])
            .is_none()
    );
    assert!(SealedBoxes.open_sealed(&sk, &[]).is_none());
    // Two boxes of the same text differ.
    assert_ne!(
        sealed,
        SealedBoxes
            .seal_to(&public, b"epoch key", &OsEntropy)
            .unwrap()
    );
}

#[test]
fn junk_recipients_are_refused_not_trusted() {
    // Right length, wrong suite byte.
    let mut k = SealedBoxes.agreement_public(&[1; 32]);
    k[0] = 9;
    assert!(SealedBoxes.seal_to(&k, b"x", &OsEntropy).is_none());
    // Right suite, all 0xff: a modulus that ML-KEM refuses.
    let junk = [&[SUITE_HYBRID][..], &[0xffu8; 1216]].concat();
    assert!(SealedBoxes.seal_to(&junk, b"x", &OsEntropy).is_none());
    // Too short, and empty.
    assert!(SealedBoxes.seal_to(&k[..100], b"x", &OsEntropy).is_none());
    assert!(SealedBoxes.seal_to(&[], b"x", &OsEntropy).is_none());
}

#[test]
fn both_suites_live_side_by_side() {
    let sk = [7u8; 32];
    let old = SealedBoxes.agreement_public_in(&sk, SUITE_X25519).unwrap();
    assert_eq!(old.len(), 33);
    let sealed = SealedBoxes.seal_to(&old, b"a", &OsEntropy).unwrap();
    assert_eq!(sealed[0], SUITE_X25519);
    assert_eq!(SealedBoxes.open_sealed(&sk, &sealed).unwrap(), b"a");
    assert!(SealedBoxes.agreement_public_in(&sk, 9).is_none());
    // One secret serves both suites without the keys being related.
    let new = SealedBoxes.agreement_public_in(&sk, SUITE_HYBRID).unwrap();
    assert_ne!(&old[1..], &new[1 + 1184..]);
}

#[allow(dead_code)]
fn _entropy_is_object_safe(_: &dyn Entropy) {}
