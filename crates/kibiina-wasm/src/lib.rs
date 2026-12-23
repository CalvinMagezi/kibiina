//! Kibiina in the browser.
//!
//! The device logic of `kibiina-node` compiled to WebAssembly. It does no
//! network and no storage of its own: a browser cannot block on either, so
//! JavaScript does both and this module is pure computation in between.
//!
//! * **Storage.** The engine works in memory. Every change is recorded in a
//!   journal. After each call JavaScript drains it ([`Engine::take_journal`])
//!   and writes it to IndexedDB in one transaction. A crash between the call
//!   and the write loses the whole call, never half of it (S40).
//! * **Network.** JavaScript lists and fetches blind-store files, hands them
//!   over ([`Engine::sync_run`]), and uploads the files the engine wrote
//!   ([`Engine::take_uploads`]) with put-if-absent.
//!
//! Everything crossing the boundary is a string, bytes or a JSON string. There
//! is no other state to keep in step.

use std::rc::Rc;

use js_sys::{Array, Uint8Array};
use kibiina_core::codec::decode_entry_with_id;
use kibiina_core::ids::EntryId;
use kibiina_core::role::Role;
use kibiina_node::checkpoint::{Checkpoint, verify};
use kibiina_node::listed::ListedStore;
use kibiina_node::recover::RestorePlan;
use kibiina_node::{Profile, set_clock};
use kibiina_store::{JournalOp, MemPersist};
use wasm_bindgen::prelude::*;

fn js_now() -> u64 {
    js_sys::Date::now() as u64
}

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

/// What JavaScript listed and fetched, as a store the sync logic can read.
fn listed(names: &[String], file_names: &[String], files: &Array) -> ListedStore {
    let store = ListedStore::new();
    for n in names {
        store.list_name(n);
    }
    for (n, f) in file_names.iter().zip(files.iter()) {
        store.add_file(n, bytes_of(&f));
    }
    store
}

fn restore_summary(entries: impl std::fmt::Display, newest_ms: Option<u64>) -> String {
    format!(
        "{{\"entries\":{entries},\"newestMs\":{}}}",
        newest_ms.map_or("null".to_string(), |m| m.to_string())
    )
}

/// A map of counts as a JSON object.
fn json_counts<'a, K: AsRef<str> + 'a, V: std::fmt::Display + 'a>(
    counts: impl IntoIterator<Item = (&'a K, &'a V)>,
) -> String {
    let rows: Vec<String> = counts
        .into_iter()
        .map(|(k, v)| format!("{}:{}", json_str(k.as_ref()), v))
        .collect();
    format!("{{{}}}", rows.join(","))
}

fn bytes_of(v: &JsValue) -> Vec<u8> {
    Uint8Array::new(v).to_vec()
}

fn to_secret(v: Vec<u8>, what: &str) -> Result<[u8; 32], JsError> {
    v.try_into()
        .map_err(|_| err(format!("{what} must be 32 bytes")))
}

/// One device's whole logic, in memory, with a journal for IndexedDB.
#[wasm_bindgen]
pub struct Engine {
    profile: Profile,
    mem: Rc<MemPersist>,
    uploads: Vec<(String, Vec<u8>)>,
    plan: Option<RestorePlan>,
}

#[wasm_bindgen]
impl Engine {
    /// A new device's secrets: 32 bytes of signing seed then 32 bytes of
    /// agreement secret. The caller keeps them (IndexedDB) and hands them back to
    /// [`Engine::open`]. They never leave the device.
    #[wasm_bindgen(js_name = newSecrets)]
    pub fn new_secrets() -> Vec<u8> {
        set_clock(js_now);
        let (a, b) = Profile::new_device_secrets();
        [a, b].concat()
    }

