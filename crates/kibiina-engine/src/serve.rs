//! The engine as a process: one request a line in, replies and events out
//! (`docs/app/ENGINE_CONTRACT.md`, ADR-0051).
//!
//! Three threads. The one that reads keeps answering `engine.cancel`. A front
//! worker answers what is quick. A back worker does what can take long, and
//! syncs by itself when nothing is asked of it. Each worker opens the home for
//! itself and catches up before a command, as two commands on one home do.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kibiina_crypto::recovery::Argon;
use kibiina_node::{Profile, keyseal};

use crate::api;
use crate::contract::{self, Failure, PROTOCOL, Request};
use crate::fail;
use crate::home::{self, State};
use crate::json::Json;
use crate::pipe::{Line, read_line};
use crate::schedule::Host;

/// How to run the engine.
pub struct Options {
    pub home: PathBuf,
    pub version: String,
    /// Cheaper key derivation, for tests only.
    pub argon_for_tests: Option<Argon>,
    /// A publisher for tests. A real build trusts only the one it was built with.
    pub update_pin_for_tests: Option<[u8; 32]>,
    /// Where the keeper listens instead of the usual port, for tests only.
    pub keeper_listen_for_tests: Option<String>,
    /// Where pairing listens instead of every network, for tests only.
    pub pair_listen_for_tests: Option<std::net::SocketAddr>,
    /// How long a pairing code lasts instead of ten minutes, for tests only.
    pub code_life_for_tests: Option<Duration>,
}

impl Options {
    pub fn new(home: &Path, version: &str) -> Self {
        Self {
            home: home.to_path_buf(),
            version: version.to_string(),
            argon_for_tests: None,
            update_pin_for_tests: None,
            keeper_listen_for_tests: None,
            pair_listen_for_tests: None,
            code_life_for_tests: None,
        }
    }
}

/// Where lines go. A host that has gone away is not an error worth a panic:
/// the reader sees its end of input next.
type Output = Box<dyn Write + Send>;

pub(crate) struct Shared {
    pub home: PathBuf,
    pub version: String,
    argon: Option<Argon>,
    /// Who may publish updates of the app, built in (ADR-0057).
    pub pin: Option<[u8; 32]>,
    /// What the app said it is, in `engine.hello`.
    pub app: Mutex<Option<App>>,
    out: Mutex<Output>,
    pub state: Mutex<State>,
    pub host: Mutex<Host>,
    /// Held while a worker opens the home: two opening a blank one at once
    /// would both try to make its key and database (G-580).
    opening: Mutex<()>,
    wrap: Mutex<Option<[u8; 32]>>,
    /// Goes up when the home was emptied: every open profile is then stale.
    pub generation: AtomicU64,
    /// Requests that are queued or running: the flag that stops each, and
    /// whether it is one of the long ones.
    running: Mutex<BTreeMap<i64, (Arc<AtomicBool>, bool)>>,
    /// A long command is queued or running.
    busy: AtomicBool,
    /// Stops the background round that is running.
    pub quiet_stop: AtomicBool,
    pub attention: Mutex<std::collections::BTreeSet<&'static str>>,
    /// The last round with a keeper failed.
    pub keeper_down: AtomicBool,
    pub keeper_ok_ms: AtomicU64,
    /// This device keeping for the circle, while it does.
    pub keeper: Mutex<Option<api::keeper::Running>>,
    pub keeper_listen: Option<String>,
    /// Circle apps being served (ADR-0058).
    pub apps: Mutex<BTreeMap<String, api::apps::Open>>,
    /// The front worker, for a circle app's calls. Set once the workers run.
    pub front: Mutex<Option<Sender<Message>>>,
    /// The pairing code being shown, and the join under way (ADR-0053).
    pub pairing: Mutex<Option<Arc<api::pair::Inviting>>>,
    pub joining: Mutex<Option<Arc<api::pair::Joining>>>,
    pub pair_listen: Option<std::net::SocketAddr>,
    pub code_life: Option<Duration>,
}

/// A lock that a panic in another thread does not take away.
pub(crate) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    pub fn say(&self, line: &Json) {
        // Built first and written once: not a write for every piece of it.
        let mut text = line.to_string();
        text.push('\n');
        let mut out = held(&self.out);
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    }

    pub fn event(&self, name: &str, params: Json) {
        self.say(&Json::obj([
            ("v", Json::Int(PROTOCOL)),
            ("event", Json::str(name)),
            ("params", params),
        ]));
    }

    pub fn wrap_key(&self) -> MutexGuard<'_, Option<[u8; 32]>> {
        held(&self.wrap)
    }

    pub fn locked(&self) -> bool {
        held(&self.wrap).is_none() && keyseal::is_sealed(&self.home)
    }

    /// Change what is remembered and write it.
    pub fn update_state(&self, f: impl FnOnce(&mut State)) {
        let mut s = held(&self.state);
        f(&mut s);
        if let Err(e) = s.write(&self.home) {
            eprintln!("kibiina-engine: could not keep the settings: {e}");
        }
    }
}

