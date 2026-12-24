//! What `kibiina hub`, `link` and `sync` say about the hub road. The road
//! itself is in `kibiina_engine::hub`, which the app's engine uses too. See
//! `docs/HUB.md`.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use kibiina_engine::hub;
use kibiina_engine::hub::Fault;
use kibiina_net::client::{Stats, StatsSnapshot};
use kibiina_net::{HubUrl, Roster, Secrets};
use kibiina_node::Profile;

pub use hub::{
    HubOpts, Road, ask, check, follow_circle, hub_number, line, push_roster, roads, store_dir,
};

/// A fault said for a person.
fn said(f: Fault) -> String {
    match f {
        Fault::Said(m) => m,
        Fault::Node(e) => crate::friendly::plain(&e),
    }
}

/// Point this device at a hub.
pub fn link(p: &mut Profile, home: &Path, address: &str) -> Result<HubUrl, String> {
    hub::link(p, home, address).map_err(said)
}

/// Restore a blank device from the words.
pub fn restore(
    p: &mut Profile,
    home: &Path,
    words: &str,
) -> Result<(kibiina_node::recover::RestoreReport, Option<String>), String> {
    hub::restore(p, home, words).map_err(said)
}

/// Speaks while a slow hub call goes on (G-283). Silent when the call is quick:
/// the first word comes after `first`, then one every `every`. It stops when
/// dropped. It never claims work while the hub is out of reach, because the
/// client's own notices speak then (G-321).
pub struct Ticker {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    pub fn start(
        stats: Option<Arc<Stats>>,
        first: std::time::Duration,
        every: std::time::Duration,
        say: impl Fn(&str) + Send + 'static,
    ) -> Self {
        let Some(stats) = stats else {
            return Self {
                stop: None,
                thread: None,
            };
        };
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let before = stats.snapshot();
        let thread = std::thread::spawn(move || {
            let mut wait = first;
            let mut last = before;
            // A message or a closed channel both mean "finished".
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(wait) {
                let now = stats.snapshot();
                if let Some(line) = waiting_line(before, last, now) {
                    say(&line);
                }
                last = now;
                wait = every;
            }
        });
        Self {
            stop: Some(tx),
            thread: Some(thread),
        }
    }

