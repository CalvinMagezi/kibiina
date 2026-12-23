//! The hub's secret changes after a removal (ADR-0043): the circle carries it,
//! an admin seals it to a hub that cannot read the circle, and a device on an
//! older one connects once and moves on.

mod common;

use common::*;
use kibiina_core::role::Role;
use kibiina_net::{HttpStore, Level, Retry, SecretSent};
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, DirBlindStore};

/// What an admin device does after it syncs: send the roster its log gives.
fn push_roster(admin: &Profile, to: &HttpStore) {
    let r = admin.hub_roster().unwrap();
    let devices: Vec<_> = r
        .devices
        .iter()
        .map(|(k, a)| (*k, if *a { Level::Admin } else { Level::Member }))
        .collect();
    to.send_roster(r.version, &devices).unwrap();
}

/// A device's client holding `newest` and, behind it, `older`.
fn client(
    s: &Secure,
    addr: std::net::SocketAddr,
    p: &Profile,
    newest: [u8; 32],
    older: &[[u8; 32]],
) -> HttpStore {
    let mut link = s.link(p.channel_secret());
    link.psk = newest;
    link.older = older.to_vec();
    HttpStore::secure_with_retry(s.url(addr), link, Retry::instant())
}

fn join(t: &Tmp, admin: &mut Profile, name: &str, role: Role, folder: &std::path::Path) -> Profile {
    let mut p = Profile::open(&t.path(name), name).unwrap();
    let invite = admin.invite(&p.join_request_code(), role, &[]).unwrap();
    p.join(&invite, Some(folder)).unwrap();
    admin.sync_with(&DirBlindStore::new(folder)).unwrap();
    p.sync_with(&DirBlindStore::new(folder)).unwrap();
    admin.sync_with(&DirBlindStore::new(folder)).unwrap();
    p
}

#[test]
fn after_a_removal_the_secret_changes_and_a_device_that_was_off_follows() {
    let t = Tmp::new("hs-removal");
    let s = Secure::new();
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
    });
    let addr = h.addr();
    let mut owner = Profile::open(&t.path("owner"), "owner").unwrap();
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    owner.init("farm").unwrap();
    let folder = t.path("folder");
    let mut phone = join(&t, &mut owner, "phone", Role::Writer, &folder);
    let gone = join(&t, &mut owner, "gone", Role::Writer, &folder);

    let owner_hub = client(&s, addr, &owner, s.psk, &[]);
    owner.add("farm.note", "bought feed").unwrap();
    owner.sync_with(&owner_hub).unwrap();
    push_roster(&owner, &owner_hub);
    phone
        .sync_with(&client(&s, addr, &phone, s.psk, &[]))
        .unwrap();
    // Nobody has been removed, so there is nothing to change.
    assert_eq!(owner.hub_secret(), None);

    owner.remove(&gone.device_id().to_hex()[..12]).unwrap();
    owner.sync_with(&owner_hub).unwrap();
    push_roster(&owner, &owner_hub);
    let new = owner.hub_secret().expect("the sync drew a new secret");
    assert_eq!(new.removals, 1);
    assert_ne!(new.secret, s.psk);
    // It is not a record a person sees.
    assert!(
        owner
            .list()
            .unwrap()
            .iter()
            .all(|r| !r.kind.starts_with("kibiina."))
    );
    // A second sync writes no second one.
    owner.sync_with(&owner_hub).unwrap();
    assert_eq!(owner.hub_secret(), Some(new.clone()));

    // The admin gives it to the hub, which cannot read the record.
    assert_eq!(
        owner_hub.send_secret(new.removals, &new.secret).unwrap(),
        SecretSent::Taken
    );
    assert_eq!(s.secrets.all(), vec![new.secret, s.psk]);

    // The phone was off. It gets in with the old secret, reads the new one in
    // its ordinary sync, and then uses it.
    phone
        .sync_with(&client(&s, addr, &phone, s.psk, &[]))
        .unwrap();
    assert_eq!(phone.hub_secret(), Some(new.clone()));
    let moved = client(&s, addr, &phone, new.secret, &[s.psk]);
    moved.list("x/").unwrap();
    assert!(moved.stats().answered_newest());

    // The removed device holds the old line and the folder. It reads neither
    // the new secret nor a way in.
    let mut gone = gone;
    gone.sync_with(&DirBlindStore::new(&folder)).unwrap();
    assert_eq!(gone.hub_secret(), None);
    assert!(client(&s, addr, &gone, s.psk, &[]).list("x/").is_err());
}

