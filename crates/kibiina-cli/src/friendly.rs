//! The parts of the command that exist to be kind to a person at a keyboard:
//! error words, next-step lines, and carrying a long code by file.
//!
//! Next-step lines go to stderr, so `kibiina request > code.txt` and
//! `code=$(kibiina invite ...)` still get only the code.

use std::io::Read;
use std::path::{Path, PathBuf};

/// The longest code or file of codes we will read. A post-quantum invite is
/// about 2.5 KB; this leaves a wide margin and stops a wrong file being slurped.
const MAX_CODE_BYTES: u64 = 64 * 1024;

/// A library error in words a person can act on. The library names the plain
/// situations (no folder yet, not in a circle); this adds the command to run.
pub fn plain(e: &kibiina_core::Error) -> String {
    use kibiina_core::Error;
    match e {
        Error::NoFolder => "no shared folder is set on this device yet. Say where it is: kibiina sync --folder <the shared folder>".into(),
        Error::NotInCircle => "this device is not in a circle yet. Run `kibiina setup` and it will ask what you want.".into(),
        Error::AlreadyInCircle => "this device is already in a circle. To change its shared folder run `kibiina sync --folder <folder>`. To use a second circle, give it its own place with --home <folder>.".into(),
        Error::Refused(why) if why.contains("take over its turn") => {
            format!("{why}: kibiina restore --take-over (from 2 minutes after the other one started)")
        }
        Error::Refused(why) if why.contains("another device took over this restore") => {
            format!("{why}: kibiina restore --home <a new folder>")
        }
        // A code or file that does not decode: the reason, without the label.
        Error::BadEncoding(why) => (*why).to_string(),
        other => other.to_string(),
    }
}

/// Say what to do next, in order. Goes to stderr.
///
/// Only when a person is looking: stderr is a terminal, or `KIBIINA_HINTS=1`.
/// A script that joins stderr to stdout (`2>&1`) and reads the last line for a
/// code must still get the code.
pub fn next(steps: &[&str]) {
    use std::io::IsTerminal;
    if steps.is_empty() {
        return;
    }
    if !std::io::stderr().is_terminal() && std::env::var_os("KIBIINA_HINTS").is_none() {
        return;
    }
    eprintln!();
    eprintln!("Next:");
    for s in steps {
        eprintln!("  {s}");
    }
}

/// A code as it arrives is often wrapped, quoted, capitalised by a phone or
/// carrying invisible marks. Take out all of that (the rules are in the library,
/// so the browser reads codes the same way).
pub fn clean_code(raw: &str) -> String {
    kibiina_node::code::clean_pasted(raw)
}

/// Does this word start like one of our codes, whatever its capitals?
pub fn looks_like_code(word: &str) -> bool {
    word.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("kib"))
}

/// Where a code argument really comes from.
///
/// - `-` reads standard input.
/// - `@name` reads the file `name`.
/// - A bare argument that is the name of a file that exists reads that file.
/// - Anything else is the code itself. Several arguments are joined, so a code
///   pasted without quotes and split on spaces still works.
pub fn read_code(args: &[String]) -> Result<String, String> {
    let first = args.first().ok_or("missing the code; try `kibiina help`")?;
    let raw = if first == "-" {
        read_capped(std::io::stdin().lock())?
    } else if let Some(path) = first.strip_prefix('@') {
        read_file(Path::new(path))?
    } else if !looks_like_code(first) && Path::new(first).is_file() {
        read_file(Path::new(first))?
    } else {
        args.join("")
    };
    let code = clean_code(&raw);
    if code.is_empty() {
        return Err("the code is empty".into());
    }
    Ok(code)
}

fn read_file(path: &Path) -> Result<String, String> {
    let f = std::fs::File::open(path)
        .map_err(|e| format!("could not read the file {}: {e}", path.display()))?;
    read_capped(f).map_err(|e| format!("{e} (file {})", path.display()))
}

fn read_capped(r: impl Read) -> Result<String, String> {
    let mut buf = Vec::new();
    r.take(MAX_CODE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_CODE_BYTES {
        return Err("that is far too big to be a code".into());
    }
    kibiina_node::code::text_of_file(&buf).map_err(str::to_string)
}

/// Catch the commonest mix-up before the library gives an unhelpful answer.
pub fn expect_kind(code: &str, want: &str) -> Result<(), String> {
    let (want_tag, other_tag, other_name, a_want) = match want {
        "request" => ("kib1-req-", "kib1-inv-", "an invite", "a request"),
        _ => ("kib1-inv-", "kib1-req-", "a request", "an invite"),
    };
    if code.starts_with(want_tag) {
        return Ok(());
    }
    if code.starts_with(other_tag) {
        return Err(format!(
            "that is {other_name} code, not {a_want} code. You may have the two the wrong way round."
        ));
    }
    if code.starts_with("kib") {
        return Err(format!(
            "that does not look like a whole {want} code. It may have been cut short when it was pasted: send it as a file instead."
        ));
    }
    Err(format!(
        "that is not a {want} code. It starts with `{want_tag}`."
    ))
}

/// Write a code to a file only its owner can read, and never through a link.
pub fn write_code_file(path: &Path, code: &str) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_file() {
            return Err(format!(
                "{} exists and is not a plain file; choose another name",
                path.display()
            ));
        }
    }
    write_private(path, format!("{code}\n").as_bytes())
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// A file the person asked for, somewhere of their choosing: closed to other
/// people where the drive can.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    kibiina_sync::private::create_carried(path)?.write_all(bytes)
}

/// Make the profile folder before the library does, so it is closed to other
/// people on the machine from the first moment.
pub fn make_home_private(home: &Path) -> Result<(), String> {
    kibiina_sync::private::make_dir(home)
        .map_err(|e| format!("could not make {}: {e}", home.display()))
}

