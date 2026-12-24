// What `kibiina app serve` does in a real browser (docs/APP_DELIVERY.md):
// a page on 127.0.0.1 is a secure context, the served worker opens the app
// with the server stopped, an update never mixes two versions in one page, and
// a version that does not start is put aside by itself (ADR-0048).
// Opt-in: needs Playwright and a browser (a cloud session has both).
//
//   node scripts/lab/app-browser-check.mjs [path to the kibiina command]
//
// Touches only a temporary folder. Prints one line per check and exits 1 on a
// failure.
import { spawn, execFileSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, readFileSync, mkdirSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';

const K = process.argv[2] || 'target/debug/kibiina';
const { chromium } = createRequire(import.meta.url)('playwright');
const T = mkdtempSync(join(tmpdir(), 'kibiina-browser-'));
const HOME = join(T, 'h');
const PORT = 18799;
const URL_ = `http://127.0.0.1:${PORT}/`;
const trial = join(HOME, 'apps', 'probe', 'trial');
const sleep = (ms) => new Promise(r => setTimeout(r, ms));

// The throwaway key is locked like any other (ADR-0060).
const PASS = 'throwaway lab key, not a secret\n';
const run = (...a) => execFileSync(K, a, { encoding: 'utf8', input: ['key', 'pack'].includes(a[1]) ? PASS : '' });
run('app', 'key', 'new', join(T, 'k'));
const fp = run('app', 'key', 'show', join(T, 'k')).trim();

// An inline script would be refused by the page policy on purpose (G-241).
function release(version, script) {
  const site = join(T, `site${version}`);
  mkdirSync(site);
  writeFileSync(join(site, 'index.html'),
    '<!doctype html><title>t</title><p id=v>blank</p>' +
    '<script src=/kibiina-start.js data-confirms-start></script><script src=app.js></script>');
  writeFileSync(join(site, 'app.js'), script);
  const file = join(T, `v${version}.kibapp`);
  run('app', 'pack', site, '--app', 'probe', '--version', String(version), '--key', join(T, 'k'), '--out', file);
  run('app', 'install', file, '--pin', fp, '--home', HOME);
}
const good = (n) => `document.getElementById("v").textContent = "version ${n}"; window.kibiinaStarted();`;
const serve = async () => {
  const s = spawn(K, ['app', 'serve', '--app', 'probe', '--port', String(PORT), '--home', HOME], { stdio: 'ignore' });
  await sleep(800);
  return s;
};

let bad = 0;
const say = (ok, what) => { console.log((ok ? 'ok     ' : 'FAILED ') + what); if (!ok) bad++; };

release(1, good(1));
let server = await serve();
const browser = await chromium.launch({ args: ['--no-sandbox'] });
try {
  const ctx = await browser.newContext();
  const shown = async (page) => (await page.textContent('#v'));
  // Open the app as a person would, after closing it.
  const open = async () => {
    const page = await ctx.newPage();
    await page.goto(URL_);
    await sleep(600);
    return page;
  };
  // Wait for a new worker to have kept its whole set.
  const settle = (page) => page.evaluate(async () => {
    const r = await navigator.serviceWorker.ready;
    await r.update().catch(() => {});
    for (let i = 0; i < 100 && r.installing; i++) await new Promise(x => setTimeout(x, 100));
  });
  // The next opening counts, as if the last one was long ago.
  const age = () => {
    if (existsSync(trial)) writeFileSync(trial, readFileSync(trial, 'utf8').replace(/^last .*$/m, 'last 1'));
  };

  let page = await open();
  say(await page.evaluate(() => window.isSecureContext), 'http://127.0.0.1 is a secure context');
  say(await page.evaluate(() => !!navigator.serviceWorker && !!crypto.subtle), 'service workers and crypto.subtle exist');
  await settle(page);
  say(await page.evaluate(() => navigator.serviceWorker.ready.then(r => !!r.active)), 'the served worker is active');
  server.kill();
  await sleep(400);
  await page.reload();
  say((await shown(page)) === 'version 1', 'with the server stopped the app still opens');

  server = await serve();
  release(2, good(2));
  await page.reload();
  await settle(page);
  say((await shown(page)) === 'version 1', 'an open app keeps its version while an update lands');
  const late = await page.evaluate(() => fetch('/app.js').then(r => r.text()));
  say(late.includes('version 1'), 'a file it asks for later is from that version too');
  await page.close();
  await sleep(500);
  page = await open();
  say((await shown(page)) === 'version 2', 'opened again, the whole app is the new version');
  say(readFileSync(trial, 'utf8').includes('result started'), 'the new version said it started');

  release(3, 'throw new Error("this release cannot start");');
  await page.reload();
  await settle(page);
  await page.close();
  await sleep(500);
  const seen = [];
  for (let i = 0; i < 6 && seen.at(-1) !== 'version 2'; i++) {
    age();
    page = await open();
    seen.push(await shown(page));
    await settle(page);
    await page.close();
    await sleep(500);
  }
  console.log('       openings after the broken update showed: ' + seen.join(', '));
  say(seen.includes('blank') && seen.at(-1) === 'version 2', 'a version that does not start is put aside and the one before comes back');
  const status = run('app', 'status', '--home', HOME);
  say(status.includes('version 3 did not start'), 'app status says which version did not start');
} finally {
  await browser.close();
  server.kill();
  rmSync(T, { recursive: true, force: true });
}
process.exit(bad ? 1 : 0);
