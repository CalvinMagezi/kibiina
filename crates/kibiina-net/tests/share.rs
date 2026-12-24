//! Each member device has a share of the hub, and pictures never take the room
//! kept for records (ADR-0045).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use kibiina_core::role::Role;
use kibiina_net::{HttpStore, HubConfig, HubHandle, Level, Retry};
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, NoRoom, StoreError};

const KB: usize = 1000;

fn blob(n: u64) -> String {
    format!("blobs/0123456789abcdef/{n:064x}")
}

/// A hub on the secure road with an admin (device 1) and two members (2, 3).
fn farm_hub(t: &Tmp, s: &Secure, edit: impl FnOnce(&mut HubConfig)) -> HubHandle {
    s.roster
        .replace(
            None,
            1,
            vec![
                (device(1).1, Level::Admin),
                (device(2).1, Level::Member),
                (device(3).1, Level::Member),
            ],
        )
        .unwrap();
    hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
        edit(c);
    })
}

fn client_of(s: &Secure, h: &HubHandle, n: u8) -> HttpStore {
    s.client(h.addr(), device(n).0)
}

/// A client that stops sending after a refusal, as the command does.
fn patient(s: &Secure, h: &HubHandle, secret: [u8; 32]) -> HttpStore {
    let retry = Retry {
        hold_off: Duration::from_secs(3600),
        ..Retry::instant()
    };
    HttpStore::secure_with_retry(s.url(h.addr()), s.link(secret), retry)
}

fn small_shares(c: &mut HubConfig) {
    c.shares.pictures = 200 * KB as u64;
    c.shares.records = 50 * KB as u64;
}

fn refused(r: Result<bool, StoreError>) -> NoRoom {
    match r {
        Err(StoreError::NoRoom(why)) => why,
        other => panic!("expected no room, got {other:?}"),
    }
}

#[test]
fn a_member_fills_its_own_share_and_records_still_get_through() {
    let t = Tmp::new("share-basic");
    let s = Secure::new();
    let h = farm_hub(&t, &s, small_shares);
    let phone = client_of(&s, &h, 2);
    assert!(phone.put_if_absent(&blob(1), &bytes(150 * KB, 1)).unwrap());
    // One piece of a kept file is a little over 64 KiB, and the answer that
    // says why still reaches the sender.
    assert_eq!(
        refused(phone.put_if_absent(&blob(2), &bytes(65_600, 2))),
        NoRoom::Share
    );
    assert_eq!(h.used(), 150 * KB as u64, "nothing of it was kept");
    // What is already there costs nothing to send again.
    assert!(!phone.put_if_absent(&blob(1), &bytes(150 * KB, 1)).unwrap());
    // Records have their own share.
    assert!(phone.put_if_absent(&name(1), &bytes(40 * KB, 3)).unwrap());
    assert_eq!(
        refused(phone.put_if_absent(&name(2), &bytes(20 * KB, 4))),
        NoRoom::Share
    );
    // Another member has its own share, and an admin has none.
    let other = client_of(&s, &h, 3);
    assert!(other.put_if_absent(&blob(3), &bytes(150 * KB, 5)).unwrap());
    let admin = client_of(&s, &h, 1);
    assert!(admin.put_if_absent(&blob(4), &bytes(500 * KB, 6)).unwrap());
    assert!(admin.put_if_absent(&name(3), &bytes(90 * KB, 7)).unwrap());
}

#[test]
fn a_large_file_is_refused_at_its_first_piece() {
    let t = Tmp::new("share-early");
    let s = Secure::new();
    let h = farm_hub(&t, &s, small_shares);
    let phone = client_of(&s, &h, 2);
    let big = bytes(2_000 * KB, 1);
    assert_eq!(refused(phone.put_if_absent(&blob(1), &big)), NoRoom::Share);
    let sent = phone.stats().snapshot().sent;
    assert!(sent < 300 * KB as u64, "{sent} bytes went before the no");
    assert_eq!(h.used(), 0);
}

#[test]
fn a_named_device_and_a_hub_with_shares_off_have_no_limit() {
    let t = Tmp::new("share-named");
    let s = Secure::new();
    let h = farm_hub(&t, &s, |c| {
        small_shares(c);
        c.shares.exempt = vec![device(2).1[..8].to_vec()];
    });
    let backup = client_of(&s, &h, 2);
    assert!(backup.put_if_absent(&blob(1), &bytes(500 * KB, 1)).unwrap());
    let phone = client_of(&s, &h, 3);
    assert_eq!(
        refused(phone.put_if_absent(&blob(2), &bytes(500 * KB, 2))),
        NoRoom::Share
    );
    h.stop();
    let h = farm_hub(&t, &s, |c| c.shares = kibiina_net::Shares::off());
    let phone = client_of(&s, &h, 3);
    assert!(phone.put_if_absent(&blob(2), &bytes(500 * KB, 2)).unwrap());
}

