//! Real devices keeping one circle through a hub on the secure road, where the
//! roster follows circle membership (ADR-0023 point 3).

mod common;

use common::*;
use kibiina_core::role::Role;
use kibiina_net::{HttpStore, Level};
use kibiina_node::Profile;
use kibiina_sync::BlindStore;

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

/// What an admin device does after it syncs: send the roster its log gives.
fn push_roster(admin: &Profile, to: &HttpStore) -> bool {
    let r = admin.hub_roster().unwrap();
    let devices: Vec<_> = r
        .devices
        .iter()
        .map(|(k, is_admin)| {
            (
                *k,
                if *is_admin {
                    Level::Admin
                } else {
                    Level::Member
                },
            )
        })
        .collect();
    to.send_roster(r.version, &devices).unwrap()
}

#[test]
fn the_roster_follows_the_circle_and_a_removed_device_is_cut_off() {
    let t = Tmp::new("sc-follow");
    let s = Secure::new();
    // A hub nobody has claimed yet: the owner's laptop is the first to call.
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
        // Every device is on 127.0.0.1 here, so the lock-out would catch them all.
        c.max_fails = 1_000;
    });
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    // The recovery words cost a second or more to work out on purpose. A test
    // uses the weak setting and says so.
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    let words = owner.init("farm").unwrap().words.join(" ");
    let owner_store = s.client(h.addr(), owner.channel_secret());
    owner.add("farm.note", "bought feed").unwrap();
    owner.sync_with(&owner_store).unwrap();
    assert_eq!(
        s.roster.level(&owner.channel_public()),
        Some(Level::Admin),
        "the first device through owns the hub"
    );
    assert!(push_roster(&owner, &owner_store));

    // A phone joins. Until an admin device has told the hub, the hub knows
    // nothing of it.
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    let phone_store = s.client(h.addr(), phone.channel_secret());
    assert!(phone.sync_with(&phone_store).is_err());
    owner.sync_with(&owner_store).unwrap();
    assert!(push_roster(&owner, &owner_store));
    phone.sync_with(&phone_store).unwrap();
    assert_eq!(texts(&phone), vec!["bought feed"]);
    phone.add("farm.note", "calf born").unwrap();
    phone.sync_with(&phone_store).unwrap();
    owner.sync_with(&owner_store).unwrap();
    assert_eq!(owner.state_hash().unwrap(), phone.state_hash().unwrap());

    // The phone is lost. The owner removes it from the circle, syncs, and
    // sends the roster. The phone can no longer use the hub.
    let phone_id = phone.device_id().to_hex();
    owner.remove(&phone_id[..12]).unwrap();
    owner.sync_with(&owner_store).unwrap();
    assert!(push_roster(&owner, &owner_store));
    assert_eq!(s.roster.level(&phone.channel_public()), None);
    let err = phone.sync_with(&phone_store).unwrap_err().to_string();
    assert!(err.contains("no longer has this device"), "{err}");
    // And a fresh connection from the same device is not answered either.
    let again = s.client(h.addr(), phone.channel_secret());
    assert!(again.list("x/").is_err());

    // The owner still works, and a blank device holding only the eight words
    // gets in through the recovery member's key and gets everything back.
    owner.add("farm.note", "after the removal").unwrap();
    owner.sync_with(&owner_store).unwrap();
    let mut blank = Profile::open(&t.path("blank"), "new phone").unwrap();
    blank.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    let addr = h.addr();
    let s2 = Secure {
        hub_secret: s.hub_secret,
        psk: s.psk,
        roster: s.roster.clone(),
    };
    let r = blank
        .restore_with(&words, move |recovery_secret| {
            Box::new(s2.client(addr, *recovery_secret))
        })
        .unwrap();
    assert!(r.entries >= 3);
    assert!(texts(&blank).contains(&"after the removal".to_string()));
}

#[test]
fn a_hub_run_as_a_member_sets_its_own_roster_from_its_own_log() {
    let t = Tmp::new("sc-member");
    let s = Secure::new();
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    // The hub's own device is the owner's laptop: no one has to be trusted
    // by first come, and no roster has to travel.
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
    });
    let roster = h.roster().unwrap();
    let r = owner.hub_roster().unwrap();
    roster
        .replace(
            None,
            r.version,
            r.devices
                .iter()
                .map(|(k, a)| (*k, if *a { Level::Admin } else { Level::Member }))
                .collect(),
        )
        .unwrap();
    let c = s.client(h.addr(), owner.channel_secret());
    owner.add("farm.note", "hello").unwrap();
    owner.sync_with(&c).unwrap();
    // The recovery member is listed as an admin (ADR-0038), so a restore that
    // has only the hub left can tell the hub about the restored device.
    assert_eq!(r.devices.len(), 2);
    assert_eq!(r.devices.iter().filter(|(_, a)| *a).count(), 2);
}

/// G-288. Every device but the hub is lost. The words restore a blank device
/// through the recovery member's key, and that is the only key the hub knows
/// for it. The restored device has a key of its own, which the hub has never
/// heard of, so unless the restore tells the hub, its next sync is refused.
#[test]
fn a_device_restored_with_only_the_hub_left_is_let_in_at_once() {
    let t = Tmp::new("sc-lost-all");
    let s = Secure::new();
    // The hub's own rules, untouched: ten refusals would shut an address out
    // for a minute, and every device here is on 127.0.0.1.
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
    });
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    let words = owner.init("farm").unwrap().words.join(" ");
    let owner_store = s.client(h.addr(), owner.channel_secret());
    owner.add("farm.note", "bought feed").unwrap();
    owner.sync_with(&owner_store).unwrap();
    assert!(push_roster(&owner, &owner_store));
    // The owner's laptop is lost here. It never speaks to the hub again.
    drop(owner);

    let mut blank = Profile::open(&t.path("blank"), "new laptop").unwrap();
    blank.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    let (addr, s2) = (
        h.addr(),
        Secure {
            hub_secret: s.hub_secret,
            psk: s.psk,
            roster: s.roster.clone(),
        },
    );
    let recovery_secret = std::cell::Cell::new([0u8; 32]);
    blank
        .restore_with(&words, |secret| {
            recovery_secret.set(*secret);
            Box::new(s2.client(addr, *secret))
        })
        .unwrap();
    let own = s.client(h.addr(), blank.channel_secret());
    // Before the restore tells the hub, the device's own key is refused.
    assert!(own.list("x/").is_err());
    // The recovery member speaks for it, as the command does after a restore.
    let by_recovery = s.client(h.addr(), recovery_secret.get());
    assert!(push_roster(&blank, &by_recovery));
    assert_eq!(
        s.roster.level(&blank.channel_public()),
        Some(Level::Admin),
        "the restored device is on the hub's list"
    );
    // Now its own key works, and it can sync and write.
    blank.add("farm.note", "after the restore").unwrap();
    blank.sync_with(&own).unwrap();
    assert!(texts(&blank).contains(&"bought feed".to_string()));
    // And it keeps the hub's list honest from here on: it is an admin.
    assert!(
        blank
            .hub_roster()
            .unwrap()
            .devices
            .iter()
            .any(|(k, a)| *a && *k == blank.channel_public())
    );
}
