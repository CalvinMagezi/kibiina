//! Putting a new build of the app in place, and going back when it does not
//! start (ADR-0057). The engine has already checked the files against the
//! publisher; nothing here decides whether to trust them.
//!
//! What is replaced is one thing: on a Mac the `Kibiina.app` folder, elsewhere
//! the program file. The new one is copied beside it and asked to check itself
//! before anything changes. The swap is two renames. The old build stays beside
//! the new one, and the process that did the swap watches the new one start and
//! puts the old one back if it does not.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use kibiina_engine::json::Json;
use kibiina_engine::serve::Options;

use crate::engine::Engine;

/// How long a new build has to check itself.
const CHECK: Duration = Duration::from_secs(60);
/// How long a new build has to say it is alive, and then that it works.
pub const ALIVE: Duration = Duration::from_secs(60);
pub const WORKS: Duration = Duration::from_secs(120);
/// A build on trial that was started this often without working is undone.
const TRIES: u64 = 3;
/// The line a build prints when it has checked itself.
const CHECKED: &str = "kibiina-app self-check ok";

/// What an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The folder or file that is renamed.
    live: PathBuf,
    /// The program inside it. Empty when `live` is the program.
    inner: PathBuf,
}

impl Target {
    /// What replacing the program at `exe` means.
    pub fn of(exe: &Path) -> Self {
        // .../Name.app/Contents/MacOS/program
        let bundle = exe.ancestors().nth(3).filter(|a| {
            a.extension().is_some_and(|x| x == "app")
                && exe
                    .strip_prefix(a)
                    .is_ok_and(|r| r.starts_with("Contents/MacOS"))
        });
        match bundle {
            Some(b) => Self {
                live: b.to_path_buf(),
                inner: exe
                    .strip_prefix(b)
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
            },
            None => Self {
                live: exe.to_path_buf(),
                inner: PathBuf::new(),
            },
        }
    }

    /// A name beside the live one that no one opens by hand: hidden, and with
    /// the same ending so the system still runs it.
    fn beside(&self, tag: &str) -> PathBuf {
        let stem = self.live.file_stem().unwrap_or_default().to_string_lossy();
        let mut name = format!(".{stem}.{tag}");
        if let Some(ext) = self.live.extension() {
            name.push('.');
            name.push_str(&ext.to_string_lossy());
        }
        self.live.with_file_name(name)
    }

    pub fn staged(&self) -> PathBuf {
        self.beside("new")
    }

    pub fn previous(&self) -> PathBuf {
        self.beside("previous")
    }

    pub fn failed(&self) -> PathBuf {
        self.beside("failed")
    }

    pub fn live(&self) -> &Path {
        &self.live
    }

    /// The program inside `root`, which is the live one or one beside it.
    pub fn program(&self, root: &Path) -> PathBuf {
        if self.inner.as_os_str().is_empty() {
            root.to_path_buf()
        } else {
            root.join(&self.inner)
        }
    }

    /// Whether this folder can be written: an app left in a disk image, or in a
    /// folder only an administrator may change, cannot replace itself.
    pub fn can_replace(&self) -> bool {
        let Some(dir) = self.live.parent() else {
            return false;
        };
        let probe = dir.join(".kibiina-write-test");
        let ok = fs::write(&probe, b"").is_ok();
        let _ = fs::remove_file(&probe);
        ok
    }
}

