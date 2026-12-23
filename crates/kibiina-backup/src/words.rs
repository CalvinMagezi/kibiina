//! The recovery phrase: eight words from a list of 2048, 11 bits each, 88 bits
//! in all (Q2, spec 06). The words are the secret. This module only turns bits
//! into words and back. Turning words into keys is `kibiina-crypto`. The same
//! list holds a publisher's spare key as 24 words (ADR-0044).

/// The list, one word per line, sorted.
const LIST: &str = include_str!("wordlist-english.txt");

/// Words in a phrase.
pub const PHRASE_WORDS: usize = 8;
/// Bits in a phrase: eight words of 11 bits.
pub const PHRASE_BITS: usize = PHRASE_WORDS * 11;
/// Bytes of entropy a phrase holds.
pub const PHRASE_BYTES: usize = PHRASE_BITS / 8;

fn list() -> Vec<&'static str> {
    LIST.lines().collect()
}

/// Every word of the list, in order, for a screen that offers suggestions as
/// a person types.
pub fn all() -> Vec<&'static str> {
    list()
}

/// Words that hold a publisher's spare key (ADR-0044): 256 bits of key and 8
/// bits that catch a wrong word.
pub const KEY_WORDS: usize = 24;
/// Bytes that [`KEY_WORDS`] words hold.
pub const KEY_BYTES: usize = KEY_WORDS * 11 / 8;

/// Why a phrase was refused. Never says which word is *right*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhraseError {
    /// Wrong number of words.
    Count { want: usize, got: usize },
    /// A word that is not in the list. `position` counts from 1.
    Unknown { position: usize },
}

impl core::fmt::Display for PhraseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PhraseError::Count { want, got } => {
                write!(f, "the phrase has {want} words, not {got}")
            }
            PhraseError::Unknown { position } => {
                write!(
                    f,
                    "word {position} is not in the word list: check how it is spelled"
                )
            }
        }
    }
}

impl std::error::Error for PhraseError {}

/// Eight words for 11 bytes of entropy. Only the first 88 bits are used.
pub fn encode(entropy: &[u8; PHRASE_BYTES]) -> Vec<&'static str> {
    words_for(entropy)
}

/// 24 words for the 33 bytes of a spare key.
pub fn encode_key(bytes: &[u8; KEY_BYTES]) -> Vec<&'static str> {
    words_for(bytes)
}

fn words_for(entropy: &[u8]) -> Vec<&'static str> {
    let list = list();
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut out = Vec::with_capacity(entropy.len() * 8 / 11);
    for &b in entropy {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 11 {
            out.push(list[((acc >> (bits - 11)) & 0x7ff) as usize]);
            bits -= 11;
        }
        acc &= (1 << bits) - 1;
    }
    out
}

/// Read a phrase typed by a person: any case, any spacing, a word may be
/// shortened to its first four letters (they are unique in the list).
pub fn decode(text: &str) -> Result<[u8; PHRASE_BYTES], PhraseError> {
    let mut out = [0u8; PHRASE_BYTES];
    bytes_for(text, PHRASE_WORDS, &mut out)?;
    Ok(out)
}

/// Read the 24 words of a spare key, typed as forgivingly as [`decode`]. The
/// check byte is the caller's to judge.
pub fn decode_key(text: &str) -> Result<[u8; KEY_BYTES], PhraseError> {
    let mut out = [0u8; KEY_BYTES];
    bytes_for(text, KEY_WORDS, &mut out)?;
    Ok(out)
}

