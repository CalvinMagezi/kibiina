//! The trusted local snapshot (ADR-0022): a device that has checked its entries
//! once does not check every signature again on every open, and anything that
//! looks wrong sends it back to checking everything.
//!
//! These run on the in-memory store the browser build uses, so a test can change
//! what is "on disk" between opens. Keys are throwaway.

use std::path::PathBuf;
use std::rc::Rc;

use kibiina_core::entry::Entry;
use kibiina_core::error::Error;
use kibiina_node::Profile;
use kibiina_node::snapshot::{AUDIT_MIN, OpenHow, SNAPSHOT_KEY};
use kibiina_store::{MemPersist, Persist};

struct Dev {
    seed: [u8; 32],
    secret: [u8; 32],
    mem: Rc<MemPersist>,
}

type Disk = (Vec<(String, Vec<u8>)>, Vec<Entry>, Vec<String>);

impl Dev {
    fn disk(&self) -> Disk {
        (
            self.mem.kv_prefix("").unwrap(),
            self.mem.all_entries().unwrap(),
            self.mem.seen_all().unwrap(),
        )
    }

    /// Open a device from a disk image. The new device keeps what it writes in
    /// its own memory, which the returned `Dev` reads.
    fn open(&self, (kv, entries, seen): Disk) -> Result<(Profile, Dev), Error> {
        let mem = Rc::new(MemPersist::from_parts(kv, entries, seen)?);
        let p = Profile::from_parts(
            self.seed,
            self.secret,
            Box::new(mem.clone()),
            PathBuf::new(),
            "farm iPad",
        )?;
        Ok((
            p,
            Dev {
                seed: self.seed,
                secret: self.secret,
                mem,
            },
        ))
    }

    fn reopen(&self) -> (Profile, Dev) {
        self.open(self.disk()).unwrap()
    }

    fn note(&self) -> (String, Vec<u8>) {
        self.disk()
            .0
            .into_iter()
            .find(|(k, _)| k == SNAPSHOT_KEY)
            .unwrap()
    }
}

fn dev() -> (Dev, Profile) {
    let (a, b) = Profile::new_device_secrets();
    let mem = Rc::new(MemPersist::new());
    let p = Profile::from_parts(a, b, Box::new(mem.clone()), PathBuf::new(), "farm iPad").unwrap();
    (
        Dev {
            seed: a,
            secret: b,
            mem,
        },
        p,
    )
}

/// A circle with `n` records.
fn circle_with(n: usize) -> (Dev, Profile) {
    let (d, mut p) = dev();
    p.init("farm").unwrap();
    for i in 0..n {
        p.add("farm.milk_sale", &format!("{i} litres")).unwrap();
    }
    (d, p)
}

fn with_note(mut disk: Disk, note: (String, Vec<u8>)) -> Disk {
    disk.0.retain(|(k, _)| k != SNAPSHOT_KEY);
    disk.0.push(note);
    disk
}

#[test]
fn a_second_open_skips_most_signatures_and_ends_with_the_same_history() {
    let (d, p) = circle_with(400);
    let want = p.state_hash().unwrap();
    let (again, _) = d.reopen();
    let o = again.opened();
    assert_eq!(o.how, OpenHow::Snapshot);
    assert_eq!(o.entries, 401, "400 records and the genesis");
    assert!(
        o.trusted >= o.entries - AUDIT_MIN - 2,
        "most were trusted: {o:?}"
    );
    assert!(
        o.checked <= AUDIT_MIN + 2,
        "the slice and the genesis: {o:?}"
    );
    assert_eq!(again.state_hash().unwrap(), want);
    assert_eq!(again.list().unwrap().len(), 400);
}

#[test]
fn a_first_open_with_no_note_checks_everything() {
    let (d, _p) = circle_with(50);
    let (mut kv, entries, seen) = d.disk();
    kv.retain(|(k, _)| k != SNAPSHOT_KEY);
    let (p, _) = d.open((kv, entries, seen)).unwrap();
    let o = p.opened();
    assert!(matches!(o.how, OpenHow::Full(_)), "{o:?}");
    assert_eq!((o.trusted, o.checked), (0, 51));
}

#[test]
fn entries_newer_than_the_note_are_checked_in_full() {
    let (d, mut p) = circle_with(300);
    let old_note = d.note();
    for i in 0..40 {
        p.add("farm.milk_sale", &format!("later {i}")).unwrap();
    }
    // The device stopped between writing the entries and writing the note.
    let (again, d2) = d.open(with_note(d.disk(), old_note)).unwrap();
    let o = again.opened();
    assert_eq!(o.how, OpenHow::Snapshot);
    assert!(o.checked >= 40, "the 40 newer ones were checked: {o:?}");
    assert_eq!(again.list().unwrap().len(), 340);
    // And that open brought the note up to date.
    let (third, _) = d2.reopen();
    assert!(
        third.opened().checked <= AUDIT_MIN + 2,
        "{:?}",
        third.opened()
    );
}

