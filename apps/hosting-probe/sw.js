'use strict';
/*
 * Offline shell for the hosting probe.
 * Cache first. To ship a new version, change CACHE below, otherwise devices
 * keep showing the old files.
 */
var CACHE = 'probe-v1';
var SHELL = [
  './',
  'index.html',
  'probe.js',
  'probe.css',
  'manifest.webmanifest',
  'icon-180.png',
  'icon-512.png'
];

self.addEventListener('install', function (event) {
  event.waitUntil(
    caches.open(CACHE)
      .then(function (cache) { return cache.addAll(SHELL); })
      .then(function () { return self.skipWaiting(); })
  );
});

self.addEventListener('activate', function (event) {
  event.waitUntil(
    caches.keys()
      .then(function (keys) {
        return Promise.all(keys.filter(function (k) { return k !== CACHE; }).map(function (k) { return caches.delete(k); }));
      })
      .then(function () { return self.clients.claim(); })
  );
});

self.addEventListener('fetch', function (event) {
  var req = event.request;
  if (req.method !== 'GET') return;
  var url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  // Timing requests from the page must reach the network, not the cache.
  if (url.search.indexOf('probe=') !== -1) return;
  event.respondWith(
    caches.match(req, { ignoreVary: true }).then(function (hit) { return hit || fetch(req); })
  );
});