    /// The usual timing for a person at a screen.
    pub fn for_person(stats: Option<Arc<Stats>>) -> Self {
        Self::start(
            stats,
            std::time::Duration::from_secs(4),
            std::time::Duration::from_secs(10),
            |m| eprintln!("kibiina: {m}"),
        )
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Fewer bytes than this between two ticks is a hello or a question, not work
/// worth calling work (a hello to a silent hub is about 100 bytes).
const WORKING: u64 = 1_000;

/// What to say at a tick, given the counts when the call began, at the last
/// tick and now. `None` when a retry notice spoke and nothing moved since.
fn waiting_line(before: StatsSnapshot, last: StatsSnapshot, now: StatsSnapshot) -> Option<String> {
    let used = |s: StatsSnapshot| (s.sent - before.sent) + (s.received - before.received);
    let tail = "Ctrl-C stops it; nothing is lost.";
    if now.retries > last.retries {
        None
    } else if used(now) >= used(last) + WORKING {
        Some(format!(
            "still working with the hub, about {} of data so far. {tail}",
            human_bytes(used(now))
        ))
    } else {
        Some(format!("still waiting for the hub. {tail}"))
    }
}

pub fn human_bytes(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1_000..=999_999 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

/// What the hub will let a member device store, in one line.
fn shares_line(pictures: u64, records: u64) -> String {
    let mb = |n: u64| match n {
        0 => "any amount".to_string(),
        n => format!("up to {}", human_bytes(n)),
    };
    if pictures == 0 && records == 0 {
        "No device has a share: any device on the list can fill this hub.".into()
    } else {
        format!(
            "Each device that is not an admin may store {} of pictures and kept files, and {} of records, in any 30 days.",
            mb(pictures),
            mb(records)
        )
    }
}

/// When `serve` calls its tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Before the hub takes its first caller. Fill the roster from what is
    /// already on this device; do nothing that waits.
    BeforeListening,
    /// Each round, every `every` seconds.
    Round,
}

/// Start the hub and keep it going. `tick` runs once before listening and then
/// every `every` seconds on this thread (the member's own sync against the same
/// folder), and the hub itself serves on its own threads.
///
/// With `say_line` false the link line, which holds a secret, is never printed:
/// a service's output goes to a log.
pub fn serve(
    home: &Path,
    o: &HubOpts,
    every: Option<u64>,
    say_line: bool,
    mut tick: impl FnMut(&Roster, &Secrets, Step),
) -> Result<(), String> {
    let member = every.is_some();
    // A device the circle lists must not be turned away while the first round
    // runs (G-322). Callers that arrive now wait in the queue.
    let h = hub::start(home, o, member, |roster, secrets| {
        if member {
            tick(roster, secrets, Step::BeforeListening);
        }
    })?;
    if h.forgot {
        println!("The old secret is gone. Every device links again with the new line below.");
    }
    println!(
        "The hub is running. It keeps sealed files in {} and cannot read them.",
        h.dir.display()
    );
    println!("Listening on {}.", h.bound);
    let local = h.bound.ip().is_loopback();
    if cfg!(windows) && !local {
        println!(
            "Windows may ask whether to let Kibiina receive connections. Allow it on private networks, or your other devices cannot reach this one. If you were not asked and they cannot: Windows Security, Firewall, Allow an app through firewall."
        );
    }
    if local {
        println!(
            "Only this device can reach it. To let your other devices in, stop it and run `kibiina hub --lan`."
        );
    }
    let mut shown = h.secret;
    if say_line {
        println!("On each other device, run:");
        println!("  kibiina link {}", h.line(&shown));
    } else {
        println!(
            "`kibiina hub --show-line`, with the same settings, prints the line devices link with."
        );
    }
    println!("The road is encrypted, and only devices the circle lists can use it.");
    if o.public {
        println!(
            "This hub is on the open internet: it speaks only the post-quantum road and answers nobody else."
        );
        if member {
            println!(
                "This device is also a member, so this machine holds the circle's keys. On a rented machine, run the hub without --every."
            );
        }
    }
    if h.handle.find_addr().is_some() {
        println!(
            "If this hub's address changes, a device on the same network finds it again by itself."
        );
    }
    println!("{}", shares_line(h.shares.0, h.shares.1));
    if member {
        println!(
            "This device is a member, so its own circle decides who may connect. Removing a device from the circle cuts it off here."
        );
    } else if o.owner.is_some() {
        println!("The owner you named is the only device that may add the others.");
    } else if o.expect.is_some() && h.had_owner {
        println!("This hub already has an owner, so --expect changes nothing.");
    } else if o.expect.is_some() {
        println!(
            "Only the device with the number you gave can become the owner. Its `kibiina sync` then tells this hub which devices the circle has."
        );
    } else {
        println!(
            "The first device to link becomes the owner. Its `kibiina sync` then tells this hub which devices the circle has. Link your own device first."
        );
    }
    if say_line {
        println!("The line holds a secret every link needs. Send it only to people you trust.");
    }
    if let Some(line) = h.plain_line() {
        println!(
            "Old road, not encrypted, with a shared key (for a browser on this machine): kibiina link {line}"
        );
    }
    let _ = std::io::stdout().flush();
    // Say the new line when the secret changed, for a device that joins later.
    let mut say_new_line = || {
        let now = h.secrets.newest();
        if now != shown {
            shown = now;
            if say_line {
                println!("The hub's secret changed. New devices now link with:");
                println!("  kibiina link {}", h.line(&now));
            } else {
                println!(
                    "The hub's secret changed. New devices link with the line `kibiina hub --show-line` prints."
                );
            }
            let _ = std::io::stdout().flush();
        }
    };
    match every {
        Some(secs) => loop {
            tick(&h.roster, &h.secrets, Step::Round);
            say_new_line();
            std::thread::sleep(std::time::Duration::from_secs(secs));
        },
        None => loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            say_new_line();
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    fn collect() -> (Arc<Mutex<Vec<String>>>, impl Fn(&str) + Send + 'static) {
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        (said, move |m: &str| {
            sink.lock().unwrap().push(m.to_string())
        })
    }

    /// G-283: a quick call says nothing, a slow one says it is still there.
    #[test]
    fn the_ticker_is_silent_when_quick_and_speaks_when_slow() {
        let (said, say) = collect();
        let t = Ticker::start(
            Some(Arc::new(Stats::default())),
            Duration::from_secs(30),
            Duration::from_secs(30),
            say,
        );
        drop(t);
        assert!(said.lock().unwrap().is_empty());

        let (said, say) = collect();
        let t = Ticker::start(
            Some(Arc::new(Stats::default())),
            Duration::from_millis(30),
            Duration::from_millis(30),
            say,
        );
        std::thread::sleep(Duration::from_millis(200));
        drop(t);
        let said = said.lock().unwrap();
        assert!(said.len() >= 2, "{said:?}");
        assert!(said[0].contains("still waiting for the hub"), "{}", said[0]);
    }

    /// G-321: while the hub cannot be reached nothing says work is going on.
    #[test]
    fn a_hub_that_is_down_is_never_called_working() {
        let at = |sent, received, retries| StatsSnapshot {
            sent,
            received,
            retries,
            requests: 0,
        };
        let start = at(100, 100, 0);
        // Nothing has moved: waiting, not working.
        let l = waiting_line(start, start, start).unwrap();
        assert!(l.contains("waiting") && !l.contains("working"), "{l}");
        // A retry since the last tick: the client's notice already spoke.
        assert_eq!(waiting_line(start, start, at(100, 100, 1)), None);
        // A hello went out and failed: still a retry, still silent.
        assert_eq!(waiting_line(start, start, at(300, 100, 1)), None);
        // Bytes moving: working, with what this call used.
        let l = waiting_line(start, start, at(600, 1_600, 0)).unwrap();
        assert!(
            l.contains("still working with the hub") && l.contains("2.0 KB"),
            "{l}"
        );
        // A hello that nothing answered is not work.
        let l = waiting_line(start, start, at(202, 100, 0)).unwrap();
        assert!(l.contains("waiting"), "{l}");
        // Then the link goes quiet: waiting again.
        let now = at(600, 1_600, 0);
        assert!(waiting_line(start, now, now).unwrap().contains("waiting"));
    }

    /// A folder road has no counter, so there is nothing to say about data.
    #[test]
    fn the_ticker_does_nothing_without_a_hub() {
        let (said, say) = collect();
        let t = Ticker::start(
            None,
            Duration::from_millis(1),
            Duration::from_millis(1),
            say,
        );
        std::thread::sleep(Duration::from_millis(30));
        drop(t);
        assert!(said.lock().unwrap().is_empty());
    }
}