fn remove(path: &Path) -> io::Result<()> {
    let r = match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) => Err(e),
    };
    match r {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_dir() {
        fs::create_dir_all(to)?;
        for item in fs::read_dir(from)? {
            let item = item?;
            copy_all(&item.path(), &to.join(item.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

/// Copy the checked files in `folder` beside the live build. `entry` is the
/// release's first file as the publisher named it: `Name.app/Contents/MacOS/x`
/// for a Mac, one file name elsewhere.
pub fn stage(target: &Target, folder: &Path, entry: &str) -> io::Result<()> {
    let parts: Vec<&str> = entry.split('/').collect();
    let plain = Path::new(entry)
        .components()
        .all(|c| matches!(c, Component::Normal(_)));
    let fits = if target.inner.as_os_str().is_empty() {
        parts.len() == 1
    } else {
        parts.len() > 1
            && parts[0].ends_with(".app")
            && Path::new(&parts[1..].join("/")) == target.inner
    };
    if !plain || !fits {
        return Err(invalid("this update is not for this kind of install"));
    }
    let staged = target.staged();
    remove(&staged)?;
    copy_all(&folder.join(parts[0]), &staged)?;
    let program = target.program(&staged);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    }
    if !program.is_file() {
        return Err(invalid("the update holds no program"));
    }
    Ok(())
}

/// Why a staged build was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckFailed {
    /// It could not be asked: the system would not start it, or it took too
    /// long. A virus scanner or a slow computer can do both, so the version is
    /// offered again.
    NotAsked(String),
    /// It ran and is not fit. The version is put aside.
    Unfit(String),
}

/// Ask the staged build whether it runs here and is the build it claims.
pub fn check_staged(target: &Target, build: u64) -> Result<(), CheckFailed> {
    check_program(&target.program(&target.staged()), build, CHECK)
}

/// Start `command`, waiting out a file that is still busy from being written.
fn spawn(command: &mut Command) -> io::Result<Child> {
    for _ in 0..20 {
        match command.spawn() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy => {
                thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
    command.spawn()
}

fn check_program(program: &Path, build: u64, limit: Duration) -> Result<(), CheckFailed> {
    let mut command = Command::new(program);
    command
        .arg("--self-check")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = spawn(&mut command)
        .map_err(|e| CheckFailed::NotAsked(format!("the new build does not start: {e}")))?;
    let out = child.stdout.take();
    let reader = thread::spawn(move || {
        let mut said = String::new();
        if let Some(o) = out {
            let _ = o.take(4096).read_to_string(&mut said);
        }
        said
    });
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CheckFailed::NotAsked("the new build did not answer".into()));
            }
        }
    };
    let said = reader.join().unwrap_or_default();
    let want = format!("{CHECKED} build={build}");
    if !status.success() || !said.lines().any(|l| l.trim() == want) {
        return Err(CheckFailed::Unfit(format!(
            "the new build failed its own check: {}",
            said.trim()
        )));
    }
    Ok(())
}

/// What a build does when asked to check itself: start the engine on an empty
/// folder and hear it answer. Returns the line to print.
pub fn self_check(build: u64) -> Result<String, String> {
    let home = std::env::temp_dir().join(format!("kibiina-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
    let mut engine = Engine::start(Options::new(&home, "self-check"), move |line| {
        let _ = tx.send(line);
    })
    .map_err(|e| e.to_string())?;
    engine.send(r#"{"v":1,"id":1,"cmd":"engine.hello","params":{"protocol":1}}"#);
    let end = Instant::now() + Duration::from_secs(30);
    let heard = loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(Some(line)) => {
                let v = Json::parse(&line).map_err(|e| e.to_string())?;
                if v.get("re").and_then(Json::as_int) == Some(1) {
                    break v.get("ok").and_then(Json::as_bool) == Some(true);
                }
            }
            _ => break false,
        }
    };
    engine.stop();
    let _ = fs::remove_dir_all(&home);
    if heard {
        Ok(format!("{CHECKED} build={build}"))
    } else {
        Err("the engine did not answer".into())
    }
}

/// Make the staged build the live one, keeping the one it replaces beside it.
pub fn swap(target: &Target) -> io::Result<()> {
    let previous = target.previous();
    remove(&previous)?;
    // Renaming a running program is allowed on every system we build for.
    fs::rename(&target.live, &previous)?;
    if let Err(e) = fs::rename(target.staged(), &target.live) {
        fs::rename(&previous, &target.live)?;
        return Err(e);
    }
    Ok(())
}

/// Put the build from before back in place. The one that failed is moved aside
/// and removed when the system lets it go.
pub fn swap_back(target: &Target) -> io::Result<()> {
    let previous = target.previous();
    if fs::symlink_metadata(&previous).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "there is no build to go back to",
        ));
    }
    let failed = target.failed();
    let _ = remove(&failed);
    fs::rename(&target.live, &failed)?;
    if let Err(e) = fs::rename(&previous, &target.live) {
        fs::rename(&failed, &target.live)?;
        return Err(e);
    }
    let _ = remove(&failed);
    Ok(())
}

