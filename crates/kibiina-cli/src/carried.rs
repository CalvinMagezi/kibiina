//! `kibiina restore --file`: come back from a carried `.circle` file and the
//! eight words, with no server and no shared folder (ADR-0065).

use std::io::{IsTerminal, Write};
use std::path::Path;

use kibiina_node::Profile;

use crate::{Args, friendly, read_words, when};

/// Two devices brought back apart cannot see each other, and if both sign with
/// the words the words stop working (G-841). So it is said before anything.
const ONE_AT_A_TIME: &str = "Bring back one device at a time from a file. If another device was already brought back with these words, stop, and use a file made on that one.";

pub fn restore(p: &mut Profile, a: &Args, file: &Path) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|x| format!("cannot read {}: {x}", file.display()))?;
    let words = read_words(a.show)?;
    eprintln!("{ONE_AT_A_TIME}");
    // A script that pipes the words in cannot be asked: it has read the line above.
    if std::io::stdin().is_terminal() && !a.yes && !confirmed()? {
        return Err("nothing was changed".into());
    }
    let (r, newer) = p
        .restore_from_bundle(&words, &bytes)
        .map_err(|e| friendly::plain(&e))?;
    println!("Got it back: {} entries.", r.entries);
    if let Some(ms) = r.newest_ms {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        println!(
            "The newest record is from {}. If you wrote something more recent, a device that still has it can send it.",
            when(Some(ms), now)
        );
    }
    match replace(file, &newer) {
        Ok(()) => println!(
            "{} now has this device in it. Keep this copy and delete older ones.",
            file.display()
        ),
        Err(x) => println!(
            "The file could not be updated ({x}). Make a new one now, and use only that one later: kibiina export <file>"
        ),
    }
    println!("A .circle file holds records. Pictures and kept files come with a later sync.");
    friendly::next(&[
        "kibiina list    (see your records)",
        "kibiina setup   (on a second device, so there are two copies again)",
    ]);
    Ok(())
}

fn confirmed() -> Result<bool, String> {
    eprint!("Go on? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Write beside the file and rename, so a stop part way leaves the old file.
fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut part = file.as_os_str().to_owned();
    part.push(".part");
    let part = Path::new(&part);
    let mut f = std::fs::File::create(part)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    // Windows will not move a file that is still held.
    drop(f);
    kibiina_sync::place::replace(part, file)
}
