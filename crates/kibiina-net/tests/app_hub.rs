//! A release travels by a real hub on loopback (G-248): put on one device,
//! checked and installed on another, with no shared folder between them.

mod common;

use common::*;
use kibiina_core::role::Role;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::{Installer, Outcome, PackInput, Refusal, ReleaseKey, SpareKey, pack};

#[test]
fn a_release_reaches_a_second_device_through_a_hub() {
    let t = Tmp::new("app");
    let h = hub(t.path("hub"));
    let owner_store = client(h.addr());
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    owner.sync_with(&owner_store).unwrap();
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    let phone_store = client(h.addr());

    let k = ReleaseKey::new(
        [21; 32],
        SpareKey::from_seed([121; 32]).keys_hash(),
        Vec::new(),
    );
    let release = |version: u64, style: &str| {
        let big: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        pack(
            &k,
            &PackInput {
                app: "dairy",
                version,
                created_ms: version,
                prev: None,
                entry: "index.html",
                allow_secrets: &[],
            },
            vec![
                ("index.html".into(), b"<!doctype html>".to_vec()),
                ("app.js".into(), big),
                ("style.css".into(), style.as_bytes().to_vec()),
            ],
            &OsEntropy,
        )
        .unwrap()
    };
    let inst = Installer::open(&phone.apps_dir(), "dairy").unwrap();
    let pin = Some(k.identity().fingerprint());

    owner.app_put(&release(1, "a{}")).unwrap();
    owner.sync_with(&owner_store).unwrap();
    owner.app_send_chunks(&owner_store).unwrap();
    phone.sync_with(&phone_store).unwrap();
    let r = phone.app_update(&inst, Some(&phone_store), pin).unwrap();
    assert_eq!(r.outcome, Outcome::Updated { from: None, to: 1 });
    assert_eq!(r.fetched_bytes, 700_018);

    // The second version changes one small file, and only that travels.
    owner.app_put(&release(2, "a{b:0}")).unwrap();
    owner.sync_with(&owner_store).unwrap();
    owner.app_send_chunks(&owner_store).unwrap();
    phone.sync_with(&phone_store).unwrap();
    let before = phone_store.stats().snapshot();
    let r = phone.app_update(&inst, Some(&phone_store), None).unwrap();
    let after = phone_store.stats().snapshot();
    assert_eq!(
        r.outcome,
        Outcome::Updated {
            from: Some(1),
            to: 2
        }
    );
    assert_eq!(r.fetched_bytes, 6);
    let used = after.received - before.received;
    assert!(used < 8_000, "the update cost {used} bytes from the hub");

    // A hub that is gone is said to be unreachable, not a forged release.
    owner.app_put(&release(3, "a{c:0}")).unwrap();
    owner.sync_with(&owner_store).unwrap();
    owner.app_send_chunks(&owner_store).unwrap();
    phone.sync_with(&phone_store).unwrap();
    let gone = h.addr();
    h.stop();
    // A new client: an open connection to the old hub could still answer.
    let err = phone
        .app_update(&inst, Some(&client(gone)), None)
        .unwrap_err();
    assert!(matches!(err, Refusal::Road(_)), "{err:?}");
    assert_eq!(inst.current().unwrap().unwrap().opened.manifest.version, 2);
}
