//! The note a device keeps so it opens fast (ADR-0022), and the codes people
//! paste (G-220). See `docs/FUZZING.md`.

use std::sync::OnceLock;

use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_crypto::Suite;
use kibiina_node::code::{Invite, JoinRequest, clean_pasted, text_of_file};
use kibiina_node::fuzzing as private;
use kibiina_testkit::TestEntropy;

use crate::take::Take;

const CIRCLE: CircleId = CircleId([9; 32]);

/// An entry made of nothing real: the note only looks at ids, authors, seqs,
/// classes and signature bytes.
fn entry(author: u8, seq: u64, class: EntryClass, salt: u8, sig: u8) -> Entry {
    let mut id = [0u8; 32];
    id[0] = author;
    id[1..9].copy_from_slice(&seq.to_be_bytes());
    id[9] = salt;
    Entry {
        id: EntryId(id),
        header: Header {
            circle: CIRCLE,
            author: DeviceId([author; 32]),
            seq,
            prev: None,
            epoch: Epoch(0),
            class,
            hlc: Hlc {
                wall_ms: seq,
                counter: 0,
            },
            control_head: None,
            kind: "t.k".into(),
            schema: 1,
        },
        ciphertext: vec![],
        signature: vec![sig; 64],
    }
}

fn class(b: u8) -> EntryClass {
    if b % 5 == 0 {
        EntryClass::Control
    } else {
        EntryClass::Data
    }
}

/// The note as bytes. Whatever reads, writes back to something that reads the
/// same, and a sealed note opens only for the key and the circle that sealed
/// it and only if no byte changed.
pub fn snapshot_note(data: &[u8]) {
    if let Some(again) = private::note_decode_encode(data) {
        assert_eq!(
            private::note_decode_encode(&again).as_deref(),
            Some(again.as_slice()),
            "a note that reads must write back to a note that reads the same"
        );
    }
    let suite = Suite::default();
    let mut t = Take::new(data);
    let key = [t.u8(); 32];
    // Not a note: random bytes never open.
    assert!(private::note_open(&suite.aead, &key, &CIRCLE, data).is_none());

    let marks: Vec<private::NoteMark> = (0..t.u8() % 6)
        .map(|_| {
            (
                DeviceId([t.u8(); 32]),
                t.u64(),
                EntryId([t.u8(); 32]),
                [t.u8(); 32],
            )
        })
        .collect();
    let mut want: Vec<private::NoteMark> = Vec::new();
    for m in marks.iter().rev() {
        if !want.iter().any(|w| w.0 == m.0) {
            want.push(*m);
        }
    }
    want.sort_by_key(|m| m.0);
    let sealed = private::note_seal(
        &suite.aead,
        &TestEntropy::new(u64::from(t.u8())),
        &key,
        &CIRCLE,
        &marks,
    );
    assert_eq!(
        private::note_open(&suite.aead, &key, &CIRCLE, &sealed),
        Some(want)
    );
    assert!(private::note_open(&suite.aead, &[key[0] ^ 1; 32], &CIRCLE, &sealed).is_none());
    assert!(private::note_open(&suite.aead, &key, &CircleId([8; 32]), &sealed).is_none());
    let mut hurt = sealed.clone();
    let at = usize::from(t.u16()) % hurt.len();
    hurt[at] ^= 1 << (t.u8() % 8);
    assert!(private::note_open(&suite.aead, &key, &CIRCLE, &hurt).is_none());
    assert!(private::note_open(&suite.aead, &key, &CIRCLE, &sealed[..at]).is_none());
}