#[test]
fn the_last_room_on_the_hub_takes_only_records() {
    let t = Tmp::new("share-room");
    let s = Secure::new();
    let h = farm_hub(&t, &s, |c| {
        c.max_bytes = 300 * KB as u64;
        c.records_room = Some(100 * KB as u64);
    });
    let admin = client_of(&s, &h, 1);
    assert!(admin.put_if_absent(&blob(1), &bytes(180 * KB, 1)).unwrap());
    // Admins too: the room is the hub's, not a device's.
    assert_eq!(
        refused(admin.put_if_absent(&blob(2), &bytes(40 * KB, 2))),
        NoRoom::KeptForRecords
    );
    let phone = client_of(&s, &h, 2);
    assert!(phone.put_if_absent(&name(1), &bytes(100 * KB, 3)).unwrap());
    assert_eq!(
        refused(phone.put_if_absent(&name(2), &bytes(30 * KB, 4))),
        NoRoom::Full
    );
}

#[test]
fn the_room_for_records_holds_on_the_old_road_too() {
    let t = Tmp::new("share-plain");
    let h = hub_with(t.path("store"), |c| c.max_bytes = 800 * KB as u64);
    let c = client(h.addr());
    // An eighth of a small limit is kept, and there are no shares here.
    assert!(c.put_if_absent(&blob(1), &bytes(690 * KB, 1)).unwrap());
    assert_eq!(
        refused(c.put_if_absent(&blob(2), &bytes(20 * KB, 2))),
        NoRoom::KeptForRecords
    );
    assert!(c.put_if_absent(&name(1), &bytes(100 * KB, 3)).unwrap());
}

#[test]
fn the_count_is_kept_when_the_hub_starts_again() {
    let t = Tmp::new("share-restart");
    let s = Secure::new();
    let file = t.path("hub.shares");
    let start = |s: &Secure| {
        farm_hub(&t, s, |c| {
            small_shares(c);
            c.shares.file = Some(file.clone());
        })
    };
    let h = start(&s);
    let phone = client_of(&s, &h, 2);
    assert!(phone.put_if_absent(&blob(1), &bytes(150 * KB, 1)).unwrap());
    h.stop();
    let h = start(&s);
    let phone = client_of(&s, &h, 2);
    assert_eq!(
        refused(phone.put_if_absent(&blob(2), &bytes(60 * KB, 2))),
        NoRoom::Share
    );
}

#[test]
fn an_upload_cut_part_way_is_counted_once() {
    let t = Tmp::new("share-cut");
    let s = Secure::new();
    // Room for exactly this one object: counting any of it twice refuses it.
    let data = bytes(600 * KB, 1);
    let h = farm_hub(&t, &s, |c| {
        small_shares(c);
        c.shares.pictures = data.len() as u64;
    });
    let flaky = Flaky::start(h.addr(), vec![400 * KB], vec![]);
    let phone = s.client(flaky.addr, device(2).0);
    assert!(phone.put_if_absent(&blob(1), &data).unwrap());
    assert!(phone.stats().snapshot().retries > 0, "the link was cut");
    assert_eq!(
        refused(phone.put_if_absent(&blob(2), &bytes(10, 2))),
        NoRoom::Share
    );
}

#[test]
fn many_uploads_at_once_cannot_pass_a_share() {
    // Run more than once: this failed on Windows, where a connection broke
    // and the second try was counted as another upload (G-844). Why the
    // connection broke is not known yet. One round is enough when it is.
    for round in 0..25 {
        race_for_a_share(round);
    }
}

fn race_for_a_share(round: u32) {
    let t = Tmp::new(&format!("share-race-{round}"));
    let s = Arc::new(Secure::new());
    let h = farm_hub(&t, &s, small_shares);
    let addr = h.addr();
    let threads: Vec<_> = (0..12u64)
        .map(|i| {
            let s = s.clone();
            std::thread::spawn(move || {
                let said = Arc::new(Mutex::new(Vec::new()));
                let heard = said.clone();
                let phone = s
                    .client(addr, device(2).0)
                    .with_notice(Arc::new(move |m: &str| {
                        heard.lock().unwrap().push(m.to_string())
                    }));
                let answer = phone.put_if_absent(&blob(i), &bytes(60 * KB, i as u8));
                let said = said.lock().unwrap().clone();
                (answer, said)
            })
        })
        .collect();
    let (answers, said): (Vec<_>, Vec<_>) = threads.into_iter().map(|t| t.join().unwrap()).unzip();
    let said: Vec<_> = said.into_iter().flatten().collect();
    // Each upload is kept or told there is no room. Anything else is a fault
    // of its own, and the message says which.
    let odd: Vec<String> = answers
        .iter()
        .filter(|a| !matches!(a, Ok(_) | Err(StoreError::NoRoom(NoRoom::Share))))
        .map(|a| format!("{a:?}"))
        .collect();
    let used = h.used();
    assert!(
        odd.is_empty(),
        "round {round}, used {used} bytes, said {said:?}, and: {odd:#?}"
    );
    let kept = answers.iter().filter(|a| a.is_ok()).count();
    assert_eq!(
        kept, 3,
        "round {round}: 200 KB holds three of 60 KB, used {used}, said {said:?}: {answers:?}"
    );
    // A try that broke may still hold room when the last answer arrives. The
    // hub gives it back once it sees the broken link, so wait for that. Room
    // that is never given back still fails here.
    let waited = std::time::Instant::now();
    while h.used() != 180 * KB as u64 && waited.elapsed() < std::time::Duration::from_secs(120) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        h.used(),
        180 * KB as u64,
        "round {round}, at the last answer {used}, said {said:?}"
    );
}

