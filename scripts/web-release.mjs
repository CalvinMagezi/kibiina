#!/usr/bin/env node
// Make the feed a browser's guard reads (ADR-0061) from a carried release made
// by `kibiina app pack`: the signed release and the publisher's key changes,
// with the file bytes left out, because the host serves each file by itself.
//   node scripts/web-release.mjs <file.kibapp> <release.kib>
import { readFileSync, writeFileSync } from "node:fs";

const [input, output] = process.argv.slice(2);
const data = readFileSync(input);
let at = 0;

/** The head of one CBOR item: its kind and its length or value. */
function head() {
  const first = data[at++];
  const kind = first >> 5;
  const small = first & 31;
  if (small < 24) return [kind, small];
  if (small > 27) throw new Error("not a release file");
  const size = 1 << (small - 24);
  let n = 0;
  for (let i = 0; i < size; i++) n = n * 256 + data[at++];
  return [kind, n];
}
function expect(kind) {
  const [got, n] = head();
  if (got !== kind || at > data.length) throw new Error("not a release file");
  return n;
}
const TEXT = 3;
const BYTES = 2;
const ARRAY = 4;

/** Step over one string. (`at += expect()` would add to the old `at`.) */
function skip(kind) {
  const n = expect(kind);
  at += n;
}

if (expect(ARRAY) !== 4) throw new Error("not a release file");
skip(TEXT); // the name of the format
skip(BYTES); // the signed release
for (let i = expect(ARRAY); i > 0; i--) skip(BYTES); // key changes
const filesStart = at;
for (let i = expect(ARRAY); i > 0; i--) skip(BYTES);
if (at !== data.length) throw new Error("not a release file");
// 0x80 is an empty array: no files travel in the feed.
writeFileSync(output, Buffer.concat([data.subarray(0, filesStart), Buffer.from([0x80])]));