/// What an open trusts, after the store was damaged. An entry skips its
/// signature check only if an honest note covers it: the note names its author,
/// the note was made from exactly this (id, signature) at this seq and before,
/// the author's chain is whole, and the entry is not a control entry. Damage to
/// the entries or to the note leaves that author checked in full.
pub fn snapshot_plan(data: &[u8]) {
    let h = Suite::default().hasher;
    let mut t = Take::new(data);
    let authors = 1 + t.u8() % 4;
    let mut honest: Vec<Entry> = Vec::new();
    for a in 0..authors {
        let n = match t.u8() % 8 {
            0 => 150 + u64::from(t.u8()),
            k => u64::from(k) * 2,
        };
        for seq in 1..=n {
            honest.push(entry(a, seq, class(t.u8()), 0, t.u8()));
        }
    }
    // The note was made when each author had this many entries: all of them, or
    // fewer, so some entries are newer than the note.
    let covered_upto: Vec<u64> = (0..authors)
        .map(|a| {
            let len = honest.iter().filter(|e| e.header.author.0[0] == a).count() as u64;
            if t.u8() % 3 == 0 { len / 2 } else { len }
        })
        .collect();
    let note_entries: Vec<Entry> = honest
        .iter()
        .filter(|e| e.header.seq <= covered_upto[usize::from(e.header.author.0[0])])
        .cloned()
        .collect();
    let honest_marks = private::note_marks(&h, &note_entries);
    let mut marks = honest_marks.clone();
    // Damage to the note itself.
    for _ in 0..t.u8() % 3 {
        if marks.is_empty() {
            break;
        }
        let i = usize::from(t.u8()) % marks.len();
        match t.u8() % 3 {
            0 => marks[i].3[usize::from(t.u8()) % 32] ^= 1 << (t.u8() % 8),
            1 => marks[i].2.0[usize::from(t.u8()) % 32] ^= 1 << (t.u8() % 8),
            _ => marks[i].1 += 1,
        }
    }
    // Two flips of one bit cancel, so ask what the marks are, not what was done.
    let note_damaged: std::collections::BTreeSet<DeviceId> = marks
        .iter()
        .zip(&honest_marks)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.0)
        .collect();
    // Damage to what is stored.
    let mut stored = honest.clone();
    for _ in 0..t.u8() % 4 {
        if stored.is_empty() {
            break;
        }
        let i = usize::from(t.u8()) % stored.len();
        match t.u8() % 7 {
            0 => stored[i].signature[usize::from(t.u8()) % 64] ^= 1,
            1 => stored[i].id.0[10] ^= 1 << (t.u8() % 8),
            2 => {
                stored.remove(i);
            }
            3 => {
                let e = stored[i].clone();
                stored.insert(i, e);
            }
            4 => {
                let j = (i + 1) % stored.len();
                stored.swap(i, j);
            }
            5 => {
                let a = stored[i].header.author.0[0];
                let next = stored.iter().filter(|e| e.header.author.0[0] == a).count() as u64 + 1;
                stored.push(entry(a, next, EntryClass::Data, 1, t.u8()));
            }
            _ => stored[i].header.class = class(t.u8()),
        }
    }
    let rules = if t.u8() % 8 == 0 {
        private::NOTE_RULES + 1
    } else {
        private::NOTE_RULES
    };
    let plan = private::note_plan(&h, rules, &CIRCLE, t.u64(), &marks, &stored, 1_000);

    if rules != private::NOTE_RULES || stored.is_empty() {
        assert!(plan.trusted.is_empty() && !plan.used_note);
        return;
    }
    assert!(plan.used_note);
    assert!(plan.next_cursor < stored.len() as u64);
    for id in &plan.trusted {
        let e = stored
            .iter()
            .find(|e| e.id.0 == *id)
            .expect("a trusted id is a stored entry");
        assert!(
            e.header.class != EntryClass::Control,
            "a control entry skipped its signature check"
        );
        let a = e.header.author;
        assert!(
            !note_damaged.contains(&a),
            "an author whose mark was damaged was trusted"
        );
        let upto = covered_upto[usize::from(a.0[0])];
        assert!(
            e.header.seq <= upto,
            "an entry newer than the note was trusted"
        );
        // The stored chain up to here is exactly what the note was made from.
        for prefix in stored
            .iter()
            .filter(|x| x.header.author == a && x.header.seq <= upto)
        {
            let was = honest
                .iter()
                .find(|x| x.header.author == a && x.header.seq == prefix.header.seq)
                .expect("an honest twin");
            assert!(
                prefix.id == was.id && prefix.signature == was.signature,
                "trusted an entry whose author's stored chain is not what was checked"
            );
        }
        let count = stored.iter().filter(|x| x.header.author == a).count() as u64;
        assert!(count >= upto, "an author with entries missing was trusted");
    }
}

/// Every signature is checked again within about `AUDIT_DIV` opens, whatever
/// the cursor was and however the circle grew since the note.
pub fn snapshot_audit(data: &[u8]) {
    let h = Suite::default().hasher;
    let mut t = Take::new(data);
    let n = 129 + u64::from(t.u16()) % 600;
    let stored: Vec<Entry> = (1..=n)
        .map(|seq| entry(0, seq, class(t.u8()), 0, t.u8()))
        .collect();
    let marks = private::note_marks(&h, &stored);
    let mut cursor = t.u64();
    let mut seen = vec![false; stored.len()];
    let mut rounds = 0;
    while seen.iter().any(|s| !s) {
        rounds += 1;
        assert!(
            rounds <= private::NOTE_AUDIT_DIV + 2,
            "{} entries were still not checked again after {} opens",
            seen.iter().filter(|s| !**s).count(),
            rounds
        );
        let p = private::note_plan(&h, private::NOTE_RULES, &CIRCLE, cursor, &marks, &stored, 1);
        assert!(p.used_note);
        for (i, e) in stored.iter().enumerate() {
            if !p.trusted.contains(&e.id.0) {
                seen[i] = true;
            }
        }
        cursor = p.next_cursor;
    }
}