/// A name for this machine, for the label a device gives when it asks to join.
pub fn machine_name() -> String {
    for var in ["KIBIINA_LABEL", "HOSTNAME", "HOST", "COMPUTERNAME"] {
        if let Some(v) = std::env::var_os(var) {
            let s = v.to_string_lossy().trim().to_string();
            if !s.is_empty() {
                return short_label(&s);
            }
        }
    }
    if let Ok(out) = std::process::Command::new("hostname").output() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() && !s.is_empty() {
            return short_label(&s);
        }
    }
    "this device".into()
}

fn short_label(s: &str) -> String {
    // Hostnames often carry a domain, as in "name.example.net".
    let first = s.split('.').next().unwrap_or(s);
    first.chars().take(24).collect()
}

/// This person's own folder. Windows names it `USERPROFILE`, and a shell that
/// also sets `HOME` there may point it somewhere else.
pub fn user_home() -> Option<PathBuf> {
    let windows = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        None
    };
    windows
        .or_else(|| std::env::var_os("HOME"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Where this device keeps its files when `--home` and `KIBIINA_HOME` say
/// nothing. On Windows that is the folder for a program's own data on this
/// machine, which only this account can read and which is not copied to other
/// machines with a roaming profile.
pub fn default_home() -> Option<PathBuf> {
    let local = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty())
    } else {
        None
    };
    match local {
        Some(d) => Some(PathBuf::from(d).join("kibiina")),
        None => user_home().map(|h| h.join(".kibiina")),
    }
}

/// `~` and a bare `~/x` mean this person's home folder.
pub fn expand_tilde(p: &str) -> PathBuf {
    let rest = p
        .strip_prefix("~/")
        .or_else(|| cfg!(windows).then(|| p.strip_prefix("~\\")).flatten());
    match (p == "~", rest, user_home()) {
        (true, _, Some(h)) => h,
        (false, Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(p),
    }
}

/// A short number that changes every second, for file names that must not collide.
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}")
}

/// A long first sync checks every record, tens of seconds on a small computer.
/// Say how far it has got, so it does not look stuck (G-092). Short ones are
/// quiet.
pub fn say_how_far(p: &mut kibiina_node::Profile) {
    let mut last = std::time::Instant::now();
    p.on_progress(move |done, total| {
        if total > kibiina_sync::STEP
            && (done == total || last.elapsed() >= std::time::Duration::from_secs(2))
        {
            eprintln!("kibiina: checked {done} of {total} records.");
            last = std::time::Instant::now();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_code_is_made_whole() {
        assert_eq!(clean_code("kib1-req-ab\n  cd-ef \r\n"), "kib1-req-abcd-ef");
        assert_eq!(clean_code("<kib1-req-ab>"), "kib1-req-ab");
    }

    /// G-220 and G-221: a code file saved by a Windows tool, and a file far too
    /// big to be a code.
    #[test]
    fn a_utf16_code_file_reads_and_a_huge_file_is_refused() {
        let dir = std::env::temp_dir().join(format!("kib-code-utf16-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ps = dir.join("request.txt");
        let bytes: Vec<u8> = [0xFFu8, 0xFE]
            .into_iter()
            .chain(
                "Kib1-req-ab\r\ncd\r\n"
                    .encode_utf16()
                    .flat_map(|u| u.to_le_bytes()),
            )
            .collect();
        std::fs::write(&ps, bytes).unwrap();
        assert_eq!(
            read_code(&[format!("@{}", ps.display())]).unwrap(),
            "kib1-req-abcd"
        );
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'a'; (MAX_CODE_BYTES + 1) as usize]).unwrap();
        assert!(read_code(&[format!("@{}", big.display())]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(looks_like_code("Kib1-req-x") && !looks_like_code("ki") && !looks_like_code("é"));
    }

    #[test]
    fn a_code_split_on_spaces_is_joined() {
        let args = vec!["kib1-req-ab".to_string(), "cd".to_string()];
        assert_eq!(read_code(&args).unwrap(), "kib1-req-abcd");
    }

    #[test]
    fn a_long_wrapped_code_survives_a_file() {
        // The size and shape of a post-quantum invite, wrapped at 76 columns.
        let code = format!("kib1-inv-{}", "abcde-".repeat(420));
        let wrapped: String = code
            .as_bytes()
            .chunks(76)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("\r\n");
        let path = std::env::temp_dir().join(format!("kib-code-test-{}", std::process::id()));
        std::fs::write(&path, &wrapped).unwrap();
        let got = read_code(&[format!("@{}", path.display())]).unwrap();
        let bare = read_code(&[path.display().to_string()]).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, code);
        assert_eq!(bare, code);
        assert!(code.len() > 2400);
    }

    #[test]
    fn mixed_up_codes_are_named() {
        let e = expect_kind("kib1-inv-xx", "request").unwrap_err();
        assert!(e.contains("an invite code, not a request code"), "{e}");
        let e = expect_kind("kib1-req-xx", "invite").unwrap_err();
        assert!(e.contains("a request code, not an invite code"), "{e}");
        assert!(expect_kind("kib1-req-xx", "request").is_ok());
        assert!(expect_kind("hello", "request").is_err());
    }

    #[test]
    fn short_labels_drop_the_domain() {
        assert_eq!(short_label("laptop.example.net"), "laptop");
    }

    #[test]
    fn the_library_words_lose_their_label() {
        let e = kibiina_core::Error::Refused("the circle is full");
        assert_eq!(plain(&e), "the circle is full");
        let e = kibiina_core::Error::NoFolder;
        assert!(plain(&e).contains("kibiina sync --folder"));
    }
}
