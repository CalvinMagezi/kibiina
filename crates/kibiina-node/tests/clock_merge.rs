//! G-201, ADR-0031: a device's clock is the larger of its wall clock and the
//! newest stamp it has read, so what it writes after reading sorts after it, even
//! when its own clock runs behind. A stamp more than a day ahead is left out.
//!
//! The library has one clock for the whole process (`set_clock`), so this file
//! holds the one test that sets it, and it moves "the wall" by hand between the
//! devices.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use kibiina_core::entry::Hlc;
use kibiina_core::role::Role;
use kibiina_node::{Profile, set_clock};

static WALL: AtomicU64 = AtomicU64::new(0);
static N: AtomicU32 = AtomicU32::new(0);

fn wall() -> u64 {
    WALL.load(Ordering::SeqCst)
}

fn newest(p: &Profile) -> Hlc {
    let c = p.circle().unwrap();
    let me = p.device_id();
    c.log().chain(&me).last().unwrap().header.hlc
}

#[test]
fn a_device_whose_clock_runs_behind_still_writes_after_what_it_has_read() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    assert!(set_clock(wall));
    let base = std::env::temp_dir().join(format!(
        "kibiina-clock-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let folder: PathBuf = base.join("shared");
    std::fs::create_dir_all(&base).unwrap();

    WALL.store(10 * DAY, Ordering::SeqCst);
    let mut owner = Profile::open(&base.join("owner"), "owner").unwrap();
    owner.init("farm").unwrap();
    owner.set_folder(&folder).unwrap();
    owner.sync().unwrap();
    let mut phone = Profile::open(&base.join("phone"), "phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, Some(&folder)).unwrap();
    owner.add("note", "from the owner").unwrap();
    let owners = newest(&owner);
    owner.sync().unwrap();

    // The phone's wall clock is five hours behind the owner's. It reads the
    // owner's entry, then writes.
    WALL.store(10 * DAY - 5 * 3_600_000, Ordering::SeqCst);
    phone.sync().unwrap();
    phone.add("note", "from the phone").unwrap();
    let phones = newest(&phone);
    assert!(
        phones > owners,
        "the phone read {owners:?} and wrote {phones:?}: it must sort after"
    );

    // A stamp more than a day ahead does not drag the phone's clock.
    WALL.store(10 * DAY, Ordering::SeqCst);
    let mut thief = Profile::open(&base.join("thief"), "thief").unwrap();
    let invite = owner
        .invite(&thief.join_request_code(), Role::Writer, &[])
        .unwrap();
    thief.join(&invite, Some(&folder)).unwrap();
    owner.sync().unwrap();
    thief.sync().unwrap();
    WALL.store(30 * DAY, Ordering::SeqCst);
    thief.add("note", "a clock a month ahead").unwrap();
    thief.sync().unwrap();
    WALL.store(10 * DAY, Ordering::SeqCst);
    phone.sync().unwrap();
    phone.add("note", "after the far stamp").unwrap();
    let after = newest(&phone);
    assert!(
        after.wall_ms < 11 * DAY,
        "a stamp a month ahead must not move the phone's clock: {after:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
}