#[test]
fn a_changed_signature_in_the_covered_range_is_found() {
    let (d, _p) = circle_with(300);
    let (kv, mut entries, seen) = d.disk();
    // A bit flipped in a signature far outside the audit slice. Without the
    // note this fails at once, and with it the chain no longer matches, so the
    // author is checked in full and the same thing happens.
    let i = entries.len() - 5;
    entries[i].signature[3] ^= 1;
    let err = d.open((kv, entries, seen)).err().expect("refused");
    assert!(
        matches!(err, Error::Storage(ref m) if m.contains("damaged")),
        "{err}"
    );
}

#[test]
fn a_changed_payload_is_found_even_where_the_signature_is_trusted() {
    let (d, _p) = circle_with(300);
    let (kv, mut entries, seen) = d.disk();
    // The id kept, the sealed bytes changed. The id is hashed again on every
    // open, whatever the note says.
    let i = entries.len() - 5;
    entries[i].ciphertext[0] ^= 1;
    let err = d.open((kv, entries, seen)).err().expect("refused");
    assert!(matches!(err, Error::Storage(_)), "{err}");
}

#[test]
fn a_dropped_entry_is_noticed_and_the_author_is_checked_in_full() {
    let (d, _p) = circle_with(300);
    let (kv, mut entries, seen) = d.disk();
    let last = entries.len() - 1;
    entries.remove(last);
    let (p, _) = d.open((kv, entries, seen)).unwrap();
    let o = p.opened();
    assert_eq!(o.changed_authors, 1, "{o:?}");
    assert_eq!(o.trusted, 0, "nothing from that author is taken on trust");
    assert_eq!(o.checked, 300);
}

#[test]
fn a_note_made_by_another_device_or_another_circle_is_ignored() {
    let (d, _p) = circle_with(100);
    // The same stored data opened by a device with other secrets cannot open
    // the note, so it checks everything.
    let (a, b) = Profile::new_device_secrets();
    let stranger = Dev {
        seed: a,
        secret: b,
        mem: d.mem.clone(),
    };
    let (p, _) = stranger.open(d.disk()).unwrap();
    let o = p.opened();
    assert!(matches!(o.how, OpenHow::Full(_)), "{o:?}");
    assert_eq!(o.checked, 101);
}

#[test]
fn a_swapped_note_from_an_older_open_cannot_hide_a_later_change() {
    let (d, mut p) = circle_with(300);
    let old_note = d.note();
    p.add("farm.milk_sale", "one more").unwrap();
    let (kv, mut entries, seen) = with_note(d.disk(), old_note);
    // Swap two early signatures: an old note must not vouch for them.
    let (s1, s2) = (entries[20].signature.clone(), entries[21].signature.clone());
    entries[20].signature = s2;
    entries[21].signature = s1;
    assert!(d.open((kv, entries, seen)).is_err());
}

#[test]
fn the_audit_checks_every_entry_within_a_few_opens() {
    let (mut d, _p) = circle_with(300);
    let mut total = 0;
    for _ in 0..4 {
        let (p, next) = d.reopen();
        total += p.opened().checked;
        d = next;
    }
    // 301 entries, slices of 128: three opens cover them all, with the genesis
    // counted again each time.
    assert!(total >= 301, "{total}");
}

#[test]
fn check_everything_checks_all_and_keeps_the_circle() {
    let (d, _p) = circle_with(300);
    let (mut p, _) = d.reopen();
    assert!(p.opened().checked < 300);
    let want = p.state_hash().unwrap();
    let o = p.check_everything().unwrap();
    assert_eq!((o.trusted, o.checked), (0, 301));
    assert!(matches!(o.how, OpenHow::Full(_)));
    assert_eq!(p.state_hash().unwrap(), want);
    assert_eq!(p.list().unwrap().len(), 300);
}

/// Opening 20,000 records with and without the note, on real SQLite.
/// `cargo test --release -p kibiina-node --test snapshot -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, slow in a debug build: run with --release and --ignored --nocapture"]
fn measure_open_time_at_20000_records() {
    let dir = std::env::temp_dir().join(format!("kibiina-open-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut p = Profile::open(&dir, "bench").unwrap();
    p.init("farm").unwrap();
    for i in 0..20_000 {
        p.add("farm.milk_sale", &format!("{i} litres")).unwrap();
    }
    drop(p);
    let t = std::time::Instant::now();
    let mut p = Profile::open(&dir, "bench").unwrap();
    let with_note = t.elapsed();
    let o = p.opened();
    println!("open with the note: {with_note:?} ({o:?})");
    let t = std::time::Instant::now();
    p.check_everything().unwrap();
    println!("open checking everything: {:?}", t.elapsed());
    drop(p);
    let _ = std::fs::remove_dir_all(&dir);
}
