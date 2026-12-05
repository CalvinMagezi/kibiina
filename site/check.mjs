#!/usr/bin/env node
// Gate for the explainer page. No dependencies.
//   node site/check.mjs           check only (the script hash, the size budget, no outside requests, plain words)
//   node site/check.mjs --stamp   rewrite the Content-Security-Policy hashes after an edit
import { readFileSync, writeFileSync, readdirSync, statSync } from "node:fs";
import { createHash } from "node:crypto";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const dir = dirname(fileURLToPath(import.meta.url));
const file = join(dir, "index.html");
const BUDGET = { raw: 72 * 1024, gzip: 32 * 1024, pictures: 200 * 1024, video: 2.5 * 1024 * 1024 }; // bytes. A year of farm records is 4.67 MB, so a page that costs 1 percent of that is the ceiling.

let html = readFileSync(file, "utf8");
const grab = (tag) => {
  const m = html.match(new RegExp(`<${tag}>([\\s\\S]*?)</${tag}>`));
  if (!m) throw new Error(`no inline <${tag}>`);
  return m[1];
};
const hash = (s) => "sha256-" + createHash("sha256").update(s, "utf8").digest("base64");
const want = { script: hash(grab("script")), style: hash(grab("style")) };

if (process.argv.includes("--stamp")) {
  html = html
    .replace(/script-src 'sha256-[^']*'/, `script-src '${want.script}'`)
    .replace(/style-src 'sha256-[^']*'/, `style-src '${want.style}'`);
  writeFileSync(file, html);
  console.log("site: stamped the policy hashes");
}

const problems = [];
const csp = html.match(/http-equiv="Content-Security-Policy" content="([^"]*)"/)?.[1] ?? "";
if (!csp.includes(`script-src '${want.script}'`)) problems.push("script hash does not match the policy (run with --stamp)");
if (!csp.includes(`style-src '${want.style}'`)) problems.push("style hash does not match the policy (run with --stamp)");
if (!/default-src 'none'/.test(csp)) problems.push("policy must start from default-src 'none'");

const body = html.replace(/<style>[\s\S]*?<\/style>/, "").replace(/<link rel="icon"[^>]*>/, "");
const urls = [...body.matchAll(/(?:src|href|action)="(https?:)?\/\/[^"]*"/g)].map((m) => m[0]);
if (urls.length) problems.push("outside requests: " + urls.join(", "));
if (/\sstyle="/.test(html)) problems.push("inline style attribute (the policy blocks it)");

const visible = body.replace(/<script>[\s\S]*?<\/script>/, "").replace(/<svg[\s\S]*?<\/svg>/g, "").replace(/<[^>]+>/g, " ");
if (/[—–]/.test(visible + grab("script"))) problems.push("dash character in the text; use a comma, colon, period or brackets");
const stock = visible.match(/\b(delve|leverag\w*|robust|seamless\w*|cutting-edge|elevate|unleash|supercharge)\b/i);
if (stock) problems.push(`stock word: ${stock[0]}`);

const raw = Buffer.byteLength(html);
const gz = gzipSync(html, { level: 9 }).length;
if (raw > BUDGET.raw) problems.push(`raw size ${raw} over budget ${BUDGET.raw}`);
if (gz > BUDGET.gzip) problems.push(`gzip size ${gz} over budget ${BUDGET.gzip}`);

const media = join(dir, "media");
const pictures = readdirSync(media).filter((f) => /\.(webp|jpg)$/.test(f));
const pictureBytes = pictures.reduce((sum, f) => sum + statSync(join(media, f)).size, 0);
if (pictureBytes > BUDGET.pictures) problems.push(`pictures ${pictureBytes} over budget ${BUDGET.pictures}`);
const videoBytes = readdirSync(media).filter((f) => f.endsWith(".mp4")).reduce((sum, f) => sum + statSync(join(media, f)).size, 0);
if (videoBytes > BUDGET.video) problems.push(`video ${videoBytes} over budget ${BUDGET.video}`);
const present = readdirSync(media);
for (const [, f] of html.matchAll(/(?:src|poster|href)="media\/([^"]+)"/g)) {
  if (!present.includes(f)) problems.push(`missing media file: ${f}`);
}

console.log(`site: ${(raw / 1024).toFixed(1)} KB raw, ${(gz / 1024).toFixed(1)} KB gzipped (budget ${BUDGET.raw / 1024} and ${BUDGET.gzip / 1024})`);
if (problems.length) {
  console.error(problems.map((p) => "site: " + p).join("\n"));
  process.exit(1);
}
console.log("site: clean");