    /// Open a device from its secrets and what it stored last time.
    /// `kv_values` and `entry_bytes` are arrays of `Uint8Array`. `entry_ids` is
    /// the 32-byte ids joined end to end, in the order of `entry_bytes`.
    #[wasm_bindgen(js_name = open)]
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        secrets: Vec<u8>,
        label: String,
        kv_keys: Vec<String>,
        kv_values: Array,
        entry_ids: Vec<u8>,
        entry_bytes: Array,
        seen: Vec<String>,
    ) -> Result<Engine, JsError> {
        set_clock(js_now);
        if secrets.len() != 64 {
            return Err(err("device secrets must be 64 bytes"));
        }
        let kv: Vec<(String, Vec<u8>)> = kv_keys
            .into_iter()
            .zip(kv_values.iter().map(|v| bytes_of(&v)))
            .collect();
        let mut entries = Vec::new();
        for (i, b) in entry_bytes.iter().enumerate() {
            let id: [u8; 32] = entry_ids
                .get(i * 32..i * 32 + 32)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| err("entry ids do not match entries"))?;
            entries.push(decode_entry_with_id(&bytes_of(&b), EntryId(id)).map_err(err)?);
        }
        let mem = Rc::new(
            MemPersist::from_parts(kv, entries, seen)
                .map_err(err)?
                .with_journal(),
        );
        let profile = Profile::from_parts(
            to_secret(secrets[..32].to_vec(), "seed")?,
            to_secret(secrets[32..].to_vec(), "secret")?,
            Box::new(mem.clone()),
            std::path::PathBuf::new(),
            &label,
        )
        .map_err(err)?;
        Ok(Engine {
            profile,
            mem,
            uploads: Vec::new(),
            plan: None,
        })
    }

    /// What changed since the last call, to write to the database in one
    /// transaction. An array of `["kv", key, bytes]`, `["entry", author, seq,
    /// id, bytes]` and `["seen", [names]]`.
    #[wasm_bindgen(js_name = takeJournal)]
    pub fn take_journal(&self) -> Array {
        let out = Array::new();
        for op in self.mem.take_journal() {
            let row = Array::new();
            match op {
                JournalOp::Kv { key, value } => {
                    row.push(&"kv".into());
                    row.push(&key.into());
                    row.push(&Uint8Array::from(value.as_slice()));
                }
                JournalOp::Entry {
                    author,
                    seq,
                    id,
                    bytes,
                } => {
                    row.push(&"entry".into());
                    row.push(&author.to_hex().into());
                    row.push(&JsValue::from_f64(seq as f64));
                    row.push(&Uint8Array::from(id.as_slice()));
                    row.push(&Uint8Array::from(bytes.as_slice()));
                }
                JournalOp::Seen { names } => {
                    row.push(&"seen".into());
                    let a = Array::new();
                    for n in names {
                        a.push(&n.into());
                    }
                    row.push(&a);
                }
            }
            out.push(&row);
        }
        out
    }

    #[wasm_bindgen(js_name = deviceId)]
    pub fn device_id(&self) -> String {
        self.profile.device_id().to_hex()
    }

    #[wasm_bindgen(js_name = hasCircle)]
    pub fn has_circle(&self) -> bool {
        self.profile.circle().is_some()
    }

    /// Start a circle. Returns the eight recovery words, shown once.
    pub fn init(&mut self, tag: &str) -> Result<Array, JsError> {
        let made = self.profile.init(tag).map_err(err)?;
        Ok(made.words.iter().map(|w| JsValue::from_str(w)).collect())
    }

    #[wasm_bindgen(js_name = joinRequestCode)]
    pub fn join_request_code(&self) -> String {
        self.profile.join_request_code()
    }

    /// The number this device shows to whoever lets it in (spec 02).
    #[wasm_bindgen(js_name = joinCheckNumber)]
    pub fn join_check_number(&self) -> String {
        self.profile.join_check_number()
    }

    /// The number of a request an admin received, to compare before `invite`.
    #[wasm_bindgen(js_name = requestCheckNumber)]
    pub fn request_check_number(&self, request: &str) -> Result<String, JsError> {
        Ok(kibiina_node::peek::request_summary(request)
            .map_err(err)?
            .check_number)
    }

    /// The number of an invite: the admin reads it out, the new device compares.
    #[wasm_bindgen(js_name = inviteCheckNumber)]
    pub fn invite_check_number(&self, invite: &str) -> Result<String, JsError> {
        kibiina_node::peek::invite_check_number(invite).map_err(err)
    }

    /// The person says the device holding the restore turn has stopped.
    #[wasm_bindgen(js_name = takeOverRestoreTurn)]
    pub fn take_over_restore_turn(&mut self) {
        self.profile.take_over_restore_turn();
    }

    /// Did an earlier restore sign and not finish sending? Then sync, no more.
    #[wasm_bindgen(js_name = restoreWaitsToSend)]
    pub fn restore_waits_to_send(&self) -> Result<bool, JsError> {
        self.profile.restore_waits_to_send().map_err(err)
    }

    /// As an admin, let a device in. Returns the invite code.
    pub fn invite(
        &mut self,
        request: &str,
        role: &str,
        kinds: Vec<String>,
    ) -> Result<String, JsError> {
        let role = Role::parse(role)
            .ok_or_else(|| err("the role is admin, writer, contributor or reader"))?;
        self.profile.invite(request, role, &kinds).map_err(err)
    }

    /// Join with an invite code. Returns the circle's name.
    pub fn join(&mut self, invite: &str) -> Result<String, JsError> {
        Ok(self.profile.join(invite, None).map_err(err)?.tag)
    }

    pub fn add(&mut self, kind: &str, text: &str) -> Result<(), JsError> {
        self.profile.add(kind, text).map_err(err).map(|_| ())
    }

    /// The records that count, oldest first, as JSON: `[{"author","seq","kind","text","ms"}]`.
    pub fn list(&self) -> Result<String, JsError> {
        Ok(self.rows(usize::MAX)?.1)
    }

    /// The newest `n` of them and how many there are in all, for a screen that
    /// shows one page: `{"total":N,"entries":[...]}` (G-090).
    #[wasm_bindgen(js_name = listNewest)]
    pub fn list_newest(&self, n: u32) -> Result<String, JsError> {
        let (total, rows) = self.rows(n as usize)?;
        Ok(format!("{{\"total\":{total},\"entries\":{rows}}}"))
    }

    fn rows(&self, n: usize) -> Result<(usize, String), JsError> {
        let c = self.profile.circle().ok_or_else(|| err("no circle yet"))?;
        let (total, rows) = self.profile.list_newest(n).map_err(err)?;
        let ms = |author: &_, seq: u64| {
            c.log()
                .chain(author)
                .get((seq - 1) as usize)
                .map_or(0, |e| e.header.hlc.wall_ms)
        };
        let items: Vec<String> = rows
            .iter()
            .map(|r| {
                format!(
                    "{{\"author\":{},\"seq\":{},\"kind\":{},\"text\":{},\"ms\":{}}}",
                    json_str(&r.author.to_hex()),
                    r.seq,
                    json_str(&r.kind),
                    json_str(&r.text),
                    ms(&r.author, r.seq)
                )
            })
            .collect();
        Ok((total, format!("[{}]", items.join(","))))
    }

    /// `[{"device","label","role"}]`
    pub fn members(&self) -> Result<String, JsError> {
        let items: Vec<String> = self
            .profile
            .members()
            .map_err(err)?
            .iter()
            .map(|(d, label, role)| {
                format!(
                    "{{\"device\":{},\"label\":{},\"role\":{}}}",
                    json_str(&d.to_hex()),
                    json_str(label),
                    json_str(role)
                )
            })
            .collect();
        Ok(format!("[{}]", items.join(",")))
    }

    /// Health as JSON: level, counts, reasons, one row per device.
    pub fn status(&self) -> Result<String, JsError> {
        let r = self.profile.status().map_err(err)?;
        let level = match r.health.level {
            kibiina_backup::Level::Green => "green",
            kibiina_backup::Level::Amber => "amber",
            kibiina_backup::Level::Red => "red",
        };
        let reasons: Vec<String> = r.health.reasons.iter().map(|x| json_str(x)).collect();
        let rows: Vec<String> = r
            .rows
            .iter()
            .map(|w| {
                format!(
                    "{{\"device\":{},\"label\":{},\"role\":{},\"place\":{},\"lastSeenMs\":{},\"isMe\":{},\"readOnly\":{}}}",
                    json_str(&w.device.to_hex()),
                    json_str(&w.label),
                    json_str(&w.role),
                    json_str(&w.place),
                    w.last_seen_ms.map_or("null".to_string(), |m| m.to_string()),
                    w.is_me,
                    w.read_only
                )
            })
            .collect();
        let storage: Vec<String> = r
            .storage
            .iter()
            .map(|s| {
                format!(
                    "{{\"device\":{},\"label\":{},\"entries\":{},\"bytes\":{},\"uncountedBytes\":{},\"refused\":{}}}",
                    json_str(&s.device.to_hex()),
                    json_str(&s.label),
                    s.entries,
                    s.bytes,
                    s.uncounted_bytes,
                    s.refused
                )
            })
            .collect();
        let o = &r.opened;
        let how = match o.how {
            kibiina_node::snapshot::OpenHow::Empty => "empty".to_string(),
            kibiina_node::snapshot::OpenHow::Snapshot => "snapshot".to_string(),
            kibiina_node::snapshot::OpenHow::Full(why) => format!("full: {why}"),
        };
        Ok(format!(
            "{{\"level\":\"{level}\",\"freshCopies\":{},\"readOnlyCopies\":{},\"places\":{},\"waitingPieces\":{},\"waitingBytes\":{},\"reasons\":[{}],\"rows\":[{}],\"storage\":[{}],\"opened\":{{\"entries\":{},\"trusted\":{},\"checked\":{},\"how\":{},\"changedAuthors\":{},\"lastFullMs\":{}}},\"lastRestoreMs\":{},\"nowMs\":{}}}",
            r.health.fresh_copies,
            r.health.read_only_copies,
            r.health.locations,
            r.health.waiting.pieces,
            r.health.waiting.bytes,
            reasons.join(","),
            rows.join(","),
            storage.join(","),
            o.entries,
            o.trusted,
            o.checked,
            json_str(&how),
            o.changed_authors,
            o.last_full_ms,
            r.last_restore_ms
                .map_or("null".to_string(), |m| m.to_string()),
            r.now_ms
        ))
    }

    /// Tell the report how many sealed pieces of pictures are on this device and
    /// in no store yet (G-044). `oldest_ms` is when the oldest was made, or
    /// zero if that is not known. Call it whenever the count changes.
    #[wasm_bindgen(js_name = setWaiting)]
    pub fn set_waiting(&mut self, pieces: f64, bytes: f64, oldest_ms: f64) {
        self.profile.set_waiting(kibiina_backup::Waiting {
            pieces: pieces as u64,
            bytes: bytes as u64,
            oldest_ms: (oldest_ms > 0.0).then_some(oldest_ms as u64),
        });
    }

    /// Check every signature now and rewrite the note. Slow on a big circle.
    #[wasm_bindgen(js_name = checkEverything)]
    pub fn check_everything(&mut self) -> Result<f64, JsError> {
        Ok(self.profile.check_everything().map_err(err)?.checked as f64)
    }

    pub fn remove(&mut self, who: &str) -> Result<String, JsError> {
        Ok(self.profile.remove(who).map_err(err)?.to_hex())
    }

    #[wasm_bindgen(js_name = setPlace)]
    pub fn set_place(&mut self, who: &str, place: &str) -> Result<(), JsError> {
        self.profile.set_place(who, place).map_err(err).map(|_| ())
    }

    /// The directories of the store a sync must list first.
    #[wasm_bindgen(js_name = syncPrefixes)]
    pub fn sync_prefixes(&self) -> Result<Vec<String>, JsError> {
        self.profile.sync_prefixes().map_err(err)
    }

    /// Of the names listed, the ones worth fetching.
    #[wasm_bindgen(js_name = syncWanted)]
    pub fn sync_wanted(&self, names: Vec<String>) -> Result<Vec<String>, JsError> {
        self.profile.sync_wanted(&names).map_err(err)
    }

    /// Run one sync against what JavaScript listed and fetched. Returns a JSON
    /// report. `newKeys` true means another round is needed: a key change was
    /// learned, which opens a directory that was not listed yet.
    #[wasm_bindgen(js_name = syncRun)]
    pub fn sync_run(
        &mut self,
        names: Vec<String>,
        file_names: Vec<String>,
        files: Array,
    ) -> Result<String, JsError> {
        let store = listed(&names, &file_names, &files);
        let keys_before = self.profile.key_count();
        let listed_before = self.profile.sync_prefixes().map_err(err)?.len();
        let r = self.profile.sync_with(&store).map_err(err)?;
        // A directory that was not listed yet (a new key's, or the one an admin
        // leaves keys in) needs another round.
        let listed_more = self.profile.sync_prefixes().map_err(err)?.len() > listed_before;
        self.uploads.extend(store.take_written());
        Ok(format!(
            "{{\"stored\":{},\"duplicates\":{},\"rejected\":{},\"unreadable\":{},\"held\":{},\"uploads\":{},\"forks\":{},\"newKeys\":{}}}",
            r.stored,
            r.duplicates,
            json_counts(&r.rejected),
            r.unreadable,
            r.held,
            self.uploads.len(),
            r.store_forks.len(),
            self.profile.key_count() > keys_before || listed_more
        ))
    }

    /// Take in one part of a long catch-up: nothing else happens and nothing is
    /// to be uploaded. The last part goes to [`Engine::sync_run`].
    #[wasm_bindgen(js_name = syncTake)]
    pub fn sync_take(
        &mut self,
        names: Vec<String>,
        file_names: Vec<String>,
        files: Array,
    ) -> Result<String, JsError> {
        let store = listed(&names, &file_names, &files);
        let keys_before = self.profile.key_count();
        let listed_before = self.profile.sync_prefixes().map_err(err)?.len();
        let r = self.profile.take_in(&store).map_err(err)?;
        let listed_more = self.profile.sync_prefixes().map_err(err)?.len() > listed_before;
        Ok(format!(
            "{{\"stored\":{},\"duplicates\":{},\"rejected\":{},\"unreadable\":{},\"forks\":{},\"newKeys\":{}}}",
            r.stored,
            r.duplicates,
            json_counts(&r.rejected),
            r.unreadable,
            r.store_forks.len(),
            self.profile.key_count() > keys_before || listed_more
        ))
    }

    /// Files to upload with put-if-absent: an array of `[name, bytes]`.
    #[wasm_bindgen(js_name = takeUploads)]
    pub fn take_uploads(&mut self) -> Array {
        let out = Array::new();
        for (name, bytes) in std::mem::take(&mut self.uploads) {
            let row = Array::new();
            row.push(&name.into());
            row.push(&Uint8Array::from(bytes.as_slice()));
            out.push(&row);
        }
        out
    }

    #[wasm_bindgen(js_name = exportBundle)]
    pub fn export_bundle(&self) -> Result<Vec<u8>, JsError> {
        self.profile.export().map_err(err)
    }

    #[wasm_bindgen(js_name = importBundle)]
    pub fn import_bundle(&mut self, bytes: Vec<u8>) -> Result<String, JsError> {
        let r = self.profile.import(&bytes).map_err(err)?;
        Ok(format!(
            "{{\"stored\":{},\"duplicates\":{},\"rejected\":{}}}",
            r.stored,
            r.duplicates,
            r.rejected_total()
        ))
    }

    /// Come back from nothing with the words and a carried `.circle` file, with
    /// no shared place (ADR-0065). Returns the same summary as
    /// [`Engine::restore_finish`].
    #[wasm_bindgen(js_name = restoreFromBundle)]
    pub fn restore_from_bundle(&mut self, words: &str, bytes: Vec<u8>) -> Result<String, JsError> {
        // The bytes for the old file are not used: a page cannot write over a
        // file, and the file saved from this device afterwards holds the same.
        let (r, _) = self
            .profile
            .restore_from_bundle(words, &bytes)
            .map_err(err)?;
        Ok(restore_summary(r.entries, r.newest_ms))
    }

    /// Restore step 1: from the words, the directory to list for the pointer.
    #[wasm_bindgen(js_name = restoreBegin)]
    pub fn restore_begin(&mut self, words: &str) -> Result<String, JsError> {
        let plan = self.profile.restore_plan(words).map_err(err)?;
        let prefix = plan.prefix.clone();
        self.plan = Some(plan);
        Ok(prefix)
    }

    /// Restore step 2: hand over the pointer directory's listing and files.
    #[wasm_bindgen(js_name = restoreAdopt)]
    pub fn restore_adopt(
        &mut self,
        names: Vec<String>,
        file_names: Vec<String>,
        files: Array,
    ) -> Result<(), JsError> {
        let plan = self
            .plan
            .as_ref()
            .ok_or_else(|| err("call restoreBegin first"))?;
        let store = ListedStore::new();
        for n in &names {
            store.list_name(n);
        }
        for (n, f) in file_names.iter().zip(files.iter()) {
            store.add_file(n, bytes_of(&f));
        }
        self.profile.restore_adopt(plan, &store).map_err(err)
    }

    /// Restore step 4, after ordinary sync rounds have read the log: add this
    /// device as a member, signed by the recovery member. Then sync once more
    /// to send it. Returns a JSON summary of what was restored.
    #[wasm_bindgen(js_name = restoreFinish)]
    pub fn restore_finish(&mut self) -> Result<String, JsError> {
        let plan = self
            .plan
            .take()
            .ok_or_else(|| err("call restoreBegin first"))?;
        let r = self.profile.restore_finish(&plan).map_err(err)?;
        Ok(restore_summary(r.entries, r.newest_ms))
    }

    /// Restore step 3, after the log has been read: are these still the
    /// circle's current recovery words? Fails in plain words if they were replaced.
    #[wasm_bindgen(js_name = restoreCheck)]
    pub fn restore_check(&self) -> Result<(), JsError> {
        let plan = self
            .plan
            .as_ref()
            .ok_or_else(|| err("call restoreBegin first"))?;
        self.profile.restore_check(plan).map_err(err)
    }

    /// Restore step 3b: ask for a turn at the recovery member's log (G-030). Hand
    /// over a fresh listing of the recovery directory and its `.claim` files.
    /// Returns `[name, bytes]` to put with put-if-absent, or null to wait.
    #[wasm_bindgen(js_name = restoreClaim)]
    pub fn restore_claim(
        &mut self,
        names: Vec<String>,
        file_names: Vec<String>,
        files: Array,
    ) -> Result<JsValue, JsError> {
        let plan = self
            .plan
            .as_ref()
            .ok_or_else(|| err("call restoreBegin first"))?;
        let store = ListedStore::new();
        for n in &names {
            store.list_name(n);
        }
        for (n, f) in file_names.iter().zip(files.iter()) {
            store.add_file(n, bytes_of(&f));
        }
        match self
            .profile
            .restore_claim(plan, &store, js_now())
            .map_err(err)?
        {
            None => Ok(JsValue::NULL),
            Some((name, body)) => {
                let row = Array::new();
                row.push(&name.into());
                row.push(&Uint8Array::from(body.as_slice()));
                Ok(row.into())
            }
        }
    }

    /// The recovery words were lost while devices survive: make new ones.
    /// Returns the eight new words, shown once. Needs an admin device.
    #[wasm_bindgen(js_name = replaceRecovery)]
    pub fn replace_recovery(&mut self) -> Result<Array, JsError> {
        let words = self.profile.replace_recovery().map_err(err)?;
        Ok(words.iter().map(|w| JsValue::from_str(w)).collect())
    }

    /// Prove the words rebuild the circle, from a listing and files that cover
    /// the whole store. Writes nothing. Returns JSON.
    #[wasm_bindgen(js_name = restoreTest)]
    pub fn restore_test(
        &mut self,
        words: &str,
        names: Vec<String>,
        file_names: Vec<String>,
        files: Array,
    ) -> Result<String, JsError> {
        let store = ListedStore::new();
        for n in &names {
            store.list_name(n);
        }
        for (n, f) in file_names.iter().zip(files.iter()) {
            store.add_file(n, bytes_of(&f));
        }
        let t = self.profile.restore_test(words, &store).map_err(err)?;
        Ok(format!(
            "{{\"equal\":{},\"liveEntries\":{},\"restoredEntries\":{},\"missing\":{},\"extra\":{}}}",
            t.equal, t.live_entries, t.restored_entries, t.missing, t.extra
        ))
    }

    /// Seal a photograph or other file. Returns `[reference as JSON, [[hash, bytes], ...]]`:
    /// the reference goes in the app's own entry, the sealed chunks are stored
    /// locally and sent to the store under [`Engine::blob_dir`].
    #[wasm_bindgen(js_name = blobSeal)]
    pub fn blob_seal(&self, bytes: Vec<u8>) -> Result<Array, JsError> {
        let (r, chunks) = self.profile.blob_seal(&bytes).map_err(err)?;
        let names: Vec<String> = r
            .chunks
            .iter()
            .map(|c| json_str(&kibiina_core::hex::encode(c)))
            .collect();
        let meta = format!(
            "{{\"epoch\":{},\"size\":{},\"content\":{},\"chunks\":[{}]}}",
            r.epoch.0,
            r.size,
            json_str(&kibiina_core::hex::encode(&r.content)),
            names.join(",")
        );
        let list = Array::new();
        for (hash, ct) in chunks {
            let row = Array::new();
            row.push(&kibiina_core::hex::encode(&hash).into());
            row.push(&Uint8Array::from(ct.as_slice()));
            list.push(&row);
        }
        let out = Array::new();
        out.push(&meta.into());
        out.push(&list);
        Ok(out)
    }

    /// Open a file from its reference fields and its sealed chunks.
    #[wasm_bindgen(js_name = blobOpen)]
    pub fn blob_open(
        &self,
        epoch: u32,
        size: f64,
        content: &str,
        chunk_hashes: Vec<String>,
        chunks: Array,
    ) -> Result<Vec<u8>, JsError> {
        let hash = |h: &str| kibiina_core::hex::decode_array::<32>(h).map_err(err);
        let blob = kibiina_node::blob::BlobRef {
            epoch: kibiina_core::ids::Epoch(epoch),
            size: size as u64,
            content: hash(content)?,
            chunks: chunk_hashes
                .iter()
                .map(|h| hash(h))
                .collect::<Result<_, _>>()?,
        };
        let sealed: Vec<Vec<u8>> = chunks.iter().map(|c| bytes_of(&c)).collect();
        self.profile.blob_open(&blob, &sealed).map_err(err)
    }

    /// Is this sealed piece the one its name says it is? Checked before a piece
    /// fetched from the store is kept.
    #[wasm_bindgen(js_name = blobChunkOk)]
    pub fn blob_chunk_ok(&self, hash: &str, bytes: Vec<u8>) -> bool {
        use kibiina_core::crypto::Hasher;
        let Ok(want) = kibiina_core::hex::decode_array::<32>(hash) else {
            return false;
        };
        kibiina_crypto::Sha256Hasher.hash(kibiina_node::blob::LABEL_BLOB_CHUNK, &[&bytes]) == want
    }

    /// The directory (`blobs/<tag>/`) that holds an epoch's chunks.
    #[wasm_bindgen(js_name = blobDir)]
    pub fn blob_dir(&self, epoch: u32) -> Result<String, JsError> {
        self.profile
            .blob_dir(kibiina_core::ids::Epoch(epoch))
            .map_err(err)
    }

    /// A signed checkpoint code a partner can keep.
    pub fn checkpoint(&mut self) -> Result<String, JsError> {
        Ok(self.profile.checkpoint().map_err(err)?.to_code())
    }

    pub fn proof(&self, code: &str) -> Result<Vec<u8>, JsError> {
        let cp = Checkpoint::from_code(code).map_err(err)?;
        self.profile.proof(&cp).map_err(err)
    }

    #[wasm_bindgen(js_name = forkCount)]
    pub fn fork_count(&self) -> Result<usize, JsError> {
        self.profile.fork_count().map_err(err)
    }
}

/// Check a checkpoint and its proof. Needs no device and no circle.
#[wasm_bindgen(js_name = verifyProof)]
pub fn verify_proof(code: &str, proof: Vec<u8>) -> Result<String, JsError> {
    let cp = Checkpoint::from_code(code).map_err(err)?;
    let v = verify(&cp, &proof).map_err(err)?;
    // "yes" only if a post-quantum signature was present and checked. This build
    // leaves the check out to stay small, so it says "unchecked", never "yes".
    let durable = match v.durable {
        kibiina_node::checkpoint::Durable::Yes(_) => "yes",
        kibiina_node::checkpoint::Durable::No => "no",
        kibiina_node::checkpoint::Durable::Unchecked(_) => "unchecked",
    };
    Ok(format!(
        "{{\"authors\":{},\"entriesSince\":{},\"durable\":\"{durable}\"}}",
        v.authors_checked, v.entries_since
    ))
}
