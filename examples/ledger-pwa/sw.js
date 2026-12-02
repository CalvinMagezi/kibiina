// The offline shell. The first time it runs it keeps every file listed in
// release.json, so the app opens with no signal from then on (S44). A new
// version waits until the person taps "update" and the signature has checked
// out (see app.ts). Store traffic is never cached: it goes to another origin.
const VERSION = "__VERSION__";
const CACHE = `kibiina-ledger-${VERSION}`;

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const r = await fetch("release.json", { cache: "reload" });
      const files = Object.keys((await r.json()).files).concat(["./", "release.json", "release.sig"]);
      const cache = await caches.open(CACHE);
      await cache.addAll(files.map((f) => new Request(f, { cache: "reload" })));
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const k of await caches.keys()) if (k.startsWith("kibiina-ledger-") && k !== CACHE) await caches.delete(k);
      await self.clients.claim();
    })(),
  );
});

self.addEventListener("message", (event) => {
  if (event.data === "skipWaiting") self.skipWaiting();
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== self.location.origin) return;
  // The app asks for the newest release files this way, past the cache.
  if (url.searchParams.has("fresh")) return;
  event.respondWith(
    (async () => {
      const cached = await caches.match(req, { ignoreSearch: true });
      if (cached) return cached;
      try {
        return await fetch(req);
      } catch {
        if (req.mode === "navigate") return (await caches.match("./")) ?? Response.error();
        return Response.error();
      }
    })(),
  );
});