/// `out` holds exactly `want * 11` bits.
fn bytes_for(text: &str, want: usize, out: &mut [u8]) -> Result<(), PhraseError> {
    let list = list();
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == '-')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.len() != want {
        return Err(PhraseError::Count {
            want,
            got: words.len(),
        });
    }
    let (mut acc, mut bits, mut at) = (0u32, 0, 0);
    for (i, w) in words.iter().enumerate() {
        let idx = list
            .binary_search(&w.as_str())
            .ok()
            .or_else(|| {
                // A four-letter start, when it names exactly one word.
                (w.len() == 4).then(|| {
                    let hits: Vec<usize> = list
                        .iter()
                        .enumerate()
                        .filter(|(_, x)| x.starts_with(w.as_str()))
                        .map(|(i, _)| i)
                        .collect();
                    (hits.len() == 1).then(|| hits[0])
                })?
            })
            .ok_or(PhraseError::Unknown { position: i + 1 })?;
        acc = (acc << 11) | idx as u32;
        bits += 11;
        while bits >= 8 {
            out[at] = (acc >> (bits - 8)) as u8;
            at += 1;
            bits -= 8;
        }
        acc &= (1 << bits) - 1;
    }
    Ok(())
}

/// The words as one line, the form that feeds key derivation: lower case,
/// single spaces, full words. The same phrase always gives the same text.
pub fn canonical(entropy: &[u8; PHRASE_BYTES]) -> String {
    encode(entropy).join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_the_one_we_recorded() {
        // Recorded in WORDLIST-NOTICE.md. A changed list would change every phrase.
        let l = list();
        assert_eq!(l.len(), 2048);
        let mut sorted = l.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, l);
        let mut prefixes: Vec<&str> = l.iter().map(|w| &w[..4.min(w.len())]).collect();
        prefixes.sort_unstable();
        prefixes.dedup();
        assert_eq!(prefixes.len(), 2048, "first four letters are unique");
        assert!(l.iter().all(|w| (3..=8).contains(&w.len())));
    }

    #[test]
    fn round_trip_and_known_answer() {
        assert_eq!(
            canonical(&[0; 11]),
            "abandon abandon abandon abandon abandon abandon abandon abandon"
        );
        let e = [
            0x5a, 0xc3, 0x00, 0xff, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde,
        ];
        let words = canonical(&e);
        assert_eq!(decode(&words).unwrap(), e);
        assert_eq!(words.split(' ').count(), PHRASE_WORDS);
    }

    #[test]
    fn typing_is_forgiving_but_a_wrong_word_is_named_by_position() {
        let e = [7u8; 11];
        let words = canonical(&e);
        let messy = format!("  {}  ", words.to_uppercase().replace(' ', ",\n"));
        assert_eq!(decode(&messy).unwrap(), e);
        let short: Vec<String> = words
            .split(' ')
            .map(|w| w[..4.min(w.len())].to_string())
            .collect();
        assert_eq!(decode(&short.join(" ")).unwrap(), e);
        let mut w: Vec<&str> = words.split(' ').collect();
        w[2] = "zzzz";
        assert_eq!(
            decode(&w.join(" ")),
            Err(PhraseError::Unknown { position: 3 })
        );
        assert_eq!(
            decode("one two"),
            Err(PhraseError::Count { want: 8, got: 2 })
        );
        assert!(decode("").is_err());
    }

    #[test]
    fn twenty_four_words_hold_33_bytes() {
        let bytes: [u8; KEY_BYTES] = core::array::from_fn(|i| (i * 97 + 13) as u8);
        let words = encode_key(&bytes);
        assert_eq!(words.len(), KEY_WORDS);
        assert_eq!(decode_key(&words.join(" ")), Ok(bytes));
        let short: Vec<&str> = words.iter().map(|w| &w[..4.min(w.len())]).collect();
        assert_eq!(decode_key(&short.join("-")), Ok(bytes));
        assert_eq!(
            decode_key(&words[..8].join(" ")),
            Err(PhraseError::Count { want: 24, got: 8 })
        );
    }

    #[test]
    fn eight_words_are_88_bits() {
        assert_eq!(PHRASE_BITS, 88);
        assert!((crate::entropy_bits(PHRASE_WORDS as u32, 2048) - 88.0).abs() < 1e-9);
    }
}
