//! What a person, or a program such as HQ, is told about the copies of a
//! circle (ADR-0075). Being in a circle must never read as being backed up.

use std::path::{Path, PathBuf};
use std::process::Command;

fn kibiina(home: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .args(["--home", home])
        .env("KIBIINA_HINTS", "0")
        .output()
        .expect("the kibiina binary runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn status(home: &str, probe: bool) -> String {
    let args: &[&str] = if probe {
        &["status", "--json", "--probe"]
    } else {
        &["status", "--json"]
    };
    let (code, out, err) = kibiina(home, args);
    assert_eq!(code, Some(0), "{err}");
    out
}

/// Every sealed file below `dir`, the largest first.
fn sealed_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.metadata().unwrap().len()));
    out
}

#[test]
fn status_and_check_copy_never_claim_more_than_they_know() {
    let base = std::env::temp_dir().join(format!("kibiina-copies-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, drive, folder) = (p("a"), p("drive"), p("drive/shared"));

    // A computer that never ran Kibiina has no copies to speak of.
    assert!(!status(&p("never"), true).contains("copies"));

    // In a circle with nowhere to send: no copy, and the list says so.
    let (code, _, err) = kibiina(&home, &["init", "farm"]);
    assert_eq!(code, Some(0), "{err}");
    let out = status(&home, true);
    assert!(out.contains(r#""road":"none""#), "{out}");
    assert!(out.contains(r#""copies":[]"#), "{out}");
    let (code, _, err) = kibiina(&home, &["check-copy"]);
    assert_ne!(code, Some(0));
    assert!(err.contains("no shared folder"), "{err}");

    // A folder and a file kept, then sent.
    let work = p("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(Path::new(&work).join("herd.txt"), "cows: 12\n".repeat(500)).unwrap();
    let (code, _, err) = kibiina(&home, &["keep", &work]);
    assert_eq!(code, Some(0), "{err}");
    let (code, _, err) = kibiina(&home, &["sync", "--folder", &folder]);
    assert_eq!(code, Some(0), "{err}");

    let out = status(&home, false);
    assert!(out.contains(r#""route":"folder""#), "{out}");
    assert!(out.contains(r#""unsent_records":0"#), "{out}");
    assert!(out.contains(r#""sent_ms":"#), "{out}");
    // Nothing was read back yet, and nothing was asked now.
    assert!(!out.contains("check_ok"), "{out}");
    assert!(!out.contains("reach"), "{out}");
    let out = status(&home, true);
    assert!(out.contains(r#""reach":"ok""#), "{out}");
    assert!(out.contains(r#""waiting_pieces":0"#), "{out}");

    let (code, out, err) = kibiina(&home, &["check-copy"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.contains("This copy can rebuild"), "{out}");
    let out = status(&home, false);
    assert!(out.contains(r#""check_ok":true"#), "{out}");
    assert!(out.contains(r#""check_current":true"#), "{out}");

    // Something written since: the old check no longer speaks for it.
    kibiina(&home, &["add", "farm.note", "bought feed"]);
    let out = status(&home, false);
    assert!(out.contains(r#""check_current":false"#), "{out}");
    assert!(out.contains(r#""unsent_records":1"#), "{out}");

    // The drive is unplugged: configured, and said to be out of reach.
    std::fs::rename(&drive, p("unplugged")).unwrap();
    let out = status(&home, true);
    assert!(out.contains(r#""route":"folder""#), "{out}");
    assert!(out.contains(r#""reach":"unreachable""#), "{out}");
    let (code, out, err) = kibiina(&home, &["sync"]);
    assert_ne!(code, Some(0), "{out}");
    assert!(err.contains("Nothing was sent"), "{err}");
    // A script that names the folder every time is told the same.
    let (code, out, err) = kibiina(&home, &["sync", "--folder", &folder]);
    assert_ne!(code, Some(0), "{out}");
    assert!(err.contains("Nothing was sent"), "{err}");
    let (code, out, _) = kibiina(&home, &["check-copy"]);
    assert_ne!(code, Some(0));
    assert!(out.contains("Could not look"), "{out}");
    assert!(!Path::new(&drive).exists(), "the folder was made again");

    // Plugged in again, then one file in it goes bad.
    std::fs::rename(p("unplugged"), &drive).unwrap();
    let (code, _, err) = kibiina(&home, &["sync"]);
    assert_eq!(code, Some(0), "{err}");
    let largest = sealed_files(Path::new(&folder)).remove(0);
    std::fs::write(largest, b"not what was sent").unwrap();
    let (code, out, _) = kibiina(&home, &["check-copy"]);
    assert_ne!(code, Some(0), "{out}");
    assert!(out.contains("cannot rebuild everything"), "{out}");
    let out = status(&home, false);
    assert!(out.contains(r#""check_ok":false"#), "{out}");

    let (code, _, err) = kibiina(&home, &["status", "--probe"]);
    assert_ne!(code, Some(0));
    assert!(err.contains("--probe works with status --json"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}
