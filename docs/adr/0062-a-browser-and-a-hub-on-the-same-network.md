# ADR-0062: A browser and a hub on the same network

Status: proposed 2026-12-23. Designs a way to close G-083. Nothing is built: we
wait for Safari, which can be changed later.

## Context

The browser build syncs through an online or folder store. It cannot use the
hub on the farm's own network (G-083): the app is served over https, the hub
speaks plain http and Noise on a local address, and browsers block that as
mixed content. A certificate for a box with no public name asks every farm for
a domain and a connection to renew it.

The browser build is kept for iPads and iPhones. Android phones and laptops get
our own app (ADR-0050) or the command, which already speak to the hub.

Browsers are changing. Chrome 142 and later lets an https page call a private
address over plain http once the person allows it, when the call says
`targetAddressSpace: "local"`
([Chrome's note](https://developer.chrome.com/blog/local-network-access)).
WebKit has the same rule in its source, behind a setting that is off
([WebKit pull request 72974](https://github.com/WebKit/WebKit/pull/72974)). We
found no Safari release that turns it on. Checked 2026-12-23.

## Options

| Option | For | Against |
|--------|-----|---------|
| A certificate the browser trusts, on the hub | Works in every browser | A domain per farm, renewal needs the internet, a TLS stack in the hub |
| Serve the app from the hub over http | Nothing to certify | No service worker, so no offline use and no guard (ADR-0061), no locked keys |
| A relay we run | Works in every browser | Someone else's road for the farm's data. We do not do this |
| **Local network access, with our own sealed messages** | No certificate, no new infrastructure | Chrome only today. A new way into the hub to write and review |

## Decision

1. Take the last road, **when Safari ships local network access**, or sooner if
   a real circle has people who use only a browser on Chrome at a hub.
2. The hub's plain HTTP is not enough on a shared network: it puts the shared
   key on the road (ADR-0023). So the browser seals each request itself. One
   POST carries the first Noise `IKpsk0` message with the request inside it, and
   the answer carries the second with the response. No state is kept on the hub
   between calls, and the roster is checked on each one.
3. A first message can be sent again by someone who recorded it. That is
   tolerable only while every call is safe to repeat (write once, or a roster
   that only moves forward). A call that is not must add a hub nonce first.
4. The hub answers a browser's preflight for that one path only. It goes on
   refusing every other request that carries an `Origin`.
5. The page asks for the permission from a button the person presses, and says
   what it is for.

## Consequences

- Until then an iPad at a farm with a hub spends data to sync, or carries a
  `.circle` file.
- When built, `kibiina-crypto` with the channel feature has to compile to
  WebAssembly, which adds to what the browser downloads.

## Revisit

Safari's release notes, each time a new iOS is out.
