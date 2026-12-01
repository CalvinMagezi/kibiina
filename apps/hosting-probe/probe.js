'use strict';
/*
 * Hosting probe. Reports what this device and this host can do.
 * No network calls leave the origin. Nothing is sent anywhere.
 * Written for old and new browsers alike: plain functions, async/await,
 * every feature check wrapped so one failure cannot hide the others.
 */
(function () {
  var VERSION = '0.1.0';
  var DB_NAME = 'circle-probe';
  var STORE = 'canary';
  var KEY = 'canary';
  var LS_KEY = 'circle-probe-first-seen';
  var DAY_MS = 86400000;

  var tbody = document.querySelector('#results tbody');
  var reportBox = document.getElementById('report');
  var copyNote = document.getElementById('copy-note');
  var report;

  function reset() {
    report = {
      probe_version: VERSION,
      generated_at: new Date().toISOString(),
      host: location.host,
      items: []
    };
    tbody.textContent = '';
  }

  function add(name, status, detail) {
    report.items.push({ name: name, status: status, detail: detail });
    var tr = document.createElement('tr');
    var a = document.createElement('td');
    a.className = 'name';
    a.textContent = name;
    var b = document.createElement('td');
    b.className = 'status ' + status;
    b.textContent = { ok: 'OK', warn: 'Check', fail: 'No', info: 'Info' }[status] || status;
    var c = document.createElement('td');
    c.className = 'detail';
    c.textContent = detail;
    tr.appendChild(a);
    tr.appendChild(b);
    tr.appendChild(c);
    tbody.appendChild(tr);
    reportBox.value = JSON.stringify(report, null, 2);
  }

  function days(ms) {
    return (ms / DAY_MS).toFixed(1);
  }

  function safe(label, fn) {
    return Promise.resolve()
      .then(fn)
      .catch(function (err) {
        add(label, 'fail', 'error: ' + (err && err.message ? err.message : String(err)));
      });
  }

  function basics() {
    var standalone =
      (window.matchMedia && window.matchMedia('(display-mode: standalone)').matches) ||
      navigator.standalone === true;
    add('Probe version', 'info', VERSION);
    add('Host', 'info', location.host + ' (' + location.protocol + ')');
    add('Secure context', window.isSecureContext ? 'ok' : 'fail',
      window.isSecureContext ? 'HTTPS or localhost' : 'Service workers and crypto need HTTPS');
    add('Opened from Home Screen', standalone ? 'ok' : 'info',
      standalone ? 'yes, running as an installed app' : 'no, running in a browser tab');
    add('Loaded while offline', navigator.onLine ? 'info' : 'ok',
      navigator.onLine ? 'no, online now' : 'yes, this page came from the offline cache');
    add('Device', 'info', navigator.userAgent);
    add('Screen', 'info', screen.width + 'x' + screen.height + ' at ' + (window.devicePixelRatio || 1) + 'x');
    add('Language and time zone', 'info',
      (navigator.language || '?') + ', ' + (Intl.DateTimeFormat().resolvedOptions().timeZone || '?'));
    add('Local time', 'info', new Date().toString());
  }

  function serviceWorker() {
    if (!('serviceWorker' in navigator)) {
      add('Service worker', 'fail', 'not supported here; offline use will not work');
      return Promise.resolve();
    }
    return navigator.serviceWorker.register('sw.js').then(function (reg) {
      var state = reg.active ? 'active' : reg.installing ? 'installing' : reg.waiting ? 'waiting' : 'registered';
      var controlled = navigator.serviceWorker.controller ? 'this page is controlled' : 'will control the page after a reload';
      add('Service worker', 'ok', state + ', ' + controlled);
      add('Periodic background sync', 'periodicSync' in reg ? 'ok' : 'info',
        'periodicSync' in reg ? 'available' : 'not available; sync must happen while the app is open');
    });
  }

  function storage() {
    if (!navigator.storage) {
      add('Storage API', 'fail', 'navigator.storage is missing');
      return Promise.resolve();
    }
    var steps = [];
    if (navigator.storage.persisted) {
      steps.push(navigator.storage.persisted().then(function (p) {
        add('Persistent storage granted', p ? 'ok' : 'warn',
          p ? 'yes, the browser will not clear this data under pressure'
            : 'not yet; the browser may clear data. Press the button above to ask');
      }));
    }
    if (navigator.storage.estimate) {
      steps.push(navigator.storage.estimate().then(function (e) {
        var mb = function (n) { return n == null ? '?' : (n / 1048576).toFixed(0) + ' MB'; };
        add('Storage quota', 'info', 'used ' + mb(e.usage) + ' of ' + mb(e.quota));
      }));
    }
    return Promise.all(steps);
  }

  function openDb() {
    return new Promise(function (resolve, reject) {
      var req = indexedDB.open(DB_NAME, 1);
      req.onupgradeneeded = function () { req.result.createObjectStore(STORE); };
      req.onsuccess = function () { resolve(req.result); };
      req.onerror = function () { reject(req.error); };
      req.onblocked = function () { reject(new Error('database blocked')); };
    });
  }

  function idbGet(db, key) {
    return new Promise(function (resolve, reject) {
      var r = db.transaction(STORE, 'readonly').objectStore(STORE).get(key);
      r.onsuccess = function () { resolve(r.result); };
      r.onerror = function () { reject(r.error); };
    });
  }

  function idbPut(db, key, value) {
    return new Promise(function (resolve, reject) {
      var tx = db.transaction(STORE, 'readwrite');
      tx.objectStore(STORE).put(value, key);
      tx.oncomplete = function () { resolve(); };
      tx.onerror = function () { reject(tx.error); };
      tx.onabort = function () { reject(tx.error || new Error('transaction aborted')); };
    });
  }

  /*
   * The canary. A record is written on the first open and read on every later
   * open. If it vanishes, the browser cleared our storage. It is stored in
   * IndexedDB and in localStorage so a partial clear is visible too.
   */
  function canary() {
    if (!window.indexedDB) {
      add('Canary: IndexedDB', 'fail', 'IndexedDB is not available');
      return Promise.resolve();
    }
    var now = Date.now();
    var lsFirst = null;
    try { lsFirst = Number(localStorage.getItem(LS_KEY)) || null; } catch (e) { lsFirst = null; }

    return openDb().then(function (db) {
      return idbGet(db, KEY).then(function (prev) {
        var rec = prev
          ? { first: prev.first, last: now, opens: (prev.opens || 0) + 1, prevLast: prev.last }
          : { first: now, last: now, opens: 1, prevLast: null };
        return idbPut(db, KEY, rec).then(function () {
          db.close();
          return { prev: prev, rec: rec };
        });
      });
    }).then(function (r) {
      try { if (!lsFirst) localStorage.setItem(LS_KEY, String(now)); } catch (e) { /* private mode */ }

      if (r.prev) {
        add('Canary: IndexedDB', 'ok',
          'first written ' + days(now - r.rec.first) + ' days ago, opened ' + r.rec.opens +
          ' times, last open ' + days(now - r.prev.last) + ' days ago');
      } else if (lsFirst) {
        add('Canary: IndexedDB', 'fail',
          'record is GONE but localStorage remembers this origin from ' + days(now - lsFirst) +
          ' days ago. The browser cleared IndexedDB.');
      } else {
        add('Canary: IndexedDB', 'info', 'first visit on this device; record written. Open again later.');
      }

      if (lsFirst && r.prev) {
        add('Canary: localStorage', 'ok', 'first seen ' + days(now - lsFirst) + ' days ago');
      } else if (!lsFirst && r.prev) {
        add('Canary: localStorage', 'fail',
          'record is GONE but IndexedDB survived. The browser cleared localStorage only.');
      } else if (lsFirst) {
        add('Canary: localStorage', 'ok', 'first seen ' + days(now - lsFirst) + ' days ago');
      } else {
        add('Canary: localStorage', 'info', 'first visit; record written');
      }
    });
  }

  function opfs() {
    if (!(navigator.storage && navigator.storage.getDirectory)) {
      add('Private file system (OPFS)', 'info', 'not available');
      return Promise.resolve();
    }
    return navigator.storage.getDirectory().then(function (root) {
      return root.getFileHandle('probe.txt', { create: true });
    }).then(function (fh) {
      if (!fh.createWritable) {
        add('Private file system (OPFS)', 'warn',
          'available, but writing needs a worker with sync access; test again from a worker');
        return null;
      }
      return fh.createWritable().then(function (w) {
        return w.write('hello').then(function () { return w.close(); });
      }).then(function () {
        add('Private file system (OPFS)', 'ok', 'can create and write a file');
      });
    });
  }

  function cryptoChecks() {
    var c = window.crypto;
    if (!c || !c.getRandomValues) {
      add('Random source', 'fail', 'crypto.getRandomValues is missing');
      return Promise.resolve();
    }
    var buf = new Uint8Array(8);
    c.getRandomValues(buf);
    add('Random source', 'ok', 'crypto.getRandomValues works');
    if (!c.subtle) {
      add('WebCrypto', 'fail', 'crypto.subtle is missing (needs HTTPS)');
      return Promise.resolve();
    }
    var tests = [
      ['SHA-256', function () { return c.subtle.digest('SHA-256', new Uint8Array([1, 2, 3])); }],
      ['Ed25519 keys', function () { return c.subtle.generateKey({ name: 'Ed25519' }, false, ['sign', 'verify']); }],
      ['X25519 keys', function () { return c.subtle.generateKey({ name: 'X25519' }, false, ['deriveBits']); }],
      ['AES-GCM keys', function () { return c.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']); }]
    ];
    return tests.reduce(function (chain, t) {
      return chain.then(function () {
        return Promise.resolve().then(t[1]).then(function () {
          add('WebCrypto ' + t[0], 'ok', 'supported');
        }).catch(function () {
          add('WebCrypto ' + t[0], 'info', 'not supported; the app will use its own WebAssembly build instead');
        });
      });
    }, Promise.resolve());
  }

  function wasm() {
    if (typeof WebAssembly !== 'object') {
      add('WebAssembly', 'fail', 'not supported');
      return Promise.resolve();
    }
    var empty = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]);
    add('WebAssembly validate', WebAssembly.validate(empty) ? 'ok' : 'fail', 'basic module check');
    return WebAssembly.instantiate(empty).then(function () {
      add('WebAssembly runs under our security policy', 'ok',
        'a module compiled and started with the page\'s content policy');
    }).catch(function (e) {
      add('WebAssembly runs under our security policy', 'fail',
        'blocked: ' + e.message + '. The host must allow wasm-unsafe-eval in script-src');
    });
  }

  function platform() {
    add('Web Locks', navigator.locks ? 'ok' : 'warn',
      navigator.locks ? 'available, used to keep one writer per circle across tabs' : 'missing; two tabs could write at once');
    add('Share files', (navigator.canShare && navigator.share) ? 'ok' : 'info',
      (navigator.canShare && navigator.share) ? 'share sheet available for circle bundles' : 'no share sheet; use download and file picker');
    add('Notifications', ('Notification' in window) ? 'info' : 'info',
      ('Notification' in window) ? 'API present (installed apps only on iPhone and iPad)' : 'API missing');
    add('Background Sync', ('SyncManager' in window) ? 'ok' : 'info',
      ('SyncManager' in window) ? 'available' : 'not available; sync happens while the app is open');
  }

  function network() {
    var parts = [navigator.onLine ? 'online' : 'offline'];
    var cn = navigator.connection;
    if (cn) {
      if (cn.effectiveType) parts.push('type ' + cn.effectiveType);
      if (cn.downlink) parts.push(cn.downlink + ' Mbit/s');
      if (cn.rtt != null) parts.push('rtt ' + cn.rtt + ' ms');
      if (cn.saveData) parts.push('data saver on');
    }
    add('Network', 'info', parts.join(', '));
    if (!navigator.onLine) {
      return Promise.resolve();
    }
    var times = [];
    var serverDate = null;
    var size = 0;
    var i = 0;
    function one() {
      var t0 = performance.now();
      return fetch('sw.js?probe=' + Date.now() + '-' + i, { cache: 'no-store' }).then(function (r) {
        if (i === 0) serverDate = r.headers.get('date');
        return r.arrayBuffer().then(function (b) {
          if (i === 0) size = b.byteLength;
          times.push(Math.round(performance.now() - t0));
        });
      });
    }
    function loop() {
      if (i >= 3) return Promise.resolve();
      return one().then(function () { i += 1; return loop(); });
    }
    return loop().then(function () {
      var sorted = times.slice().sort(function (a, b) { return a - b; });
      add('Fetch time from this host', 'info',
        'three requests for ' + size + ' bytes: ' + times.join(', ') + ' ms (median ' + sorted[1] + ' ms)');
      if (serverDate) {
        var skew = Math.round((Date.now() - new Date(serverDate).getTime()) / 1000);
        add('Clock against the host', Math.abs(skew) > 120 ? 'warn' : 'ok',
          'this device is ' + skew + ' s ' + (skew >= 0 ? 'ahead of' : 'behind') + ' the host (includes request time)');
      }
    });
  }

  function run() {
    reset();
    return safe('Basics', basics)
      .then(function () { return safe('Service worker', serviceWorker); })
      .then(function () { return safe('Storage', storage); })
      .then(function () { return safe('Canary', canary); })
      .then(function () { return safe('OPFS', opfs); })
      .then(function () { return safe('Crypto', cryptoChecks); })
      .then(function () { return safe('WebAssembly', wasm); })
      .then(function () { return safe('Platform', platform); })
      .then(function () { return safe('Network', network); });
  }

  document.getElementById('rerun').addEventListener('click', function () { run(); });

  document.getElementById('persist').addEventListener('click', function () {
    if (!(navigator.storage && navigator.storage.persist)) {
      add('Persistent storage request', 'fail', 'not supported here');
      return;
    }
    navigator.storage.persist().then(function (granted) {
      add('Persistent storage request', granted ? 'ok' : 'warn',
        granted ? 'granted' : 'refused. Try again after installing to the Home Screen and using the app a few times');
    }).catch(function (e) {
      add('Persistent storage request', 'fail', 'error: ' + e.message);
    });
  });

  document.getElementById('copy').addEventListener('click', function () {
    var text = reportBox.value;
    function fallback() {
      reportBox.removeAttribute('readonly');
      reportBox.focus();
      reportBox.select();
      var ok = false;
      try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
      reportBox.setAttribute('readonly', '');
      copyNote.textContent = ok ? 'Copied.' : 'Could not copy automatically. Select the text below and copy it by hand.';
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        copyNote.textContent = 'Copied.';
      }).catch(fallback);
    } else {
      fallback();
    }
  });

  run();
})();
