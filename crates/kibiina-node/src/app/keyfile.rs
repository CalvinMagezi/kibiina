//! The publisher's key file (ADR-0033, ADR-0060): the working key, the keys
//! hash of the spare and the key changes so far, locked under a passphrase.
//!
//! A text file of five lines:
//!
//! ```text
//!  kibiina-app-key/3
//!  argon2id <memory KiB> <passes> <lanes>
//!  <salt, hex>
//!  <nonce, hex>
//!  <sealed secret, hex>
//! ```
//!
//! The sealed secret holds one line each for the seed, the spare's keys hash,
//! the witness rule if there is one (ADR-0063, `rule <need> <id> ...`) and
//! every change. A program from before rules calls such a file damaged.
//! Version 2 held those lines in the clear. It is read only
//! to lock it (`app key lock`), never to sign. Nothing here touches a disk.

use kibiina_core::crypto::Entropy;
use kibiina_core::hex;
use kibiina_crypto::passlock::{self, Locked};
use kibiina_crypto::recovery::Argon;

use super::keys::{KeyChange, ReleaseKey};
use super::rule::Rule;

const MAGIC: &str = "kibiina-app-key/3";
/// The same lines in the clear (before ADR-0060).
const PLAIN_MAGIC: &str = "kibiina-app-key/2";
/// From before spare keys (ADR-0044). Not read at all.
const SPARELESS_MAGIC: &str = "kibiina-app-key/1";
/// Every key file begins so.
pub const PREFIX: &str = "kibiina-app-key/";
/// A full file, with every change a key may have, is under 400 KiB.
pub const MAX_BYTES: usize = 1 << 20;

/// Fewest characters of a new passphrase (NIST SP 800-63B, for a secret that is
/// the only factor).
pub const MIN_PASSPHRASE: usize = 15;
const MIN_DISTINCT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFileError {
    NotAKeyFile,
    /// Version 1.
    BeforeSpareKeys,
    /// Version 2.
    NotLocked,
    WrongPassphraseOrChanged,
    Damaged,
}

/// Is a passphrase good enough to lock a new file with? A length and variety
/// rule only: it cannot tell a famous sentence from six random words.
pub fn check_new_passphrase(passphrase: &str) -> Result<(), &'static str> {
    // A letter with a mark can be typed as two different byte strings on two
    // computers, and the file would then never open on the second.
    if !passphrase.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err("use plain letters, numbers, spaces and punctuation");
    }
    if passphrase.len() < MIN_PASSPHRASE {
        return Err("that is too short: use at least 15 characters, such as six unrelated words");
    }
    let mut seen: Vec<u8> = passphrase.bytes().collect();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() < MIN_DISTINCT {
        return Err("that repeats too much to be hard to guess");
    }
    Ok(())
}

fn body(key: &ReleaseKey) -> String {
    let mut text = format!(
        "{}\n{}\n",
        hex::encode(key.seed()),
        hex::encode(key.spare())
    );
    if let Some(rule) = key.rule() {
        text.push_str(&format!("rule {}", rule.need()));
        for w in rule.witnesses() {
            text.push(' ');
            text.push_str(&hex::encode(w));
        }
        text.push('\n');
    }
    for c in key.changes() {
        text.push_str(&hex::encode(&c.encode()));
        text.push('\n');
    }
    text
}

fn parse_rule(line: &str) -> Option<Rule> {
    let mut words = line.split_whitespace().skip(1);
    let need = words.next()?.parse().ok()?;
    let witnesses = words
        .map(|w| hex::decode_array::<32>(w).ok())
        .collect::<Option<Vec<_>>>()?;
    Rule::new(need, witnesses).ok()
}

/// The changes must be signed and lead, one to the next, to `fingerprint`.
pub fn leads_to(changes: &[KeyChange], fingerprint: [u8; 32]) -> bool {
    changes.iter().all(KeyChange::verify)
        && changes.windows(2).all(|w| w[0].to_pin() == w[1].from_pin())
        && changes.last().is_none_or(|c| c.to_pin() == fingerprint)
}

fn parse_body<'a>(mut lines: impl Iterator<Item = &'a str>) -> Result<ReleaseKey, KeyFileError> {
    use KeyFileError::Damaged;
    let mut hash = || hex::decode_array::<32>(lines.next()?.trim()).ok();
    let seed = hash().ok_or(Damaged)?;
    let spare = hash().ok_or(Damaged)?;
    let mut lines = lines.peekable();
    let rule = match lines.next_if(|l| l.starts_with("rule ")) {
        Some(line) => Some(parse_rule(line).ok_or(Damaged)?),
        None => None,
    };
    let changes = lines
        .filter(|l| !l.trim().is_empty())
        .map(|l| KeyChange::decode(&hex::decode(l.trim()).ok()?).ok())
        .collect::<Option<Vec<_>>>()
        .ok_or(Damaged)?;
    let key = ReleaseKey::new(seed, spare, changes).with_rule(rule);
    leads_to(key.changes(), key.identity().fingerprint())
        .then_some(key)
        .ok_or(Damaged)
}

