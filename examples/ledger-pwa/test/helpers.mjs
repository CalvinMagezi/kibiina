// Shared by the browser scenarios: start a blind store and the app, and drive
// the page the way a person would.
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
    await page.goto(`${env.APP}?store=${encodeURIComponent(env.STORE)}`);
    await page.waitForFunction(() => window.__kibiina);
    return { name, context, page };
  };
  return env;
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
  await d.page.waitForFunction((w) => [...document.querySelectorAll("#rows td")].some((t) => t.textContent.includes(w)), what);
}

export async function syncNow(d) {
  await d.page.click("#sync");
  // A loaded CI runner can take a while: wait long, fail with the page's own words.
  try {
    await d.page.waitForFunction(() => document.getElementById("notice")?.textContent.startsWith("Done"), null, { timeout: 120000 });
  } catch (e) {
    const said = await d.page.evaluate(() => document.getElementById("notice")?.textContent).catch(() => "nothing: the page did not answer");
    throw new Error(`sync on ${d.name} did not say Done; the page says: ${said}`, { cause: e });
  }
}

export async function letIn(owner, joiner, role = "writer") {
  const request = await text(joiner.page, "#req");
  await openDetails(owner.page);
  await owner.page.fill("#rq", request);
  await owner.page.selectOption("#role", role);
  await owner.page.click("#invite");
  await owner.page.waitForFunction(() => document.getElementById("invout")?.textContent.startsWith("kib1-inv-"));
  const invite = await text(owner.page, "#invout");
  await joiner.page.fill("#inv", invite);
  await joiner.page.click("#join");
  await joiner.page.waitForSelector("#add", { timeout: 20000 });
}