#[test]
fn a_client_that_was_told_no_stops_sending_that_kind() {
    let t = Tmp::new("share-hold");
    let s = Secure::new();
    let h = farm_hub(&t, &s, small_shares);
    let phone = patient(&s, &h, device(2).0);
    refused(phone.put_if_absent(&blob(1), &bytes(210 * KB, 1)));
    let before = phone.stats().snapshot();
    assert_eq!(
        refused(phone.put_if_absent(&blob(2), &bytes(10 * KB, 2))),
        NoRoom::Share
    );
    assert_eq!(phone.stats().snapshot(), before, "no paid data was spent");
    // Records are another kind, and go at once.
    assert!(phone.put_if_absent(&name(1), &bytes(10 * KB, 3)).unwrap());
}

/// G-475: a file named like a directory would block everything under it for
/// good, since nothing is overwritten. No member can make one.
#[test]
fn no_file_can_stand_where_a_directory_has_to_be() {
    let t = Tmp::new("share-squat");
    let s = Secure::new();
    let h = farm_hub(&t, &s, |_| {});
    let phone = client_of(&s, &h, 2);
    for squat in [
        "blobs",
        "blobs/0123456789abcdef",
        "0123456789abcdef",
        "0123456789abcdef/fedcba9876543210",
    ] {
        assert!(phone.put_if_absent(squat, b"junk").is_err(), "{squat}");
    }
    assert_eq!(h.used(), 0);
    assert!(phone.put_if_absent(&blob(1), b"piece").unwrap());
    assert!(phone.put_if_absent(&name(1), b"records").unwrap());
}

#[test]
fn a_phone_over_its_share_still_syncs_and_keeps_its_pictures() {
    let t = Tmp::new("share-phone");
    let s = Secure::new();
    // The hub's first caller, the owner, becomes its admin.
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
        c.shares.pictures = 100 * KB as u64;
    });
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    let owner_store = s.client(h.addr(), owner.channel_secret());
    owner.sync_with(&owner_store).unwrap();
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    owner.sync_with(&owner_store).unwrap();
    let roster = owner.hub_roster().unwrap();
    let devices: Vec<_> = roster
        .devices
        .iter()
        .map(|(k, admin)| {
            let level = if *admin { Level::Admin } else { Level::Member };
            (*k, level)
        })
        .collect();
    assert!(owner_store.send_roster(roster.version, &devices).unwrap());

    let phone_store = patient(&s, &h, phone.channel_secret());
    phone.sync_with(&phone_store).unwrap();
    let pictures = t.path("pictures");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(pictures.join("page.jpg"), bytes(300 * KB, 7)).unwrap();
    phone.keep_folder(&pictures, false).unwrap();
    phone.add("farm.note", "calf born").unwrap();
    phone.sync_with(&phone_store).unwrap();
    let sent = phone.keep_send_chunks(&phone_store).unwrap();
    assert_eq!(sent.why, Some(NoRoom::Share));
    assert!(sent.held_back > 0, "{sent:?}");
    let waiting = phone.keep_held_back(&phone_store.place()).unwrap();
    assert_eq!(waiting.pieces, sent.held_back);
    assert!(waiting.bytes > 0 && waiting.oldest_ms.is_some());

    // The record of the calf reached the circle all the same.
    owner.sync_with(&owner_store).unwrap();
    let texts: Vec<_> = owner.list().unwrap().into_iter().map(|r| r.text).collect();
    assert!(texts.contains(&"calf born".to_string()), "{texts:?}");

    // Given room, the same pictures go, and the note is cleared.
    h.stop();
    let h = hub_with(t.path("hub"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
    });
    let phone_store = patient(&s, &h, phone.channel_secret());
    let again = phone.keep_send_chunks(&phone_store).unwrap();
    assert_eq!((again.held_back, again.why), (0, None));
    assert!(again.sent > 0);
    assert_eq!(
        phone.keep_held_back(&phone_store.place()).unwrap().pieces,
        0
    );
}
