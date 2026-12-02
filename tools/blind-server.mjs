#!/usr/bin/env node
// A reference blind store over HTTP, for tests and for a small server we
// already run (ADR-0010). It keeps named byte strings in a folder and knows
// nothing about circles. The contract is in packages/kibiina-web/src/http-store.ts:
//
//   GET  /?list=<prefix>   JSON array of names starting with the prefix
//   GET  /<name>           the bytes, or 404
//   PUT  /<name>           with If-None-Match: * writes once. 201 written, 412 taken
//
// Run: node tools/blind-server.mjs --dir <folder> [--port 8787] [--token <secret>]
// A token is optional. Without one, anyone who can reach it can read and write
// ciphertext, which is all it holds. Never expose it to the internet without one.

import { createServer } from "node:http";
import { link, mkdir, open, readFile, readdir, rm } from "node:fs/promises";
import { dirname, join } from "node:path";

const args = Object.fromEntries(
  process.argv.slice(2).reduce((acc, a, i, all) => (a.startsWith("--") ? [...acc, [a.slice(2), all[i + 1]]] : acc), []),
);
const root = args.dir;
if (!root) {
  console.error("usage: blind-server.mjs --dir <folder> [--port 8787] [--token <secret>]");
  process.exit(64);
}
const port = Number(args.port ?? 8787);
const token = args.token;

// The same rule as `validate_name` in kibiina-sync: segments of a-z 0-9 . _ -,
// none empty, none starting with a dot, at most 200 bytes in all.
const okName = (n) =>
  n.length > 0 && n.length <= 200 && n.split("/").every((s) => s.length > 0 && !s.startsWith(".") && /^[a-z0-9._-]+$/.test(s));

async function walk(dir, base = "") {
  const out = [];
  let items = [];
  try {
    items = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const it of items) {
    if (it.name.startsWith(".")) continue;
    if (it.isDirectory()) out.push(...(await walk(join(dir, it.name), `${base}${it.name}/`)));
    else out.push(`${base}${it.name}`);
  }
  return out;
}

let tmpN = 0;
const server = createServer(async (req, res) => {
  const cors = {
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "authorization, if-none-match, content-type",
    "access-control-allow-methods": "GET, PUT, OPTIONS",
  };
  const send = (code, body = "", type = "text/plain") => {
    res.writeHead(code, { ...cors, "content-type": type });
    res.end(body);
  };
  if (req.method === "OPTIONS") return send(204);
  if (token && req.headers.authorization !== `Bearer ${token}`) return send(401, "token needed");
  const url = new URL(req.url, "http://x");
  try {
    if (req.method === "GET" && url.searchParams.has("list")) {
      const prefix = url.searchParams.get("list");
      const names = (await walk(root)).filter((n) => n.startsWith(prefix) && okName(n)).sort();
      return send(200, JSON.stringify(names), "application/json");
    }
    const name = decodeURIComponent(url.pathname.slice(1));
    if (!okName(name)) return send(400, "bad name");
    const path = join(root, ...name.split("/"));
    if (req.method === "GET") {
      try {
        return send(200, await readFile(path), "application/octet-stream");
      } catch {
        return send(404, "none");
      }
    }
    if (req.method === "PUT") {
      if (req.headers["if-none-match"] !== "*") return send(400, "put-if-absent only: send If-None-Match: *");
      const chunks = [];
      let size = 0;
      for await (const c of req) {
        size += c.length;
        if (size > 16 << 20) return send(413, "too big");
        chunks.push(c);
      }
      await mkdir(dirname(path), { recursive: true });
      // Write beside it, then hard-link into place: the name appears whole or not at all,
      // and an existing name is never replaced.
      const tmp = join(dirname(path), `.tmp-${process.pid}-${tmpN++}`);
      const f = await open(tmp, "w");
      await f.writeFile(Buffer.concat(chunks));
      await f.sync();
      await f.close();
      try {
        await link(tmp, path);
        return send(201, "written");
      } catch (e) {
        if (e.code === "EEXIST") return send(412, "taken");
        throw e;
      } finally {
        await rm(tmp, { force: true });
      }
    }
    return send(405, "no");
  } catch (e) {
    return send(500, String(e));
  }
});
server.listen(port, () => console.error(`blind store on http://127.0.0.1:${port}/ keeping ${root}`));
