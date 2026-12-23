// The page's side of the Kibiina guard (ADR-0061), served to the app as
// kibiina-start.js. It registers the guard, lets the page say it started, and
// gives the page a few calls to show and act on updates. Put it first:
//   <script src="kibiina-start.js" data-confirms-start></script>
// and call kibiinaStarted() when the first screen works.
(function () {
  "use strict";
  // The guard fills this in with the release it is serving.
  const RELEASE = "__RELEASE__";
  const workers = navigator.serviceWorker;
  if (!workers) {
    window.kibiinaStarted = () => Promise.resolve();
    window.kibiinaGuard = null;
    return;
  }
  const listeners = [];
  const tell = (message) => listeners.forEach((f) => f(message));
  workers.addEventListener("message", (event) => {
    if (!event.data?.kibiina) return;
    if (event.data.type === "reload") location.reload();
    else tell(event.data);
  });
  workers.register("sw.js").then((registration) => {
    // A new guard is rare and changes what decides which code runs: say so.
    const changed = () => registration.waiting && workers.controller && tell({ type: "guard-changed" });
    changed();
    registration.addEventListener("updatefound", () => registration.installing?.addEventListener("statechange", changed));
    workers.startMessages();
  }).catch(() => undefined);

  const ask = async (message) => {
    const registration = await workers.ready;
    return new Promise((resolve) => {
      const channel = new MessageChannel();
      channel.port1.onmessage = (event) => resolve(event.data);
      registration.active.postMessage(message, [channel.port2]);
    });
  };
  window.kibiinaStarted = () => (RELEASE.length === 64 ? ask({ type: "started", release: RELEASE }) : Promise.resolve());
  window.kibiinaGuard = {
    on: (f) => listeners.push(f),
    status: () => ask({ type: "status" }),
    check: () => ask({ type: "check" }),
    apply: () => ask({ type: "apply" }),
    rollback: () => ask({ type: "rollback" }),
  };
})();