/// A device learns of the new secret before a hub that cannot read does (from
/// the folder, say). It still gets in, and does not count the old one as news.
#[test]
fn a_hub_that_has_not_heard_is_reached_with_the_one_before() {
    let t = Tmp::new("hs-behind");
    let s = Secure::new();
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
        c.fail_delay = std::time::Duration::from_millis(5);
    });
    let mut owner = Profile::open(&t.path("owner"), "owner").unwrap();
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    owner.init("farm").unwrap();
    let ahead = client(&s, h.addr(), &owner, [9; 32], &[[8; 32], s.psk]);
    ahead.list("x/").unwrap();
    assert!(!ahead.stats().answered_newest());
    // With none the hub knows, the words say what to do.
    let lost = client(&s, h.addr(), &owner, [9; 32], &[[8; 32]]);
    let err = lost.list("x/").unwrap_err().to_string();
    assert!(err.contains("out of date"), "{err}");
}

#[test]
fn only_an_admin_changes_it_and_never_back_to_an_older_one() {
    let t = Tmp::new("hs-who");
    let s = Secure::new();
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
    });
    let mut owner = Profile::open(&t.path("owner"), "owner").unwrap();
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    owner.init("farm").unwrap();
    let folder = t.path("folder");
    let writer = join(&t, &mut owner, "writer", Role::Writer, &folder);
    let owner_hub = client(&s, h.addr(), &owner, s.psk, &[]);
    owner.sync_with(&owner_hub).unwrap();
    push_roster(&owner, &owner_hub);

    let writer_hub = client(&s, h.addr(), &writer, s.psk, &[]);
    assert!(writer_hub.send_secret(1, &[5; 32]).is_err());
    assert_eq!(s.secrets.all(), vec![s.psk]);

    assert_eq!(
        owner_hub.send_secret(2, &[5; 32]).unwrap(),
        SecretSent::Taken
    );
    assert_eq!(
        owner_hub.send_secret(1, &[6; 32]).unwrap(),
        SecretSent::Older
    );
    assert_eq!(s.secrets.newest(), [5; 32]);
    assert!(!writer.may_write_hub_secret());
}

/// Two admins each remove someone before hearing of the other. Each draws a
/// secret. They end on one that is drawn after both removals.
#[test]
fn two_removals_at_once_end_in_one_secret_that_covers_both() {
    let t = Tmp::new("hs-race");
    let mut owner = Profile::open(&t.path("owner"), "owner").unwrap();
    owner.use_argon_for_tests(kibiina_crypto::recovery::TEST_ONLY_WEAK);
    owner.init("farm").unwrap();
    let folder = t.path("folder");
    let mut manager = join(&t, &mut owner, "manager", Role::Admin, &folder);
    let first = join(&t, &mut owner, "first", Role::Writer, &folder);
    let second = join(&t, &mut owner, "second", Role::Writer, &folder);
    let shared = DirBlindStore::new(&folder);
    owner.sync_with(&shared).unwrap();
    manager.sync_with(&shared).unwrap();

    // Apart: each syncs with a place of its own.
    let (mine, yours) = (t.path("mine"), t.path("yours"));
    owner.remove(&first.device_id().to_hex()[..12]).unwrap();
    owner.sync_with(&DirBlindStore::new(&mine)).unwrap();
    manager.remove(&second.device_id().to_hex()[..12]).unwrap();
    manager.sync_with(&DirBlindStore::new(&yours)).unwrap();
    assert_eq!(owner.hub_secret().unwrap().removals, 1);
    assert_eq!(manager.hub_secret().unwrap().removals, 1);

    // Together again.
    for _ in 0..3 {
        owner.sync_with(&shared).unwrap();
        manager.sync_with(&shared).unwrap();
    }
    let a = owner.hub_secret().unwrap();
    assert_eq!(a.removals, 2);
    assert_eq!(manager.hub_secret(), Some(a));
    for mut out in [first, second] {
        out.sync_with(&shared).unwrap();
        assert!(out.hub_secret().is_none_or(|x| x.removals < 2));
    }
}
