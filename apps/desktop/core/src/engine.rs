//! The engine, run inside the tray process over two pipes, exactly as
//! `kibiina engine run` speaks over standard input and output.

use std::io::{self, BufRead, BufReader, PipeWriter, Write};
use std::thread::{self, JoinHandle};

use kibiina_engine::serve::{Options, serve};

pub struct Engine {
    input: Option<PipeWriter>,
    threads: Vec<JoinHandle<()>>,
}

impl Engine {
    /// Start it. `said` gets each line the engine writes, then `None` once it
    /// has ended.
    pub fn start(
        options: Options,
        said: impl Fn(Option<String>) + Send + 'static,
    ) -> io::Result<Self> {
        let (input_read, input) = io::pipe()?;
        let (output_read, output) = io::pipe()?;
        let engine = thread::Builder::new()
            .name("kibiina-engine".into())
            .spawn(move || {
                if let Err(e) = serve(options, BufReader::new(input_read), output) {
                    eprintln!("kibiina-app: the engine stopped: {e}");
                }
            })?;
        let reader = thread::Builder::new()
            .name("kibiina-engine-out".into())
            .spawn(move || {
                for line in BufReader::new(output_read).lines() {
                    let Ok(line) = line else { break };
                    said(Some(line));
                }
                said(None);
            })?;
        Ok(Self {
            input: Some(input),
            threads: vec![engine, reader],
        })
    }

    /// Send one request line. A dead engine is found by its output ending.
    pub fn send(&mut self, line: &str) {
        if let Some(input) = &mut self.input {
            let _ = writeln!(input, "{line}").and_then(|()| input.flush());
        }
    }

    /// End its input and wait while it finishes what it is writing.
    pub fn stop(mut self) {
        self.input = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