/// The program the engine works for.
#[derive(Debug, Clone)]
pub(crate) struct App {
    pub kind: String,
    pub build: u64,
}

/// One request on its way to a worker.
struct Job {
    request: Request,
    stop: Arc<AtomicBool>,
    long: bool,
}

pub(crate) enum Message {
    Run(Box<JobBox>),
    /// Something changed: sync soon.
    Nudge,
    /// A circle app's page asked for something (the front worker only).
    Bridge {
        app: String,
        call: String,
        body: Json,
        reply: Sender<(u16, String)>,
    },
    /// Let go of the database and stay away: the other worker is about to
    /// remove its files.
    Release {
        closed: Sender<()>,
        resume: Receiver<()>,
    },
    Stop,
}

/// A job, boxed so that messages stay small.
pub(crate) struct JobBox(Job);

/// Commands that can take long, and run on the back worker.
const LONG: &[&str] = &[
    "circle.create",
    "circle.leave",
    "circle.delete_local",
    "words.test",
    "words.new",
    "restore.start",
    "records.photo",
    "invite.approve",
    "join.start",
    "invite.with_code",
    "join.with_invite",
    "devices.remove",
    "files.keep",
    "files.fetch_plan",
    "files.fetch",
    "files.bring_back",
    "files.tidy_plan",
    "files.tidy",
    "files.sweep_plan",
    "files.sweep",
    "update.download",
    "update.open",
    "update.prepare",
    "keeper.start",
    "keeper.stop",
    "link.set",
    "link.check",
    "sync.now",
    "transfer.export",
    "transfer.import",
    "transfer.readable",
    "doctor.run",
    "apps.install",
    "apps.update",
    "apps.add_file",
];

/// Commands that work while the device key is still locked.
const NO_HOME: &[&str] = &[
    "engine.hello",
    "engine.unlock",
    "engine.cancel",
    "engine.shutdown",
    "words.list",
    "host.state",
    "settings.get",
    "settings.set",
];

/// A worker's view of the engine: its own open profile.
pub(crate) struct Worker {
    pub shared: Arc<Shared>,
    pub nudge: Sender<Message>,
    /// The front worker, known to the back worker only. The front never waits
    /// for the back, so waiting this way round cannot lock up.
    front: Option<Sender<Message>>,
    profile: Option<Profile>,
    /// The stores of the last round, and what they were made from.
    pub roads: Option<(api::sync::RoadKey, Vec<crate::road::Road>)>,
    generation: u64,
    /// Kept between calls of one command pair.
    pub sweep_plan: Option<(String, Option<u64>, Option<u64>)>,
}

impl Worker {
    fn new(shared: Arc<Shared>, nudge: Sender<Message>) -> Self {
        Self {
            shared,
            nudge,
            front: None,
            profile: None,
            roads: None,
            generation: 0,
            sweep_plan: None,
        }
    }

    pub fn home(&self) -> PathBuf {
        self.shared.home.clone()
    }

    /// The open profile, brought up to date with what others wrote. Opening a
    /// blank home makes a device key.
    pub fn profile(&mut self) -> Result<&mut Profile, Failure> {
        let now = self.shared.generation.load(Ordering::SeqCst);
        if now != self.generation {
            self.profile = None;
            self.roads = None;
            self.generation = now;
        }
        if self.profile.is_none() {
            let wrap = *held(&self.shared.wrap);
            let opening = held(&self.shared.opening);
            let mut p = Profile::open_with(&self.shared.home, "this device", wrap.as_ref())
                .map_err(|e| fail::of(&e))?;
            drop(opening);
            if let Some(a) = self.shared.argon {
                p.use_argon_for_tests(a);
            }
            self.profile = Some(p);
        }
        let p = self.profile.as_mut().ok_or(Failure::new("internal"))?;
        p.catch_up().map_err(|e| fail::of(&e))?;
        Ok(p)
    }

    /// Let go of the database, before its files are removed.
    pub fn close(&mut self) {
        self.profile = None;
        self.roads = None;
    }

