#!/usr/bin/env node
// Write release.json (the sha256 of every file, and a version made from them)
// and release.sig (an Ed25519 signature over release.json) into a build folder,
// and put the version into the service worker. Usage:
//   node scripts/sign-release.mjs <dist folder> <private key pem> <sw template>
import { createHash, createPrivateKey, sign } from "node:crypto";
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const [dist, keyPath, swTemplate] = process.argv.slice(2);
const sha = (b) => createHash("sha256").update(b).digest("hex");
const walk = (d) => readdirSync(d).flatMap((n) => (statSync(join(d, n)).isDirectory() ? walk(join(d, n)) : [join(d, n)]));

// The version depends on every file except the worker, which carries it.
const others = walk(dist).filter((f) => !["release.json", "release.sig", "sw.js"].includes(relative(dist, f)));
const version = sha(Buffer.concat(others.sort().map((f) => Buffer.from(sha(readFileSync(f)))))).slice(0, 16);
writeFileSync(join(dist, "sw.js"), readFileSync(swTemplate, "utf8").replace("__VERSION__", version));

const files = {};
for (const f of walk(dist).sort()) {
  const name = relative(dist, f);
  if (name === "release.json" || name === "release.sig") continue;
  files[name] = sha(readFileSync(f));
}
const manifest = Buffer.from(JSON.stringify({ version, files }, null, 1));
writeFileSync(join(dist, "release.json"), manifest);
writeFileSync(join(dist, "release.sig"), sign(null, manifest, createPrivateKey(readFileSync(keyPath))));
console.log(`release ${version}: ${Object.keys(files).length} files, signed`);
