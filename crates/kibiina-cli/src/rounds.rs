//! Rounds of syncing: one, or again and again. Used by `sync`, `hub` and
//! `db keep --every`.

use std::path::{Path, PathBuf};

use kibiina_engine::hub::secret as hub_secret;
use kibiina_engine::hub::usage;
use kibiina_node::Profile;

use super::{clean, friendly, hub};

/// One round of `sync` with one road: entries, then the pieces of kept files.
fn sync_road(p: &mut Profile, road: &hub::Road, say_where: bool) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let used_before = road.stats.as_ref().map(|s| s.snapshot());
    let word = hub::Ticker::for_person(road.stats.clone());
    let r = p.sync_with(road.store.as_ref()).map_err(e)?;
    if say_where {
        println!("With {}:", road.name);
    }
    println!(
        "Done. {} new, {} already held, {} sent.",
        r.stored,
        r.duplicates,
        r.uploaded.len()
    );
    if r.rejected_total() > 0 {
        println!("{} entries were refused as not valid.", r.rejected_total());
    }
    if r.unreadable > 0 {
        println!(
            "{} files in the shared place could not be read and were skipped.",
            r.unreadable
        );
    }
    if r.held > 0 {
        println!("{} entries are waiting for earlier ones to arrive.", r.held);
    }
    if !r.store_forks.is_empty() {
        println!("Warning: a device may have been copied. Ask the admin to check.");
    }
    let n = p.keep_send_chunks(road.store.as_ref()).map_err(e)?;
    drop(word);
    if n.sent > 0 {
        println!("{} pieces of kept files were sent.", n.sent);
    }
    if let Some(why) = n.why {
        println!(
            "{} pieces of pictures and kept files stayed on this device: {why}.",
            n.held_back
        );
    }
    if let (Some(s), Some(before)) = (&road.stats, used_before) {
        let now = s.snapshot();
        let used = (now.sent - before.sent) + (now.received - before.received);
        println!("This used about {} of data.", hub::human_bytes(used));
    }
    Ok(())
}

/// One round of `sync` over every road this device has. A road that cannot be
/// reached is said and skipped, as long as one of them worked.
pub fn sync_once(p: &mut Profile, home: &Path) -> Result<(), String> {
    let roads = hub::roads(p, home)?;
    let heard = sync_roads(p, &roads)?;
    after_sync(p, home, &roads, heard);
    Ok(())
}

/// What follows a round of syncing: the hub learns what it should, and this
/// device takes the hub's new secret when the circle drew one (ADR-0043).
fn after_sync(p: &Profile, home: &Path, roads: &[hub::Road], hub_answers: bool) {
    for road in roads {
        road.settle(home);
    }
    if hub_answers {
        tell_the_hub(p, home);
    }
    if let Some(m) = hub_secret::follow(p, home) {
        println!("{m}");
    }
    if let Ok(Some(m)) = p.newer_note() {
        println!("{}", clean(&m));
    }
}

/// Tell the hub who the circle has, when this device is the one to say.
fn tell_the_hub(p: &Profile, home: &Path) {
    if let Some(m) = hub::push_roster(p, home) {
        println!("{m}");
    }
    if let Some(m) = hub_secret::send(p, home) {
        println!("{m}");
    }
}

/// What the roads of a profile were made from. When it changes the loop makes
/// them again.
fn road_settings(p: &Profile, home: &Path) -> (Option<String>, Option<PathBuf>, Option<String>) {
    (
        p.hub().map(str::to_string),
        p.folder().map(Path::to_path_buf),
        hub_secret::newest(home),
    )
}

/// Sync over each road, saying what went wrong once (G-319). `Ok(false)` means
/// a road worked but the hub never answered, so there is no point calling it
/// again in this round.
pub fn sync_roads(p: &mut Profile, roads: &[hub::Road]) -> Result<bool, String> {
    let many = roads.len() > 1;
    let mut worked = 0;
    let mut hub_answers = true;
    for road in roads {
        let heard = || road.stats.as_ref().map(|s| s.snapshot().received);
        // Since this round began: a loop keeps one client across rounds.
        let before = heard();
        match sync_road(p, road, many) {
            Ok(()) => worked += 1,
            Err(m) => {
                eprintln!("kibiina: could not sync with {}: {m}", road.name);
                if before.is_some() && heard() == before {
                    hub_answers = false;
                }
            }
        }
    }
    if worked == 0 {
        Err("nothing was synced. Your records stay on this device".into())
    } else {
        Ok(hub_answers)
    }
}

/// What [`sync_every`] does after each round.
pub type Each<'a> = dyn FnMut(&mut Profile, &[hub::Road]) -> Result<(), String> + 'a;

/// A device that stays on and keeps the shared place fresh. One bad round (a
/// disk unplugged, a hub out of reach) must not stop it, so errors are said and
/// the loop goes on. The roads are made once, so a hub connection and its
/// listing cache last across rounds. `each` runs after every round's sync and
/// ends the loop by failing.
pub fn sync_every(p: &mut Profile, home: &Path, secs: u64, each: &mut Each) -> Result<(), String> {
    let mut roads = hub::roads(p, home)?;
    let mut made_for = road_settings(p, home);
    println!("Syncing every {secs} seconds. Press Ctrl-C to stop.");
    loop {
        // Other commands run on this home while the loop sleeps: an `add`, an
        // `invite`, a `link`. Look at what they saved before each round
        // (G-271). Without this a record written meanwhile was never sent.
        if let Err(m) = p.catch_up() {
            eprintln!("kibiina: could not read what other commands saved: {m}");
        }
        let now = road_settings(p, home);
        if now != made_for {
            match hub::roads(p, home) {
                Ok(r) => {
                    // A new secret alone has already been said.
                    if (&now.0, &now.1) != (&made_for.0, &made_for.1) {
                        println!("The hub or folder changed. Using the new one.");
                    }
                    roads = r;
                    made_for = now;
                }
                Err(m) => eprintln!("kibiina: the new hub or folder is not usable yet: {m}"),
            }
        }
        match sync_roads(p, &roads) {
            Ok(heard) => after_sync(p, home, &roads, heard),
            Err(m) => eprintln!("kibiina: this round failed, trying again later: {m}"),
        }
        each(p, &roads)?;
        // Ctrl-C ends the loop between rounds, so count as we go.
        usage::save(home);
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }
}
