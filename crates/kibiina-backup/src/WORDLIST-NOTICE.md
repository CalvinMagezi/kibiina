# About `wordlist-english.txt`

The 2048-word English list from BIP-39, taken from
`bip-0039/english.txt` in the `bitcoin/bips` repository on 2026-12-02.
SHA-256 of the file: `2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda`
(the test `the_list_is_the_one_we_recorded` checks it).

Licence: BIP-39 states "This BIP falls under the MIT License". We use only the
list. We do not use BIP-39's seed derivation or checksum, and a Kibiina phrase is
not a Bitcoin seed phrase.

Why this list: 2048 words so each word carries exactly 11 bits; the first four
letters of every word are unique, so a person can type four letters or be
understood over a bad phone line; words are plain English of 3 to 8 letters;
the list is widely printed and reviewed, and other tools can read it.
