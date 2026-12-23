//! G-271: a device that stays on (`sync --every`, `hub --every`) holds the circle
//! in memory while other commands (`add`, `invite`, `remove`) run as separate
//! processes on the same home. Here one `Profile` plays the loop and a second
//! `Profile` on the same folder plays the other command. Real SQLite, real
//! crypto, throwaway keys. This file sets the clock for the whole test binary,
//! so it holds every test that needs time to move.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;

static N: AtomicU32 = AtomicU32::new(0);
static NOW: AtomicU64 = AtomicU64::new(0);
const DAY: u64 = 86_400_000;

fn clock() -> u64 {
    NOW.load(Ordering::SeqCst)
}

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-test-{}-{}-{name}",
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

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

/// The clock is global to the process, so the tests run one after another.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn start_clock() -> std::sync::MutexGuard<'static, ()> {
    let g = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // Ignore the answer: the first test to get here sets it, the rest find it set.
    let _ = kibiina_node::set_clock(clock);
    NOW.store(1_800_000_000_000, Ordering::SeqCst);
    g
}

struct World {
    _t: Tmp,
    /// The long-running loop's copy.
    looping: Profile,
    /// A second command on the same home, opened fresh each time it is used.
    home: PathBuf,
    /// Another device, to see what really arrives.
    other: Profile,
}

fn world(name: &str) -> World {
    let t = Tmp::new(name);
    let folder = t.path("shared");
    let home = t.path("home");
    let mut looping = Profile::open(&home, "farm laptop").unwrap();
    looping.init("farm").unwrap();
    looping.set_folder(&folder).unwrap();
    looping.sync().unwrap();
    let mut other = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = looping
        .invite(&other.join_request_code(), Role::Writer, &[])
        .unwrap();
    other.join(&invite, Some(&folder)).unwrap();
    looping.sync().unwrap();
    other.sync().unwrap();
    World {
        _t: t,
        looping,
        home,
        other,
    }
}

impl World {
    /// What `kibiina add` does: open the home, write, and be gone.
    fn second_command_adds(&self, text: &str) {
        let mut p = Profile::open(&self.home, "farm laptop").unwrap();
        p.add("farm.note", text).unwrap();
    }
}

#[test]
fn a_record_written_by_a_second_command_reaches_the_other_device_on_the_next_round() {
    let _g = start_clock();
    let mut w = world("second-command");
    w.second_command_adds("five litres more");
    // The loop's next round, as it was before the fix: it never saw the record.
    w.looping.sync().unwrap();
    w.other.sync().unwrap();
    assert!(
        texts(&w.other).contains(&"five litres more".to_string()),
        "{:?}",
        texts(&w.other)
    );
    // And the loop itself lists it, so the next record it writes follows it.
    assert!(texts(&w.looping).contains(&"five litres more".to_string()));
}

#[test]
fn no_sequence_number_is_used_twice_after_a_quiet_day() {
    let _g = start_clock();
    let mut w = world("quiet-day");
    w.second_command_adds("before the quiet day");
    // A day and a bit with nothing written: the loop's next round writes its
    // heartbeat, and it must go after the record the other command wrote.
    NOW.fetch_add(DAY + 60_000, Ordering::SeqCst);
    w.looping.sync().unwrap();
    w.looping.sync().unwrap();
    // The phone has been quiet a day too, and writes its own heartbeat.
    w.other.sync().unwrap();
    w.looping.sync().unwrap();

    let me = w.looping.device_id();
    let chain: Vec<_> = w
        .looping
        .circle()
        .unwrap()
        .log()
        .chain(&me)
        .iter()
        .map(|e| (e.header.seq, e.header.kind.clone()))
        .collect();
    let seqs: Vec<u64> = chain.iter().map(|(s, _)| *s).collect();
    assert_eq!(
        seqs,
        (1..=seqs.len() as u64).collect::<Vec<_>>(),
        "{chain:?}"
    );
    assert!(chain.iter().any(|(_, k)| k == "kibiina.heartbeat"));
    // What is saved is what is in memory, and the other device holds the same.
    let fresh = Profile::open(&w.home, "farm laptop").unwrap();
    assert_eq!(fresh.state_hash().unwrap(), w.looping.state_hash().unwrap());
    assert_eq!(
        w.other.state_hash().unwrap(),
        w.looping.state_hash().unwrap()
    );
    assert!(texts(&w.other).contains(&"before the quiet day".to_string()));
}