/// The text of a new key file. `None` only for a cost out of range. The caller
/// checks the passphrase first ([`check_new_passphrase`]).
pub fn lock(
    key: &ReleaseKey,
    passphrase: &str,
    cost: Argon,
    entropy: &dyn Entropy,
) -> Option<String> {
    let l = passlock::lock(
        passphrase.as_bytes(),
        MAGIC.as_bytes(),
        body(key).as_bytes(),
        cost,
        entropy,
    )?;
    Some(format!(
        "{MAGIC}\nargon2id {} {} {}\n{}\n{}\n{}\n",
        l.cost.m_kib,
        l.cost.t,
        l.cost.p,
        hex::encode(&l.salt),
        hex::encode(&l.nonce),
        hex::encode(&l.sealed)
    ))
}

fn text(bytes: &[u8]) -> Result<&str, KeyFileError> {
    if bytes.len() > MAX_BYTES {
        return Err(KeyFileError::Damaged);
    }
    std::str::from_utf8(bytes).map_err(|_| KeyFileError::NotAKeyFile)
}

fn locked(bytes: &[u8]) -> Result<Locked, KeyFileError> {
    use KeyFileError::Damaged;
    let mut lines = text(bytes)?.lines();
    match lines.next() {
        Some(MAGIC) => {}
        Some(PLAIN_MAGIC) => return Err(KeyFileError::NotLocked),
        Some(SPARELESS_MAGIC) => return Err(KeyFileError::BeforeSpareKeys),
        _ => return Err(KeyFileError::NotAKeyFile),
    }
    let mut next = || lines.next().map(str::trim).ok_or(Damaged);
    let mut words = next()?.split(' ');
    if words.next() != Some("argon2id") {
        return Err(Damaged);
    }
    let mut number = || {
        words
            .next()
            .and_then(|w| w.parse::<u32>().ok())
            .ok_or(Damaged)
    };
    let cost = Argon {
        m_kib: number()?,
        t: number()?,
        p: number()?,
    };
    if words.next().is_some() || !passlock::cost_ok(cost) {
        return Err(Damaged);
    }
    let salt = hex::decode_array(next()?).map_err(|_| Damaged)?;
    let nonce = hex::decode_array(next()?).map_err(|_| Damaged)?;
    let sealed = hex::decode(next()?).map_err(|_| Damaged)?;
    if lines.any(|l| !l.trim().is_empty()) {
        return Err(Damaged);
    }
    Ok(Locked {
        cost,
        salt,
        nonce,
        sealed,
    })
}

/// Would this file open, given the right passphrase? Say what is wrong with it
/// before a person is asked to type one.
pub fn check_locked(bytes: &[u8]) -> Result<(), KeyFileError> {
    locked(bytes).map(|_| ())
}

/// The key in a locked file.
pub fn open(bytes: &[u8], passphrase: &str) -> Result<ReleaseKey, KeyFileError> {
    let l = locked(bytes)?;
    let plain = passlock::open(passphrase.as_bytes(), MAGIC.as_bytes(), &l)
        .ok_or(KeyFileError::WrongPassphraseOrChanged)?;
    let plain = String::from_utf8(plain).map_err(|_| KeyFileError::Damaged)?;
    parse_body(plain.lines())
}

/// The key in a version 2 file, which had no lock. Only to lock it.
pub fn read_unlocked(bytes: &[u8]) -> Result<ReleaseKey, KeyFileError> {
    let mut lines = text(bytes)?.lines();
    if lines.next() != Some(PLAIN_MAGIC) {
        return Err(KeyFileError::NotAKeyFile);
    }
    parse_body(lines)
}

#[cfg(test)]
mod tests {
    use super::super::keys::SpareKey;
    use super::*;
    use kibiina_crypto::OsEntropy;
    use kibiina_crypto::recovery::TEST_ONLY_WEAK;

    const PASS: &str = "six throwaway words for a test";

    fn key() -> ReleaseKey {
        let old = ReleaseKey::new(
            [1; 32],
            SpareKey::from_seed([2; 32]).keys_hash(),
            Vec::new(),
        );
        let next = SpareKey::from_seed([3; 32]).keys_hash();
        let change = KeyChange::sign(
            &SpareKey::from_seed([2; 32]),
            old.identity().keys_hash(),
            next,
            &[("dairy".into(), 4)],
            &OsEntropy,
        )
        .unwrap();
        ReleaseKey::from_spare(&SpareKey::from_seed([2; 32]), next, vec![change])
    }

    fn file() -> String {
        lock(&key(), PASS, TEST_ONLY_WEAK, &OsEntropy).unwrap()
    }

