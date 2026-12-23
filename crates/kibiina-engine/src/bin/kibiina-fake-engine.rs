//! `kibiina-fake-engine`: speaks the engine protocol from fixtures, so screens
//! can be built before the engine is done. See `docs/app/ENGINE_CONTRACT.md`.
//!
//! ```text
//! kibiina-fake-engine [--scenario everyday|first_run|join|restore|trouble]
//!                     [--file <scenario.jsonl>] [--delay-ms N]
//! ```

use std::process::ExitCode;
use std::time::Duration;

use kibiina_engine::fake::{self, Fake};

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut scenario = None;
    let mut delay = Duration::ZERO;
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--scenario" => {
                let name = value()?;
                scenario = Some(fake::scenario(&name).ok_or(format!("no scenario {name}"))?);
            }
            "--file" => {
                let path = value()?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                scenario = Some(fake::parse_scenario(&text)?);
            }
            "--delay-ms" => {
                let ms = value()?.parse().map_err(|_| "--delay-ms needs a number")?;
                delay = Duration::from_millis(ms);
            }
            // So an app can start the fake exactly as it starts the engine.
            "engine" | "run" => {}
            "--home" => {
                value()?;
            }
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let scenario = scenario
        .or_else(|| fake::scenario("everyday"))
        .ok_or("the built in scenario does not read")?;
    let mut f = Fake::new(scenario);
    f.delay = delay;
    f.serve(std::io::stdin().lock(), std::io::stdout().lock())
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kibiina-fake-engine: {e}");
            ExitCode::FAILURE
        }
    }
}
