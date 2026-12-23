//! "Safe" has to be honest (G-031, G-044, G-022, ADR-0022): a reader's copy is
//! seen, pictures not yet sent are a risk that grows, and what each device's
//! entries take up is shown. Real SQLite, real files, throwaway keys.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_backup::{Level, Waiting};
use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-safety-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_readers_copy_is_seen_and_counted_and_called_read_only() {
    let t = Tmp::new("reader");
    let folder = t.path("shared");
    let mut owner = Profile::open(&t.path("owner"), "farm iPad").unwrap();
    owner.init("farm").unwrap();
    owner.set_folder(&folder).unwrap();
    owner.add("farm.note", "bought feed").unwrap();
    owner.sync().unwrap();

    let mut aunt = Profile::open(&t.path("aunt"), "aunt's phone").unwrap();
    let invite = owner
        .invite(&aunt.join_request_code(), Role::Reader, &[])
        .unwrap();
    aunt.join(&invite, Some(&folder)).unwrap();
    owner.sync().unwrap();
    aunt.sync().unwrap(); // reads everything, and sends one heartbeat
    owner.sync().unwrap();

    let r = owner.status().unwrap();
    assert_eq!(r.health.fresh_copies, 2, "{:?}", r.health);
    assert_eq!(r.health.read_only_copies, 1);
    let row = r.rows.iter().find(|w| w.label == "aunt's phone").unwrap();
    assert!(row.read_only && row.last_seen_ms.is_some(), "{row:?}");
    // The heartbeat is a counted entry on every replica, and not a record.
    assert_eq!(owner.state_hash().unwrap(), aunt.state_hash().unwrap());
    assert_eq!(owner.list().unwrap().len(), 1);
    // And the reader still cannot add records that count.
    aunt.add("farm.note", "i should not be able to").unwrap();
    aunt.sync().unwrap();
    owner.sync().unwrap();
    assert_eq!(owner.list().unwrap().len(), 1);
    let theirs = owner
        .status()
        .unwrap()
        .storage
        .into_iter()
        .find(|s| s.label == "aunt's phone")
        .unwrap();
    assert!(theirs.uncounted_bytes > 0, "{theirs:?}");
}

#[test]
fn pictures_not_sent_yet_are_counted_and_age_into_a_warning() {
    let t = Tmp::new("waiting");
    let mut p = Profile::open(&t.path("owner"), "farm iPad").unwrap();
    p.init("farm").unwrap();
    let now = p.status().unwrap().now_ms;
    let level = |p: &Profile| p.status().unwrap().health;
    assert_eq!(level(&p).waiting, Waiting::default());

    p.set_waiting(Waiting {
        pieces: 4,
        bytes: 200_000,
        oldest_ms: Some(now - 3_600_000),
    });
    let h = level(&p);
    assert_eq!(h.waiting.pieces, 4);
    assert!(
        h.reasons.iter().any(|r| r.contains("not sent yet")),
        "{:?}",
        h.reasons
    );

    p.set_waiting(Waiting {
        pieces: 4,
        bytes: 200_000,
        oldest_ms: Some(now - 9 * 86_400_000),
    });
    let h = level(&p);
    assert_eq!(h.level, Level::Red);
    assert!(
        h.reasons.iter().any(|r| r.contains("9 days")),
        "{:?}",
        h.reasons
    );
}

#[test]
fn kept_pieces_are_waiting_until_they_are_sent() {
    let t = Tmp::new("keep");
    let folder = t.path("shared");
    let docs = t.path("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("page1.txt"), vec![7u8; 150_000]).unwrap();
    let mut p = Profile::open(&t.path("owner"), "farm iPad").unwrap();
    p.init("farm").unwrap();
    p.set_folder(&folder).unwrap();
    p.keep_folder(&docs, false).unwrap();
    let store = DirBlindStore::new(folder);
    let w = p.keep_waiting(&store).unwrap();
    assert_eq!(
        w.pieces, 10,
        "150,000 bytes in pieces of 16 KiB (a small file)"
    );
    assert!(w.bytes > 150_000 && w.oldest_ms.is_some());
    assert_eq!(p.keep_send_chunks(&store).unwrap().sent, 10);
    assert_eq!(p.keep_waiting(&store).unwrap(), Waiting::default());
}

#[test]
fn status_says_how_the_circle_was_opened_and_what_each_device_holds() {
    let t = Tmp::new("open");
    let mut p = Profile::open(&t.path("owner"), "farm iPad").unwrap();
    p.init("farm").unwrap();
    for i in 0..200 {
        p.add("farm.note", &format!("note {i}")).unwrap();
    }
    drop(p);
    let p = Profile::open(&t.path("owner"), "farm iPad").unwrap();
    let r = p.status().unwrap();
    assert_eq!(r.opened.entries, 201);
    assert!(r.opened.trusted > 0, "{:?}", r.opened);
    assert_eq!(r.storage.len(), 1);
    assert_eq!(r.storage[0].entries, 201);
    assert_eq!(r.storage[0].uncounted_bytes, 0);
}

/// G-282, ADR-0066. Devices do not all update on one day. The older one says
/// that it is missing something, and who wrote it.
#[test]
fn a_record_from_a_newer_build_is_said_and_not_skipped_in_silence() {
    let t = Tmp::new("newer");
    let folder = t.path("shared");
    let mut laptop = Profile::open(&t.path("laptop"), "owner laptop").unwrap();
    laptop.init("farm").unwrap();
    laptop.set_folder(&folder).unwrap();
    let mut phone = Profile::open(&t.path("phone"), "old phone").unwrap();
    let invite = laptop
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, Some(&folder)).unwrap();
    laptop.sync().unwrap();
    phone.sync().unwrap();
    assert!(phone.newer_writers().unwrap().is_empty());

    // What a later build might write: a kept file in a layout not known yet.
    laptop.add("keep.file", "keep/3\npath book.txt\n").unwrap();
    laptop.sync().unwrap();
    phone.sync().unwrap();
    assert_eq!(phone.newer_writers().unwrap(), ["creator"]);
    let reasons = phone.status().unwrap().health.reasons;
    assert!(
        reasons.iter().any(|r| r.contains("newer Kibiina")),
        "{reasons:?}"
    );
    assert!(
        laptop.newer_writers().unwrap().is_empty(),
        "not about itself"
    );

    // An app cannot take a kind that would look like that by mistake.
    let e = phone.add("app.note", "mine").unwrap_err();
    assert!(e.to_string().contains("belong to Kibiina"), "{e}");
    phone.add("farm.note", "fine").unwrap();
}
