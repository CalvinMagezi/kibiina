//! What this program is, and who may replace it (ADR-0057).
//!
//! The app's builds travel as signed releases, one app name for each kind of
//! device. Which key may sign them is built into the program: it is read from
//! `release/publisher.pin` when the program is compiled, never typed, sent over
//! the network or read from the disk at run time.

use kibiina_node::app::parse_fingerprint;

/// The kinds of device we build the app for, as the contract names them.
pub const KINDS: &[&str] = &[
    "android",
    "windows_x86_64",
    "macos_apple_chip",
    "macos_intel",
];

/// The release name of the build for one kind of device.
pub fn release_name(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "android" => "kibiina-android",
        "windows_x86_64" => "kibiina-windows-x86-64",
        "macos_apple_chip" => "kibiina-macos-apple-chip",
        "macos_intel" => "kibiina-macos-intel",
        _ => return None,
    })
}

/// Whether a release name is one of our own builds.
pub fn is_own_release(name: &str) -> bool {
    KINDS.iter().any(|k| release_name(k) == Some(name))
}

/// The line of a pin file that is not a note.
fn pin_line(text: &str) -> Option<[u8; 32]> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))?;
    parse_fingerprint(line).ok()
}

/// The publisher this program was built to trust, if it was built with one.
pub fn built_in_pin() -> Option<[u8; 32]> {
    // A lab build may be made with a throwaway key without editing the file.
    // Only the compiler reads this: nothing at run time can change the pin.
    if let Some(text) = option_env!("KIBIINA_PUBLISHER_PIN") {
        return pin_line(text);
    }
    pin_line(include_str!("../../../release/publisher.pin"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_node::app::show_fingerprint;

    #[test]
    fn the_pin_file_reads_as_a_fingerprint_or_as_nothing() {
        let fp = [7u8; 32];
        let text = format!("# a note\n\n  {}  \n", show_fingerprint(&fp));
        assert_eq!(pin_line(&text), Some(fp));
        assert_eq!(pin_line("# only notes\n"), None);
        assert_eq!(pin_line("not a fingerprint"), None);
    }

    #[test]
    fn a_pin_file_with_a_line_must_hold_a_fingerprint() {
        // A typing slip would silently turn updates off for every new build.
        let text = include_str!("../../../release/publisher.pin");
        if text
            .lines()
            .any(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            assert!(
                pin_line(text).is_some(),
                "release/publisher.pin does not read"
            );
        }
    }

    #[test]
    fn every_kind_has_a_release_name_a_release_accepts() {
        for k in KINDS {
            let name = release_name(k).unwrap();
            assert!(name.len() <= 48 && !name.contains("--") && !name.ends_with('-'));
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
            assert!(is_own_release(name));
        }
        assert!(!is_own_release("dairy"));
    }
}
