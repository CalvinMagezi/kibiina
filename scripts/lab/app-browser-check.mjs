// Is a page served by `kibiina app serve` on 127.0.0.1 a secure context, and
// does a service worker work from it, even after the server is stopped?
// Opt-in: needs Playwright and a browser (a cloud session has both).
//
//   node scripts/lab/app-browser-check.mjs [path to the kibiina command]
//
// Touches only a temporary folder. Prints one line per check and exits 1 on a
// failure. This is the check behind docs/APP_DELIVERY.md, "The secure context".
import { spawn, execFileSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';

const K = process.argv[2] || 'target/debug/kibiina';
const { chromium } = createRequire(import.meta.url)('playwright');
const T = mkdtempSync(join(tmpdir(), 'kibiina-browser-'));
const site = join(T, 'site');
mkdirSync(site);
writeFileSync(join(site, 'index.html'),
  '<!doctype html><title>t</title><p id=v>version one</p><script src=reg.js></script>');
// An inline script would be refused by the page policy on purpose (G-241).
writeFileSync(join(site, 'reg.js'),
  'navigator.serviceWorker.register("sw.js").catch(e=>{document.title="sw failed: "+e})');
writeFileSync(join(site, 'sw.js'),
  'self.addEventListener("install",e=>e.waitUntil(caches.open("c").then(c=>c.addAll(["/","/index.html"]))));' +
  'self.addEventListener("activate",e=>e.waitUntil(self.clients.claim()));' +
  'self.addEventListener("fetch",e=>e.respondWith(caches.match(e.request).then(r=>r||fetch(e.request))));');
const run = (...a) => execFileSync(K, [...a, '--home', join(T, 'h')], { encoding: 'utf8' });
run('app', 'key', 'new', join(T, 'k')).length;
execFileSync(K, ['app', 'pack', site, '--app', 'probe', '--version', '1', '--key', join(T, 'k'), '--out', join(T, 'p.kibapp')]);
const fp = execFileSync(K, ['app', 'key', 'show', join(T, 'k')], { encoding: 'utf8' }).trim();
run('app', 'install', join(T, 'p.kibapp'), '--pin', fp);
const PORT = 18799;
const server = spawn(K, ['app', 'serve', '--app', 'probe', '--port', String(PORT), '--home', join(T, 'h')], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 800));

let bad = 0;
const say = (ok, what) => { console.log((ok ? 'ok     ' : 'FAILED ') + what); if (!ok) bad++; };
const browser = await chromium.launch({ args: ['--no-sandbox'] });
try {
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  await page.goto(`http://127.0.0.1:${PORT}/`);
  say(await page.evaluate(() => window.isSecureContext), 'http://127.0.0.1 is a secure context');
  say(await page.evaluate(() => !!navigator.serviceWorker && !!crypto.subtle), 'service workers and crypto.subtle exist');
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  say(await page.evaluate(() => navigator.serviceWorker.ready.then(r => !!r.active)), 'the service worker is active');
  say((await page.title()) === 't', 'the page loaded without a worker error');
  // The server goes away (no signal, no process). The page still opens.
  server.kill();
  await new Promise(r => setTimeout(r, 500));
  await page.reload();
  say((await page.textContent('#v')) === 'version one', 'after the server is stopped the installed page still opens from its worker');
} finally {
  await browser.close();
  server.kill();
  rmSync(T, { recursive: true, force: true });
}
process.exit(bad ? 1 : 0);