/// Clear away what an update left, once nothing needs it.
pub fn tidy(target: &Target) {
    let _ = remove(&target.staged());
    let _ = remove(&target.failed());
}

/// Where an update stands, kept across processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Swapped in, not yet started.
    Trial,
    /// The new build runs and reached its own code.
    Alive,
    /// It works.
    Works,
    /// It did not, and the build before is back.
    Failed,
    /// The person went back to the build before.
    Chosen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    pub version: u64,
    pub stage: Stage,
    pub tries: u64,
}

impl Marker {
    pub fn read(path: &Path) -> Option<Self> {
        let v = Json::parse(&fs::read_to_string(path).ok()?).ok()?;
        let num = |k: &str| {
            v.get(k)
                .and_then(Json::as_int)
                .and_then(|n| u64::try_from(n).ok())
        };
        let stage = match v.get("stage").and_then(Json::as_str)? {
            "trial" => Stage::Trial,
            "alive" => Stage::Alive,
            "works" => Stage::Works,
            "failed" => Stage::Failed,
            "chosen" => Stage::Chosen,
            _ => return None,
        };
        Some(Self {
            version: num("version")?,
            stage,
            tries: num("tries").unwrap_or(0),
        })
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        let stage = match self.stage {
            Stage::Trial => "trial",
            Stage::Alive => "alive",
            Stage::Works => "works",
            Stage::Failed => "failed",
            Stage::Chosen => "chosen",
        };
        let int = |n: u64| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let v = Json::obj([
            ("version", int(self.version)),
            ("stage", Json::str(stage)),
            ("tries", int(self.tries)),
        ]);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, v.to_string())?;
        kibiina_sync::place::replace(&tmp, path)
    }
}

/// What a starting process does about an update in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnStart {
    Nothing,
    /// This is the new build on trial: say when it works.
    Prove,
    /// This is the new build and it never got to work: go back.
    GiveUp,
    /// This is the build from before, back in place: tell the engine.
    Report(u64),
    /// The same, because the person chose to go back.
    Left(u64),
}

/// Read the marker as a process of `build` starts, and count the start.
pub fn on_start(path: &Path, build: u64) -> OnStart {
    let Some(mut m) = Marker::read(path) else {
        return OnStart::Nothing;
    };
    if m.stage == Stage::Failed {
        return OnStart::Report(m.version);
    }
    if m.stage == Stage::Chosen {
        return OnStart::Left(m.version);
    }
    if m.version != build {
        // The build from before started while a trial was still written: the
        // swap never happened or was undone by hand.
        let _ = fs::remove_file(path);
        return OnStart::Nothing;
    }
    if m.stage == Stage::Works {
        let _ = fs::remove_file(path);
        return OnStart::Nothing;
    }
    m.tries += 1;
    m.stage = Stage::Alive;
    let _ = m.write(path);
    if m.tries >= TRIES {
        OnStart::GiveUp
    } else {
        OnStart::Prove
    }
}

/// The new build says it works.
pub fn works(path: &Path, build: u64) {
    if let Some(mut m) = Marker::read(path)
        && m.version == build
        && m.stage != Stage::Failed
    {
        m.stage = Stage::Works;
        let _ = m.write(path);
    }
}