    /// Have the front worker let go of the database, and stay away until what
    /// this returns is dropped. Windows cannot remove a file that is open
    /// (G-510).
    pub fn hold_front(&self) -> Option<Sender<()>> {
        let front = self.front.as_ref()?;
        let (closed, is_closed) = channel();
        let (resume, resumed) = channel();
        front
            .send(Message::Release {
                closed,
                resume: resumed,
            })
            .ok()?;
        // Fails at once if the front worker has ended: it holds nothing then.
        let _ = is_closed.recv();
        Some(resume)
    }

    /// Whether a circle is here, without making anything on a blank home.
    pub fn has_circle(&mut self) -> Result<bool, Failure> {
        if !self.shared.home.join("state.db").exists() {
            return Ok(false);
        }
        Ok(self.profile()?.circle().is_some())
    }

    fn run(&mut self, job: Job) {
        let Job {
            request,
            stop,
            long,
        } = job;
        let cx = api::Cx {
            id: request.id,
            stop: &stop,
            shared: Arc::clone(&self.shared),
        };
        let result = if stop.load(Ordering::SeqCst) {
            Err(Failure::new("cancelled"))
        } else if !NO_HOME.contains(&request.cmd.as_str()) && self.shared.locked() {
            Err(Failure::new("engine.locked"))
        } else {
            api::run(self, &cx, &request.cmd, &request.params)
        };
        let line = match result {
            Ok(v) => contract::reply(request.id, v),
            // A command that was stopped says so, whatever broke first.
            Err(_) if stop.load(Ordering::SeqCst) => {
                contract::failed(Some(request.id), &Failure::new("cancelled"))
            }
            Err(f) => contract::failed(Some(request.id), &f),
        };
        held(&self.shared.running).remove(&request.id);
        if long {
            self.shared.busy.store(false, Ordering::SeqCst);
        }
        self.shared.say(&line);
    }
}

fn front(mut w: Worker, jobs: &Receiver<Message>) {
    while let Ok(m) = jobs.recv() {
        match m {
            Message::Run(job) => w.run(job.0),
            Message::Nudge => {}
            Message::Bridge {
                app,
                call,
                body,
                reply,
            } => {
                let _ = reply.send(api::apps::bridge(&mut w, &app, &call, &body));
            }
            Message::Release { closed, resume } => {
                w.close();
                let _ = closed.send(());
                // Comes back when the other end is dropped, the files gone.
                let _ = resume.recv();
            }
            Message::Stop => break,
        }
    }
}

/// How soon a round follows a local change.
const SOON: Duration = Duration::from_secs(2);
/// How often a keeper takes in what others left.
const KEEPER_EVERY: Duration = Duration::from_secs(15);

fn back(mut w: Worker, jobs: &Receiver<Message>) {
    let mut quiet = 0u32;
    let mut due = Instant::now() + SOON;
    loop {
        let wait = due.saturating_duration_since(Instant::now());
        match jobs.recv_timeout(wait) {
            Ok(Message::Run(job)) => {
                w.run(job.0);
                due = due.min(Instant::now() + SOON);
            }
            Ok(Message::Nudge) => {
                quiet = 0;
                due = due.min(Instant::now() + SOON);
            }
            // Only ever sent to the front worker.
            Ok(Message::Release { .. } | Message::Bridge { .. }) => {}
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                w.shared.quiet_stop.store(false, Ordering::SeqCst);
                // Before any choice about data: a keeper's own folder costs none.
                api::keeper::tick(&mut w);
                match api::sync::by_itself(&mut w) {
                    api::sync::Outcome::Changed => quiet = 0,
                    api::sync::Outcome::Quiet => quiet = quiet.saturating_add(1),
                }
                let host = *held(&w.shared.host);
                let mut wait = crate::schedule::next_wait(&host, quiet);
                if held(&w.shared.keeper).is_some() {
                    wait = wait.min(KEEPER_EVERY);
                }
                due = Instant::now() + wait;
            }
        }
    }
}