#[test]
fn a_write_after_another_command_wrote_takes_the_next_number() {
    let _g = start_clock();
    let mut w = world("write-after");
    w.second_command_adds("from the second command");
    // No sync in between: the write itself must look at what is saved.
    w.looping.add("farm.note", "from the loop").unwrap();
    w.looping.sync().unwrap();
    w.other.sync().unwrap();
    let fresh = Profile::open(&w.home, "farm laptop").unwrap();
    let t = texts(&fresh);
    assert!(t.contains(&"from the second command".to_string()), "{t:?}");
    assert!(t.contains(&"from the loop".to_string()), "{t:?}");
    assert_eq!(w.other.state_hash().unwrap(), fresh.state_hash().unwrap());
}

#[test]
fn a_change_of_members_made_by_another_command_is_noticed() {
    let _g = start_clock();
    let mut w = world("members");
    let before = w.looping.members().unwrap().len();
    {
        let mut p = Profile::open(&w.home, "farm laptop").unwrap();
        let guest = Profile::open(&w._t.path("guest"), "guest").unwrap();
        p.invite(&guest.join_request_code(), Role::Reader, &[])
            .unwrap();
    }
    assert!(w.looping.catch_up().unwrap());
    assert_eq!(w.looping.members().unwrap().len(), before + 1);
    // Nothing more changed, so the second look is free.
    assert!(!w.looping.catch_up().unwrap());
}

#[test]
fn a_hub_or_folder_set_by_another_command_is_noticed() {
    let _g = start_clock();
    let mut w = world("settings");
    assert!(!w.looping.catch_up().unwrap());
    {
        let mut p = Profile::open(&w.home, "farm laptop").unwrap();
        p.set_hub("http://127.0.0.1:9").unwrap();
    }
    assert!(w.looping.catch_up().unwrap());
    assert_eq!(w.looping.hub(), Some("http://127.0.0.1:9"));
}

/// G-302: the loop takes in what was added and does not read the whole history
/// again. A full read would replace the report of the last open.
#[test]
fn catching_up_on_new_records_does_not_read_the_history_again() {
    let _g = start_clock();
    let mut w = world("only-the-new");
    let opened = w.looping.opened();
    w.second_command_adds("one");
    w.second_command_adds("two");
    assert!(w.looping.catch_up().unwrap());
    assert_eq!(w.looping.opened(), opened, "read from the start again");
    assert!(!w.looping.catch_up().unwrap());
    let fresh = Profile::open(&w.home, "farm laptop").unwrap();
    assert_eq!(texts(&w.looping), texts(&fresh));
    assert_eq!(w.looping.state_hash().unwrap(), fresh.state_hash().unwrap());
    // And it can carry on writing from there.
    w.looping.add("farm.note", "three").unwrap();
    w.looping.sync().unwrap();
    w.other.sync().unwrap();
    assert_eq!(texts(&w.other), ["one", "two", "three"]);
}

/// G-190: old records brought in together are one write, and count like records
/// added one by one.
#[test]
fn many_records_added_together_are_all_saved_and_reach_the_other_device() {
    let _g = start_clock();
    let mut w = world("many");
    let lines: Vec<String> = (0..500).map(|i| format!("old record {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(w.looping.add_many("farm.note", &lines).unwrap(), 500);
    assert_eq!(w.looping.add_many("farm.note", &[]).unwrap(), 0);
    let fresh = Profile::open(&w.home, "farm laptop").unwrap();
    assert_eq!(texts(&fresh), lines);
    assert_eq!(fresh.state_hash().unwrap(), w.looping.state_hash().unwrap());
    let (total, newest) = fresh.list_newest(3).unwrap();
    assert_eq!(total, 500);
    let newest: Vec<&str> = newest.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(newest, &lines[497..]);
    assert_eq!(fresh.list_newest(0).unwrap().0, 500);
    w.looping.sync().unwrap();
    w.other.sync().unwrap();
    assert_eq!(texts(&w.other), lines);
}
