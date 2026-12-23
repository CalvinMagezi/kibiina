// Shared by the browser scenarios: start a blind store and the app, and drive
// the page the way a person would.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");
const here = dirname(fileURLToPath(import.meta.url));
export const root = join(here, "..", "..", "..");

export async function startEnv(storePort, appPort) {
  const env = {
    APP: `http://127.0.0.1:${appPort}/`,
    STORE: `http://127.0.0.1:${storePort}`,
    storeDir: mkdtempSync(join(tmpdir(), "kibiina-web-store-")),
    servers: [],
    browser: null,
  };
  const serve = (script, args) => env.servers.push(spawn("node", [join(root, "tools", script), ...args], { stdio: "ignore" }));
  serve("blind-server.mjs", ["--dir", env.storeDir, "--port", String(storePort)]);
  serve("static-server.mjs", [join(root, "examples", "ledger-pwa", "dist"), String(appPort)]);
  for (const url of [`${env.STORE}/?list=`, env.APP]) {
    for (let i = 0; ; i++) {
      try {
        await fetch(url);
        break;
      } catch {
        if (i > 50) throw new Error(`${url} did not start`);
        await new Promise((r) => setTimeout(r, 100));
      }
    }
  }
  env.browser = await chromium.launch();
  env.stop = async () => {
    await env.browser?.close();
    env.servers.forEach((x) => x.kill());
    rmSync(env.storeDir, { recursive: true, force: true });
  };
  /** A fresh device: its own context, so its own database. */
  env.device = async (name) => {
    const context = await env.browser.newContext({ serviceWorkers: "allow" });
    await context.addInitScript((label) => localStorage.setItem("kibiina.label", label), name);
    const page = await context.newPage();
    page.on("pageerror", (e) => console.error(`[${name}] page error:`, e.message));
    const seen = watch(page);
    await page.goto(`${env.APP}?store=${encodeURIComponent(env.STORE)}`);
    await page.waitForFunction(() => window.__kibiina);
    return { name, context, page, seen };
  };
  return env;
}

/** Remember what a page said and which requests it is still waiting for (G-347, G-483). */
function watch(page) {
  const lines = [];
  const open = new Map();
  const note = (line) => lines.push(line) > 20 && lines.shift();
  page.on("console", (m) => note(`console ${m.type()}: ${m.text()}`));
  page.on("pageerror", (e) => note(`page error: ${e.message}`));
  page.on("request", (r) => open.set(r, `${r.method()} ${r.url()}`));
  page.on("requestfinished", (r) => open.delete(r));
  page.on("requestfailed", (r) => {
    note(`request failed: ${r.method()} ${r.url()} ${r.failure()?.errorText}`);
    open.delete(r);
  });
  return { lines, open };
}

/**
 * Wait for something on a device's page. A loaded CI runner can take a while:
 * wait long, and fail with what the page shows, said and is still waiting for.
 */
export async function waitFor(d, what, fn, arg = null, timeout = 120000) {
  await d.page.waitForFunction(fn, arg, { timeout }).catch(async (e) => {
    const notice = await d.page.locator("#notice").textContent({ timeout: 2000 }).catch(() => "(no answer from the page)");
    throw new Error(
      `${d.name ?? "device"}: gave up waiting for ${what}. The page says ${JSON.stringify(notice)}.\n` +
        `Still waiting on: ${[...(d.seen?.open.values() ?? [])].join(", ") || "no request"}\n` +
        (d.seen?.lines.join("\n") ?? ""),
      { cause: e },
    );
  });
}

export const openDetails = (page) => page.evaluate(() => document.querySelectorAll("details").forEach((d) => (d.open = true)));
export const text = (page, sel) => page.locator(sel).innerText();
export const rows = (page) => page.locator("#rows tr").allInnerTexts();

export async function startCircle(d) {
  await d.page.click("#create");
  const words = await d.page.locator(".words li").allInnerTexts();
  await d.page.check("#written");
  await d.page.click("#done");
  await d.page.waitForSelector("#add");
  return words;
}

export async function addRecord(d, kind, what, amount = "") {
  await d.page.selectOption("#kind", kind);
  await d.page.fill("#text", what);
  await d.page.fill("#amount", amount);
  await d.page.click("#add");
  await waitFor(d, "the new record", (w) => [...document.querySelectorAll("#rows td")].some((t) => t.textContent.includes(w)), what);
}

export async function syncNow(d) {
  await d.page.click("#sync");
  await waitFor(d, '"Done" after Sync now', () => document.getElementById("notice")?.textContent.startsWith("Done"));
}

export async function letIn(owner, joiner, role = "writer") {
  const request = await text(joiner.page, "#req");
  const theirs = await text(joiner.page, "#mynumber");
  await openDetails(owner.page);
  await owner.page.fill("#rq", request);
  // The owner compares the number with the one on the new device (spec 02).
  assert.equal(await text(owner.page, "#rqnumber"), theirs);
  await owner.page.check("#rqok");
  await owner.page.selectOption("#role", role);
  await owner.page.click("#invite");
  await waitFor(owner, "the invite", () => document.getElementById("invout")?.textContent.startsWith("kib1-inv-"));
  const invite = await text(owner.page, "#invout");
  const said = await text(owner.page, "#invoutnumber");
  await joiner.page.fill("#inv", invite);
  assert.ok(said.includes(await text(joiner.page, "#invnumber")), "both screens show the same invite number");
  await joiner.page.check("#invok");
  await joiner.page.click("#join");
  await waitFor(joiner, "the records screen after Join", () => !!document.getElementById("add"), null, 60000);
}