    fn plain(magic: &str) -> String {
        format!("{magic}\n{}", body(&key()))
    }

    fn why(r: Result<ReleaseKey, KeyFileError>) -> KeyFileError {
        match r {
            Ok(_) => panic!("it opened"),
            Err(e) => e,
        }
    }

    #[test]
    fn a_locked_file_gives_back_the_key_and_shows_none_of_it() {
        let k = key();
        let f = lock(&k, PASS, TEST_ONLY_WEAK, &OsEntropy).unwrap();
        let back = open(f.as_bytes(), PASS).unwrap();
        assert_eq!(back.seed(), k.seed());
        assert_eq!(back.spare(), k.spare());
        assert_eq!(back.changes(), k.changes());
        for secret in [hex::encode(k.seed()), hex::encode(k.spare())] {
            assert!(!f.contains(&secret));
        }
        // Moved through a Windows machine it still opens.
        assert!(open(f.replace('\n', "\r\n").as_bytes(), PASS).is_ok());
    }

    #[test]
    fn the_witness_rule_is_kept_with_the_key() {
        let rule = Rule::new(1, vec![[7; 32], [8; 32]]).unwrap();
        let spare = SpareKey::from_seed([2; 32]).keys_hash();
        let k = ReleaseKey::new([1; 32], spare, Vec::new()).with_rule(Some(rule));
        let f = lock(&k, PASS, TEST_ONLY_WEAK, &OsEntropy).unwrap();
        let back = open(f.as_bytes(), PASS).unwrap();
        assert_eq!(back.rule(), k.rule());
        assert_eq!(back.identity().fingerprint(), k.identity().fingerprint());
        // A damaged rule is refused, never dropped.
        let bad = format!("{PLAIN_MAGIC}\n{}", body(&k).replace("rule 1", "rule 3"));
        assert!(read_unlocked(bad.as_bytes()).is_err());
    }

    #[test]
    fn a_wrong_passphrase_or_a_changed_byte_does_not_open() {
        let f = file();
        assert_eq!(
            why(open(f.as_bytes(), "six throwaway words for a tesT")),
            KeyFileError::WrongPassphraseOrChanged
        );
        let lines: Vec<&str> = f.lines().collect();
        for n in 2..5 {
            let mut bad: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            let first = if bad[n].starts_with('0') { "1" } else { "0" };
            bad[n].replace_range(0..1, first);
            assert_eq!(
                why(open(bad.join("\n").as_bytes(), PASS)),
                KeyFileError::WrongPassphraseOrChanged,
                "line {n}"
            );
        }
    }

    #[test]
    fn old_files_are_named_and_never_used_to_sign() {
        let two = plain(PLAIN_MAGIC);
        assert_eq!(why(open(two.as_bytes(), PASS)), KeyFileError::NotLocked);
        assert_eq!(check_locked(two.as_bytes()), Err(KeyFileError::NotLocked));
        assert_eq!(read_unlocked(two.as_bytes()).unwrap().seed(), key().seed());
        let one = plain(SPARELESS_MAGIC);
        assert_eq!(
            why(open(one.as_bytes(), PASS)),
            KeyFileError::BeforeSpareKeys
        );
        assert!(read_unlocked(one.as_bytes()).is_err());
        assert!(read_unlocked(file().as_bytes()).is_err());
    }

    #[test]
    fn junk_cut_and_greedy_files_are_refused_without_work() {
        let f = file();
        // Never a panic, never a key. A cut inside the sealed line can still look
        // like a file, so it is the opening that must fail.
        for cut in (0..f.len() - 2).step_by(499) {
            assert!(open(&f.as_bytes()[..cut], PASS).is_err(), "cut at {cut}");
        }
        let greedy = f.replacen(
            &format!("argon2id {}", TEST_ONLY_WEAK.m_kib),
            "argon2id 4294967295",
            1,
        );
        assert_eq!(check_locked(greedy.as_bytes()), Err(KeyFileError::Damaged));
        assert_eq!(
            check_locked(format!("{f}more\n").as_bytes()),
            Err(KeyFileError::Damaged)
        );
        assert_eq!(check_locked(b"\xff\xfe"), Err(KeyFileError::NotAKeyFile));
        assert_eq!(
            check_locked(&vec![b'a'; MAX_BYTES + 1]),
            Err(KeyFileError::Damaged)
        );
    }

    #[test]
    fn a_weak_passphrase_is_not_accepted_for_a_new_file() {
        for bad in [
            "",
            "short one",
            "aaaaaaaaaaaaaaaaaaaa",
            "abababababababababab",
        ] {
            assert!(check_new_passphrase(bad).is_err(), "{bad:?}");
        }
        assert!(check_new_passphrase("olutalo lw'ekibiina ŋŋaana").is_err());
        assert!(check_new_passphrase(PASS).is_ok());
    }
}