/// Serve requests until `input` ends or `engine.shutdown` comes.
pub fn serve(
    options: Options,
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    let lock = home::lock(&options.home);
    let shared = Arc::new(Shared {
        state: Mutex::new(State::read(&options.home)),
        home: options.home,
        version: options.version,
        argon: options.argon_for_tests,
        pin: options
            .update_pin_for_tests
            .or_else(crate::update::built_in_pin),
        app: Mutex::new(None),
        out: Mutex::new(Box::new(output)),
        host: Mutex::new(Host::default()),
        opening: Mutex::new(()),
        wrap: Mutex::new(None),
        generation: AtomicU64::new(0),
        running: Mutex::new(BTreeMap::new()),
        busy: AtomicBool::new(false),
        quiet_stop: AtomicBool::new(false),
        attention: Mutex::new(Default::default()),
        keeper_down: AtomicBool::new(false),
        keeper_ok_ms: AtomicU64::new(0),
        keeper: Mutex::new(None),
        keeper_listen: options.keeper_listen_for_tests,
        apps: Mutex::new(BTreeMap::new()),
        front: Mutex::new(None),
        pairing: Mutex::new(None),
        joining: Mutex::new(None),
        pair_listen: options.pair_listen_for_tests,
        code_life: options.code_life_for_tests,
    });
    shared.event(
        "engine.ready",
        Json::obj([
            ("protocol", Json::Int(PROTOCOL)),
            ("engine_version", Json::str(shared.version.clone())),
            ("locked", Json::Bool(shared.locked())),
        ]),
    );
    let (front_tx, front_rx) = channel();
    let (back_tx, back_rx) = channel();
    *held(&shared.front) = Some(front_tx.clone());
    let workers = lock.is_ok().then(|| {
        // A profile does not move between threads, so each worker makes its
        // own inside its thread.
        let (a, b) = (Arc::clone(&shared), Arc::clone(&shared));
        let (na, nb) = (back_tx.clone(), back_tx.clone());
        let to_front = front_tx.clone();
        [
            std::thread::spawn(move || front(Worker::new(a, na), &front_rx)),
            std::thread::spawn(move || {
                let mut w = Worker::new(b, nb);
                w.front = Some(to_front);
                back(w, &back_rx);
            }),
        ]
    });
    let mut shutdown = None;
    while let Some(line) = read_line(&mut input)? {
        let parsed = match line {
            Line::Text(t) if t.trim().is_empty() => continue,
            Line::Text(t) => contract::parse_request(&t),
            Line::TooLong => Err((None, Failure::new("request.too_long"))),
            Line::NotText => Err((None, Failure::new("request.bad"))),
        };
        let request = match parsed {
            Ok(r) => r,
            Err((id, f)) => {
                shared.say(&contract::failed(id, &f));
                continue;
            }
        };
        let id = request.id;
        let refuse = |f: Failure| shared.say(&contract::failed(Some(id), &f));
        let Some(command) = contract::command(&request.cmd) else {
            refuse(Failure::new("request.unknown_command"));
            continue;
        };
        if let Err(param) = contract::check(command.params, &request.params, false) {
            refuse(Failure::with(
                "request.bad_params",
                "param",
                Json::Str(param),
            ));
            continue;
        }
        if workers.is_none() {
            refuse(Failure::new("home.in_use"));
            continue;
        }
        match request.cmd.as_str() {
            "engine.cancel" => {
                let target = request.params.get("target").and_then(Json::as_int);
                let found = target
                    .and_then(|t| held(&shared.running).get(&t).cloned())
                    .map(|(flag, _)| flag.store(true, Ordering::SeqCst))
                    .is_some();
                shared.say(&contract::reply(
                    id,
                    Json::obj([("found", Json::Bool(found))]),
                ));
                continue;
            }
            "engine.shutdown" => {
                shutdown = Some(id);
                break;
            }
            _ => {}
        }
        let long = LONG.contains(&request.cmd.as_str());
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut running = held(&shared.running);
            if running.contains_key(&id) {
                drop(running);
                refuse(Failure::new("request.duplicate_id"));
                continue;
            }
            if long && shared.busy.swap(true, Ordering::SeqCst) {
                drop(running);
                refuse(Failure::new("engine.busy"));
                continue;
            }
            running.insert(id, (Arc::clone(&stop), long));
        }
        let job = Message::Run(Box::new(JobBox(Job {
            request,
            stop,
            long,
        })));
        if long {
            // A background round gives way to the person.
            shared.quiet_stop.store(true, Ordering::SeqCst);
            let _ = back_tx.send(job);
        } else {
            let _ = front_tx.send(job);
        }
    }
    // Stop what is long. What is quick still runs: it may be a record a person
    // wrote just before closing the app.
    for (flag, long) in held(&shared.running).values() {
        if *long {
            flag.store(true, Ordering::SeqCst);
        }
    }
    shared.quiet_stop.store(true, Ordering::SeqCst);
    // Circle apps go first: their calls wait on the front worker.
    held(&shared.apps).clear();
    let _ = front_tx.send(Message::Stop);
    let _ = back_tx.send(Message::Stop);
    for w in workers.into_iter().flatten() {
        let _ = w.join();
    }
    api::pair::forget(&shared);
    drop(held(&shared.keeper).take());
    held(&shared.apps).clear();
    if let Some(id) = shutdown {
        shared.say(&contract::reply(id, Json::Obj(Vec::new())));
    }
    drop(lock);
    Ok(())
}
