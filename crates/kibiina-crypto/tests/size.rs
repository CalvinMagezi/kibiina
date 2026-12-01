//! Scenario S47: bytes an entry adds to a 100-byte payload. The numbers feed
//! `docs/measurements.md`. The asserts pin today's format so a change to the
//! encoding is a visible decision.

mod common;

use common::*;
use kibiina_core::codec::{encode_entry, encode_header};

#[test]
fn entry_overhead_for_a_100_byte_payload() {
    let mut w = Writer::new(1);
    w.write(1_700_000_000_000, "farm.milk_sale", &[0u8; 100]);
    let e = w.write(1_700_000_000_500, "farm.milk_sale", &[0u8; 100]);
    let alone = encode_entry(&e).len();
    let header = encode_header(&e.header).len();
    let added = alone - 100;
    println!("S47 alone: {alone} bytes on the wire, {added} added, header {header}");
    // Inside a segment (spec 05) circle, author and prev are carried once or
    // implied by order, which removes three 34-byte fields. The segment format
    // is built in M3; this is the estimate to beat the 140-byte budget with.
    let in_segment = added - 3 * 34;
    println!("S47 in a segment (estimate): {in_segment} added");
    assert!(added <= 256, "standalone budget is 256 bytes, got {added}");
    assert_eq!(
        added, 244,
        "format changed: update docs/measurements.md and spec 03"
    );
}