// ---- pasted codes ------------------------------------------------------------

fn codes() -> &'static [(String, bool)] {
    static CODES: OnceLock<Vec<(String, bool)>> = OnceLock::new();
    CODES.get_or_init(|| {
        let h = Suite::default().hasher;
        let r = |agreement: Vec<u8>| JoinRequest {
            device: DeviceId([1; 32]),
            agreement,
            label: "farm iPad".into(),
        };
        let small = kibiina_testkit::Dev::new(2).agreement;
        let big = [&[2u8][..], &[7u8; 1216]].concat();
        let inv = Invite {
            circle: CircleId([3; 32]),
            tag: "farm".into(),
            sealed_keys: vec![(Epoch(0), vec![9; 80]), (Epoch(1), vec![8; 1193])],
        };
        vec![
            (r(small).to_code(&h), true),
            (r(big).to_code(&h), true),
            (inv.to_code(&h), false),
        ]
    })
}

/// A code that went through a phone, a chat, a word processor or an editor must
/// still read as the code it was. The bytes are a program for the damage:
/// invisible marks, quotes, line breaks, capitals, other dashes.
pub fn code_noise(data: &[u8]) {
    const NOISE: [&str; 22] = [
        " ", "\n", "\r\n", "\t", "\u{a0}", "\u{200b}", "\u{feff}", "\u{ad}", "\u{200e}", "\"", "'",
        "\u{201c}", "\u{201d}", "\u{2018}", "\u{2019}", "<", ">", "`", "\u{ab}", "\u{bb}",
        "\u{2060}", "\u{2028}",
    ];
    let h = Suite::default().hasher;
    let mut t = Take::new(data);
    let (code, is_request) = &codes()[usize::from(t.u8()) % codes().len()];
    let upper = t.u8() % 3;
    let dash = [
        "-", "\u{2010}", "\u{2011}", "\u{2013}", "\u{2014}", "\u{2212}",
    ];
    let mut noisy = String::new();
    for (i, c) in code.chars().enumerate() {
        if t.u8() % 7 == 0 {
            noisy.push_str(NOISE[usize::from(t.u8()) % NOISE.len()]);
        }
        let mut c = c;
        if c == '-' {
            noisy.push_str(dash[usize::from(t.u8()) % dash.len()]);
            continue;
        }
        if upper == 1 || (upper == 2 && i == 0) {
            c = c.to_ascii_uppercase();
        }
        noisy.push(c);
    }
    noisy.push_str(NOISE[usize::from(t.u8()) % NOISE.len()]);
    assert_eq!(clean_pasted(&noisy), clean_pasted(code));
    if *is_request {
        assert_eq!(
            JoinRequest::from_code(&h, &noisy),
            JoinRequest::from_code(&h, code),
            "a code damaged only by a phone or an editor did not read as itself"
        );
        assert!(Invite::from_code(&h, &noisy).is_err());
    } else {
        assert_eq!(Invite::from_code(&h, &noisy), Invite::from_code(&h, code));
        assert!(JoinRequest::from_code(&h, &noisy).is_err());
    }
    // Any text at all: cleaning is stable and leaves no space or capital.
    let any = String::from_utf8_lossy(data).into_owned();
    let c = clean_pasted(&any);
    assert_eq!(clean_pasted(&c), c);
    assert!(
        c.chars()
            .all(|ch| !ch.is_whitespace() && !ch.is_ascii_uppercase())
    );
}

/// A file that holds a code, in the ways editors save one.
pub fn code_file(data: &[u8]) {
    let _ = text_of_file(data);
    let s = String::from_utf8_lossy(data).into_owned();
    let units: Vec<u16> = s.encode_utf16().collect();
    let utf8_bom = [&[0xEF, 0xBB, 0xBF][..], s.as_bytes()].concat();
    let le: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(units.iter().flat_map(|u| u.to_le_bytes()))
        .collect();
    let be: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain(units.iter().flat_map(|u| u.to_be_bytes()))
        .collect();
    let want = clean_pasted(&s);
    for bytes in [s.clone().into_bytes(), utf8_bom, le, be] {
        let got = text_of_file(&bytes).expect("a file saved by an editor is text");
        assert_eq!(clean_pasted(&got), want);
    }
}
