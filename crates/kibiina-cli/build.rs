//! Puts the source commit into `kibiina --version` (G-191). Every build of 0.0.0 looked the
//! same, so two devices could not tell whether they ran the same code.
//!
//! `KIBIINA_BUILD` wins when set. Otherwise git is asked, and only when the repository it finds
//! is this one (a source copy unpacked inside somebody else's repository says nothing). With no
//! git, the version stays bare. No clock is read, so builds stay reproducible.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=KIBIINA_BUILD");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let root = manifest.join("../..");
    let build = std::env::var("KIBIINA_BUILD")
        .ok()
        .filter(|b| is_plain(b))
        .or_else(|| from_git(&root));
    let suffix = build.map(|b| format!(" ({b})")).unwrap_or_default();
    println!("cargo:rustc-env=KIBIINA_BUILD_SUFFIX={suffix}");
}

fn is_plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        // `status` must not rewrite the index, which is watched below and would rebuild each time.
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn from_git(root: &Path) -> Option<String> {
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?);
    if top.canonicalize().ok()? != root.canonicalize().ok()? {
        return None;
    }
    watch(root);
    let head = git(root, &["rev-parse", "HEAD"])?;
    let short = head.get(..12)?;
    let changed = !git(root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    Some(if changed {
        format!("{short}-changed")
    } else {
        short.to_string()
    })
}

/// Run again after a commit, a checkout or an edit to the source, so the answer does not go stale.
fn watch(root: &Path) {
    let mut names = vec![
        "HEAD".to_string(),
        "index".to_string(),
        "packed-refs".to_string(),
    ];
    if let Some(branch) = git(root, &["symbolic-ref", "-q", "HEAD"]) {
        names.push(branch);
    }
    for name in names {
        // Only paths that exist: cargo reruns every time for a missing one.
        if let Some(path) = git(root, &["rev-parse", "--git-path", &name]) {
            let path = root.join(path);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
    let Ok(crates) = std::fs::read_dir(root.join("crates")) else {
        return;
    };
    for dir in crates.flatten() {
        let src = dir.path().join("src");
        if src.exists() {
            println!("cargo:rerun-if-changed={}", src.display());
        }
    }
}
