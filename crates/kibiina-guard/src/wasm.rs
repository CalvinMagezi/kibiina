//! The boundary with `sw.js`. Everything crossing it is a string, a number or
//! bytes, and answers are JSON.

use kibiina_core::hex;
use kibiina_release::release::parse_fingerprint;
use kibiina_release::trial::{Opening, promises_to_confirm};
use wasm_bindgen::prelude::*;

use crate::book::{Book, Held, Offer};

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `{"id","version","entry","files":[[path,size,hash],...]}`
fn describe(h: &Held) -> String {
    let m = &h.opened.manifest;
    let files: Vec<String> = m
        .files
        .iter()
        .map(|f| {
            format!(
                "[{},{},\"{}\"]",
                json_str(&f.path),
                f.size,
                hex::encode(&f.hash)
            )
        })
        .collect();
    format!(
        "{{\"id\":\"{}\",\"version\":{},\"entry\":{},\"files\":[{}]}}",
        hex::encode(&h.opened.id),
        m.version,
        json_str(&m.entry),
        files.join(",")
    )
}

/// Does this first page promise to say it started (ADR-0048)?
#[wasm_bindgen]
pub fn promises(page: &[u8]) -> bool {
    promises_to_confirm(page)
}

/// The release in these signed bytes as JSON, or `null` if it does not check out.
#[wasm_bindgen(js_name = describe)]
pub fn describe_signed(signed: &[u8]) -> String {
    Held::read(signed).map_or("null".into(), |h| describe(&h))
}

/// Are these the bytes a release names?
#[wasm_bindgen(js_name = fileOk)]
pub fn file_ok(bytes: &[u8], size: f64, hash: &str) -> bool {
    bytes.len() as f64 == size && hex::encode(&kibiina_release::file_hash(bytes)) == hash
}

#[wasm_bindgen]
pub struct Guard {
    book: Book,
    /// The signed bytes of the release the last offer would take.
    taken: Option<Vec<u8>>,
}

#[wasm_bindgen]
impl Guard {
    /// `held` is an array of the signed bytes of every stored release.
    #[wasm_bindgen(constructor)]
    pub fn new(
        app: &str,
        pin: &str,
        state: &str,
        trial: &str,
        held: Vec<js_sys::Uint8Array>,
    ) -> Result<Guard, JsError> {
        let pin = parse_fingerprint(pin).map_err(|_| err("the pinned fingerprint is not valid"))?;
        let held: Vec<Vec<u8>> = held.iter().map(js_sys::Uint8Array::to_vec).collect();
        Ok(Guard {
            book: Book::open(app, pin, state, trial, &held).map_err(err)?,
            taken: None,
        })
    }

    #[wasm_bindgen(js_name = stateText)]
    pub fn state_text(&self) -> String {
        self.book.state_text()
    }

    #[wasm_bindgen(js_name = trialText)]
    pub fn trial_text(&self) -> String {
        self.book.trial_text()
    }

    /// The release to serve, as JSON, or `null`.
    pub fn running(&self) -> String {
        self.book.running().map_or("null".into(), describe)
    }

    /// The release to go back to, as JSON, or `null`.
    pub fn before(&self) -> String {
        self.book.before().map_or("null".into(), describe)
    }

    /// The version a failed start or a key change took out, or 0.
    #[wasm_bindgen(js_name = takenOut)]
    pub fn taken_out(&self) -> f64 {
        self.book.taken_out().unwrap_or(0) as f64
    }

    /// Judge the release the host offers: `{"moved","forked","take":{...}}` or
    /// `{"moved","forked","refused":code,"why":text}`. After a `take`, the
    /// signed bytes to store are [`Guard::taken`].
    pub fn offer(&mut self, feed: &[u8]) -> String {
        let o = self.book.offer(feed);
        let head = format!("{{\"moved\":{},\"forked\":{}", o.moved, o.forked);
        self.taken = None;
        match o.offer {
            Offer::Take(h) => {
                let out = format!("{head},\"take\":{}}}", describe(&h));
                self.taken = Some(h.signed);
                out
            }
            Offer::Refused(r) => format!(
                "{head},\"refused\":\"{}\",\"why\":{}}}",
                r.code(),
                json_str(&r.to_string())
            ),
        }
    }

    pub fn taken(&self) -> Option<Vec<u8>> {
        self.taken.clone()
    }

    pub fn switch(
        &mut self,
        signed: &[u8],
        current_asks: bool,
        previous_asks: bool,
    ) -> Result<f64, JsError> {
        self.book
            .switch(signed, current_asks, previous_asks)
            .map(|v| v as f64)
            .map_err(err)
    }

    pub fn rollback(&mut self) -> Result<f64, JsError> {
        self.book.rollback().map(|v| v as f64).map_err(err)
    }

    /// True when this opening made the guard go back.
    pub fn opening(&mut self, now_ms: f64, current_asks: bool, previous_asks: bool) -> bool {
        self.book
            .opening(now_ms as u64, current_asks, previous_asks)
            == Opening::WentBack
    }

    pub fn started(&mut self, id: &str) -> bool {
        self.book.started(id)
    }
}
