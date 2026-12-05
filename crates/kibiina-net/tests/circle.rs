//! Real devices (profiles with SQLite and real keys) keeping one circle
//! through a hub, with no shared folder between them, and through a bad link.

mod common;

use common::*;
use kibiina_core::role::Role;
use kibiina_net::{HttpStore, Retry};
use kibiina_node::Profile;

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

#[test]
fn two_devices_converge_through_a_hub_and_the_hub_holds_only_ciphertext() {
    let t = Tmp::new("circle");
    let h = hub(t.path("hub"));
    let owner_store = client(h.addr());
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    owner
        .add("farm.note", "bought feed for the heifers")
        .unwrap();
    owner.sync_with(&owner_store).unwrap();

    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    owner.sync_with(&owner_store).unwrap();
    let phone_store = client(h.addr());
    let r = phone.sync_with(&phone_store).unwrap();
    assert_eq!(r.rejected_total(), 0);
    assert_eq!(texts(&phone), vec!["bought feed for the heifers"]);

    phone
        .add("farm.milk_sale", "12 litres, paid in cash")
        .unwrap();
    phone.sync_with(&phone_store).unwrap();
    owner.sync_with(&owner_store).unwrap();
    assert_eq!(owner.state_hash().unwrap(), phone.state_hash().unwrap());

    // Everything on the hub is a sealed file with a tag for a name. No word of
    // what was written is anywhere in it.
    let mut files = 0;
    let mut stack = vec![t.path("hub")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
                continue;
            }
            files += 1;
            let b = std::fs::read(e.path()).unwrap();
            for secret in ["heifers", "litres", "feed", "farm.note"] {
                assert!(
                    !b.windows(secret.len()).any(|w| w == secret.as_bytes()),
                    "{secret} in {:?}",
                    e.path()
                );
            }
        }
    }
    assert!(files >= 2);

    // A second round with nothing new costs almost nothing on the wire.
    let before = phone_store.stats().snapshot();
    phone.sync_with(&phone_store).unwrap();
    let after = phone_store.stats().snapshot();
    let cost = (after.sent - before.sent) + (after.received - before.received);
    assert!(
        cost < 4000,
        "an idle sync cost {cost} bytes in {} requests",
        after.requests - before.requests
    );
}

#[test]
fn a_sync_over_a_link_that_keeps_breaking_still_converges() {
    let t = Tmp::new("circle-flaky");
    let h = hub(t.path("hub"));
    let direct = client(h.addr());
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    for i in 0..30 {
        owner
            .add("farm.note", &format!("record {i} {}", "x".repeat(900)))
            .unwrap();
    }
    owner.sync_with(&direct).unwrap();

    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    owner.sync_with(&direct).unwrap();

    // The phone's road cuts the first six connections after a few kilobytes
    // each, both ways.
    let cuts = vec![1500, 3000, 800, 6000, 2500, 4000];
    let flaky = Flaky::start(h.addr(), cuts.clone(), cuts);
    let store = HttpStore::with_retry(url(flaky.addr), TOKEN, Retry::instant());
    phone.sync_with(&store).unwrap();
    assert_eq!(texts(&phone).len(), 30);
    owner.sync_with(&direct).unwrap();
    assert_eq!(owner.state_hash().unwrap(), phone.state_hash().unwrap());
    assert!(store.stats().snapshot().retries > 0);

    // And the other way: a write from the phone over the same kind of road.
    phone.add("farm.note", "written on a bad road").unwrap();
    let flaky2 = Flaky::start(h.addr(), vec![700, 2000], vec![900, 1800]);
    let store2 = HttpStore::with_retry(url(flaky2.addr), TOKEN, Retry::instant());
    phone.sync_with(&store2).unwrap();
    owner.sync_with(&direct).unwrap();
    assert_eq!(owner.state_hash().unwrap(), phone.state_hash().unwrap());
}

#[test]
fn a_hub_restart_loses_nothing() {
    let t = Tmp::new("circle-restart");
    let h = hub(t.path("hub"));
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    owner.add("farm.note", "one").unwrap();
    owner.sync_with(&client(h.addr())).unwrap();
    drop(h);
    let h2 = hub(t.path("hub"));
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    owner.sync_with(&client(h2.addr())).unwrap();
    phone.sync_with(&client(h2.addr())).unwrap();
    assert_eq!(texts(&phone), vec!["one"]);
}