/// Watch a new build start. It has failed when it ends before saying it works,
/// or never says it is alive. A build that is alive and still running after the
/// whole wait is left alone: it may be waiting for the person, as when macOS
/// asks before opening the keychain.
pub fn watch(child: &mut Child, path: &Path, alive: Duration, works: Duration) -> bool {
    let start = Instant::now();
    loop {
        let stage = Marker::read(path).map(|m| m.stage);
        if stage == Some(Stage::Works) {
            return true;
        }
        let ended = !matches!(child.try_wait(), Ok(None));
        if ended || stage == Some(Stage::Failed) {
            return false;
        }
        let spent = start.elapsed();
        if spent >= works {
            return stage == Some(Stage::Alive);
        }
        if spent >= alive && stage != Some(Stage::Alive) {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// How far an install got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Nothing changed and the app carries on: this install cannot be replaced.
    Refused(String),
    /// Nothing changed and the app carries on: the new build is bad.
    Broken(String),
    /// The new build runs. This process should end.
    Updated,
    /// The build from before was started again. This process should end.
    WentBack,
}

/// What one install needs.
pub struct Install<'a> {
    pub target: &'a Target,
    /// Where the engine wrote the checked files.
    pub folder: &'a Path,
    /// The release's program, as the publisher named it.
    pub entry: &'a str,
    pub version: u64,
    pub marker: &'a Path,
    /// Passed to the build that is started.
    pub args: &'a [String],
    pub alive: Duration,
    pub works: Duration,
}

/// Stage, check, swap, start and watch. `close` is called just before the swap:
/// it must let go of everything the new build needs (the engine, the lock).
/// After it returns, the caller ends whatever this says.
pub fn apply(i: &Install, close: impl FnOnce()) -> Applied {
    let t = i.target;
    if !t.can_replace() {
        return Applied::Refused("the folder of the app cannot be written".into());
    }
    if let Err(e) = stage(t, i.folder, i.entry) {
        tidy(t);
        return Applied::Refused(e.to_string());
    }
    match check_staged(t, i.version) {
        Ok(()) => {}
        Err(CheckFailed::NotAsked(why)) => {
            tidy(t);
            return Applied::Refused(why);
        }
        Err(CheckFailed::Unfit(why)) => {
            tidy(t);
            return Applied::Broken(why);
        }
    }
    close();
    let start = || {
        let mut command = Command::new(t.program(t.live()));
        command.args(i.args).stdin(Stdio::null());
        spawn(&mut command)
    };
    let trial = Marker {
        version: i.version,
        stage: Stage::Trial,
        tries: 0,
    };
    if let Err(e) = trial.write(i.marker).and_then(|()| swap(t)) {
        eprintln!("kibiina-app: could not put the update in place: {e}");
        let _ = fs::remove_file(i.marker);
        let _ = start();
        return Applied::WentBack;
    }
    let ran = match start() {
        Ok(mut child) => {
            let ok = watch(&mut child, i.marker, i.alive, i.works);
            if !ok {
                let _ = child.kill();
                let _ = child.wait();
            }
            ok
        }
        Err(e) => {
            eprintln!("kibiina-app: the new build does not start: {e}");
            false
        }
    };
    if ran {
        return Applied::Updated;
    }
    go_back(t, i.marker, i.version);
    let _ = start();
    Applied::WentBack
}

/// Put the build from before back and leave word of why.
pub fn go_back(target: &Target, marker: &Path, version: u64) {
    if let Err(e) = swap_back(target) {
        eprintln!("kibiina-app: could not put the old build back: {e}");
        return;
    }
    let failed = Marker {
        version,
        stage: Stage::Failed,
        tries: 0,
    };
    if let Err(e) = failed.write(marker) {
        eprintln!("kibiina-app: could not note the failed update: {e}");
    }
}

/// The person chose to go back from the running build, `version`, to the one
/// kept beside it.
pub fn leave(target: &Target, marker: &Path, version: u64) -> io::Result<()> {
    swap_back(target)?;
    Marker {
        version,
        stage: Stage::Chosen,
        tries: 0,
    }
    .write(marker)
}

/// Whether a build from before is kept and can be put back.
pub fn can_leave(target: &Target) -> bool {
    fs::symlink_metadata(target.previous()).is_ok() && target.can_replace()
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
