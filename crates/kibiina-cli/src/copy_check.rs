//! `kibiina check-copy`: read each shared place back and say whether it alone
//! can rebuild what this device keeps (ADR-0075). It changes nothing there.

use std::path::Path;

use kibiina_node::Profile;
use kibiina_node::evidence::CopyCheck;
use kibiina_node::keep::Needed;

use crate::{clean, fetch, friendly, hub, machine};

fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What one place holds, in plain words.
fn lines(found: &CopyCheck) -> Vec<String> {
    let mut out = vec![if found.records_missing == 0 {
        format!("{}, all there.", count(found.records, "record", "records"))
    } else {
        format!(
            "{} of {} not there.",
            found.records_missing,
            count(found.records, "record is", "records are")
        )
    }];
    out.push(format!(
        "Looked for {}, {} and {} of pictures and app files.",
        count(found.files, "kept file", "kept files"),
        count(found.databases, "database", "databases"),
        count(found.other_pieces, "piece", "pieces"),
    ));
    for what in &found.missing {
        out.push(format!("Cannot be rebuilt: {}", clean(what)));
    }
    let more = found.missing_count.saturating_sub(found.missing.len());
    if more > 0 {
        out.push(format!("And {more} more."));
    }
    out
}

pub fn run(p: &mut Profile, home: &Path, yes: bool) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let roads = hub::roads(p, home)?;
    let mut bad = 0;
    for road in &roads {
        let place = road.store.place();
        let sent = p.place_notes(&place).map_err(e)?.sent_ms.is_some();
        println!("With {}:", road.name);
        if let Err(why) = machine::reach(p, home, road, sent) {
            println!("Could not look: {why}.");
            bad += 1;
            continue;
        }
        if place.starts_with("hub:") {
            let (files, bytes) = p.check_copy_bytes().map_err(e)?;
            if !fetch::agree(&Needed { files, bytes }, yes) {
                println!("Not checked.");
                bad += 1;
                continue;
            }
        }
        match p.check_copy(road.store.as_ref()) {
            Ok(found) => {
                for line in lines(&found) {
                    println!("{line}");
                }
                if found.whole() {
                    println!("This copy can rebuild what this device keeps.");
                } else {
                    println!("This copy cannot rebuild everything yet.");
                    bad += 1;
                }
            }
            Err(x) => {
                println!("Could not look: {}.", friendly::plain(&x));
                bad += 1;
            }
        }
    }
    if bad == 0 {
        Ok(())
    } else {
        Err("a copy could not be shown to be whole. Run `kibiina sync`, then check again. If it still says so, sync to a new empty shared folder from a device that has the file".into())
    }
}
