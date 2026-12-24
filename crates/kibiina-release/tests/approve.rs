//! Witnesses who must also approve a release (G-055, ADR-0063). Every key here
//! is throwaway, made for the test.

use kibiina_crypto::OsEntropy;
use kibiina_release::keys::{KeyChange, ReleaseKey, SpareKey, follow};
use kibiina_release::release::{Carried, FileEntry, Manifest, SignedRelease};
use kibiina_release::rule::Rule;

const APP: &str = "ledger";

fn witness(seed: u8) -> ReleaseKey {
    ReleaseKey::new([seed; 32], [0; 32], Vec::new())
}

fn hash_of(k: &ReleaseKey) -> [u8; 32] {
    k.identity().keys_hash()
}

fn two_of_three() -> (ReleaseKey, Vec<ReleaseKey>) {
    let witnesses = vec![witness(11), witness(12), witness(13)];
    let rule = Rule::new(2, witnesses.iter().map(hash_of).collect()).expect("rule");
    let publisher = ReleaseKey::new(
        [1; 32],
        SpareKey::from_seed([2; 32]).keys_hash(),
        Vec::new(),
    )
    .with_rule(Some(rule));
    (publisher, witnesses)
}

fn manifest(key: &ReleaseKey, version: u64) -> Manifest {
    Manifest {
        app: APP.into(),
        version,
        created_ms: 1,
        prev: None,
        entry: "index.html".into(),
        spare: *key.spare(),
        rule: key.rule().cloned(),
        files: vec![FileEntry {
            path: "index.html".into(),
            size: 2,
            hash: kibiina_release::file_hash(b"hi"),
        }],
    }
}

fn signed(key: &ReleaseKey, version: u64) -> SignedRelease {
    key.sign(&manifest(key, version), &OsEntropy).expect("sign")
}

#[test]
fn the_publisher_alone_cannot_release() {
    let (publisher, w) = two_of_three();
    let mut release = signed(&publisher, 1);
    assert!(release.open().is_err(), "nobody approved");
    assert!(release.open_unapproved().expect("read").is_some());

    release.add_approval(w[0].approve(&release, &OsEntropy).expect("approve"));
    assert!(release.open().is_err(), "one of two");
    release.add_approval(w[0].approve(&release, &OsEntropy).expect("again"));
    assert!(release.open().is_err(), "the same witness counts once");

    release.add_approval(w[2].approve(&release, &OsEntropy).expect("approve"));
    let opened = release.open().expect("approved").expect("signed");
    assert_eq!(
        opened.identity.fingerprint(),
        publisher.identity().fingerprint()
    );

    let read = SignedRelease::decode(&release.encode()).expect("decode");
    assert_eq!(read, release);
    assert!(read.open().expect("approved").is_some());
}

#[test]
fn an_approval_is_for_one_release_and_one_witness() {
    let (publisher, w) = two_of_three();
    let mut first = signed(&publisher, 1);
    first.add_approval(w[0].approve(&first, &OsEntropy).expect("approve"));
    first.add_approval(w[1].approve(&first, &OsEntropy).expect("approve"));

    // The approvals of one release, carried over to the next one.
    let mut second = signed(&publisher, 2);
    second.approvals = first.approvals.clone();
    assert!(second.open().is_err());

    // A key the rule does not name cannot approve, and one forced on counts
    // for nothing.
    let stranger = witness(99);
    assert!(stranger.approve(&second, &OsEntropy).is_err());
    let other_rule = Rule::new(1, vec![hash_of(&stranger)]).expect("rule");
    let theirs = publisher.identity();
    let shadow = ReleaseKey::new([1; 32], theirs.spare, Vec::new()).with_rule(Some(other_rule));
    let shadow_release = signed(&shadow, 2);
    let forced = stranger
        .approve(&shadow_release, &OsEntropy)
        .expect("approve");
    second.add_approval(forced);
    assert!(second.open().is_err());
}

#[test]
fn a_stolen_publisher_key_cannot_drop_the_rule() {
    let (publisher, _) = two_of_three();
    let pin = publisher.identity().fingerprint();
    // The thief signs with the same key and names no witnesses, or their own.
    let spare = publisher.identity().spare;
    let none = ReleaseKey::new([1; 32], spare, Vec::new());
    let own = ReleaseKey::new([1; 32], spare, Vec::new()).with_rule(Some(
        Rule::new(1, vec![hash_of(&witness(99))]).expect("rule"),
    ));
    for thief in [none, own] {
        assert_ne!(thief.identity().fingerprint(), pin);
    }
    // And cannot sign the honest key's manifest with a different rule.
    let stripped = ReleaseKey::new([1; 32], spare, Vec::new());
    assert!(
        stripped
            .sign(&manifest(&publisher, 1), &OsEntropy)
            .is_none()
    );
}

#[test]
fn only_the_spare_changes_the_rule() {
    let (publisher, w) = two_of_three();
    let spare = SpareKey::from_seed([2; 32]);
    let next = SpareKey::from_seed([3; 32]);
    let old_rule = publisher.rule().map(Rule::hash);
    let new_rule = Rule::new(1, vec![hash_of(&w[0])]).expect("rule");
    let change = KeyChange::sign_ruled(
        &spare,
        publisher.identity().keys_hash(),
        next.keys_hash(),
        &[(APP.into(), 1)],
        (old_rule, Some(new_rule.hash())),
        &OsEntropy,
    )
    .expect("sign");
    let read = KeyChange::decode(&change.encode()).expect("decode");
    assert_eq!(read, change);
    assert!(read.verify());
    assert!(KeyChange::looks_like(&change.encode()));

    let after = ReleaseKey::from_spare(&spare, next.keys_hash(), vec![change.clone()])
        .with_rule(Some(new_rule));
    let followed = follow(publisher.identity().fingerprint(), APP, &[change]);
    assert_eq!(followed.pin, after.identity().fingerprint());
}

#[test]
fn a_rule_must_make_sense() {
    let a = [1; 32];
    let b = [2; 32];
    assert!(Rule::new(0, vec![a]).is_err());
    assert!(Rule::new(2, vec![a]).is_err());
    assert!(Rule::new(1, vec![a, a]).is_err());
    assert!(Rule::new(1, Vec::new()).is_err());
    assert!(Rule::new(1, (0..9).map(|i| [i; 32]).collect()).is_err());
    assert_eq!(
        Rule::new(1, vec![b, a]).expect("rule"),
        Rule::new(1, vec![a, b]).expect("rule")
    );
}

#[test]
fn the_biggest_approved_release_still_travels_in_an_app_file() {
    let witnesses: Vec<ReleaseKey> = (1..=8).map(witness).collect();
    let rule = Rule::new(8, witnesses.iter().map(hash_of).collect()).expect("rule");
    let publisher = ReleaseKey::new([9; 32], [10; 32], Vec::new()).with_rule(Some(rule));
    let mut list = manifest(&publisher, 1);
    // A release list near its 256 KiB limit.
    list.files.extend((0..990).map(|i| FileEntry {
        path: format!("z/{0:0>66}/{0:0>66}/{i:0>66}", 0),
        size: 2,
        hash: [0; 32],
    }));
    let mut release = publisher.sign(&list, &OsEntropy).expect("sign");
    assert!(release.manifest_bytes.len() > 230 << 10);
    for w in &witnesses {
        release.add_approval(w.approve(&release, &OsEntropy).expect("approve"));
    }
    let carried = Carried {
        release,
        changes: Vec::new(),
        files: Vec::new(),
    };
    let back = Carried::decode(&carried.encode()).expect("read back");
    assert!(back.release.open().expect("approved").is_some());
}
