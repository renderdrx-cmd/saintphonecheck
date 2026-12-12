#!/usr/bin/env node
'use strict';

// local mix — dev streamer
// Serves the phone page and the test streamer page, and passes the WebRTC
// handshake (offer / answer / ICE) between them over plain HTTP polling.
// This is the development tool. The plugin has its own server and the same
// phone page (tools/phone/index.html is embedded in it, byte for byte).
// No npm packages. No STUN. No TURN. Nothing leaves the local network.

const http = require('node:http');
const https = require('node:https');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const crypto = require('node:crypto');
const { execFileSync } = require('node:child_process');

const PUBLIC_DIR = __dirname;
const CERT_DIR = path.join(__dirname, 'certs');
const POLL_WAIT_MS = 20000;
const PEER_TIMEOUT_MS = 45000;

const opts = parseArgs(process.argv.slice(2));
if (opts.help) {
  console.log('usage: node tools/server.js [port] [--tls]');
  console.log('  port    TCP port, default 8765');
  console.log('  --tls   serve https with a self-signed certificate (see tools/certs/)');
  process.exit(0);
}

const LAN = lanAddress();
const proto = opts.tls ? 'https' : 'http';

// ---------------------------------------------------------------- signalling

const peers = new Map();

function newPeer(role) {
  const peer = {
    sid: crypto.randomUUID(),
    role,
    queue: [],
    waiter: null,
    timer: null,
    lastSeen: Date.now(),
  };
  peers.set(peer.sid, peer);
  return peer;
}

function otherOf(peer) {
  for (const p of peers.values()) if (p.role !== peer.role) return p;
  return null;
}

function push(peer, msg) {
  peer.queue.push(msg);
  if (peer.waiter) {
    const wake = peer.waiter;
    peer.waiter = null;
    if (peer.timer) clearTimeout(peer.timer);
    peer.timer = null;
    wake();
  }
}

function join(role) {
  // one sender and one receiver: a new tab replaces the old one of the same role
  for (const p of [...peers.values()]) {
    if (p.role === role) {
      peers.delete(p.sid);
      if (p.waiter) { const w = p.waiter; p.waiter = null; if (p.timer) clearTimeout(p.timer); w(); }
      for (const q of peers.values()) if (q.role !== role) push(q, { type: 'peer-left' });
    }
  }
  const peer = newPeer(role);
  for (const q of peers.values()) if (q !== peer) push(q, { type: 'peer' });
  return { sid: peer.sid, peer: !!otherOf(peer) };
}

function deliver(body) {
  const from = peers.get(body.sid);
  if (!from) return;
  from.lastSeen = Date.now();
  const to = otherOf(from);
  if (!to) return;
  push(to, body.msg);
}

function wait(peer, ms) {
  if (peer.queue.length) return Promise.resolve();
  return new Promise((resolve) => {
    peer.waiter = resolve;
    peer.timer = setTimeout(() => { peer.waiter = null; peer.timer = null; resolve(); }, ms);
  });
}

setInterval(() => {
  const now = Date.now();
  for (const p of [...peers.values()]) {
    if (now - p.lastSeen > PEER_TIMEOUT_MS && !p.waiter) {
      peers.delete(p.sid);
      for (const q of peers.values()) if (q.role !== p.role) push(q, { type: 'peer-left' });
    }
  }
}, 10000).unref();

// --------------------------------------------------------------------- http

function send(res, code, obj) {
  if (obj === null) {
    res.writeHead(code, { 'cache-control': 'no-store' });
    return res.end();
  }
  const body = Buffer.from(JSON.stringify(obj));
  res.writeHead(code, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
    'content-length': body.length,
  });
  res.end(body);
}

async function readJson(req) {
  let data = '';
  for await (const chunk of req) {
    data += chunk;
    if (data.length > 1e6) throw new Error('body too large');
  }
  return data ? JSON.parse(data) : {};
}

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
};

function serveStatic(res, pathname) {
  let rel = pathname === '/' ? 'phone/index.html' : pathname.slice(1);
  if (rel === 'stream' || rel === 'stream/') rel = 'streamer/stream.html';
  const file = path.join(PUBLIC_DIR, rel);
  if (!file.startsWith(PUBLIC_DIR + path.sep)) return send(res, 403, { error: 'forbidden' });
  fs.readFile(file, (err, buf) => {
    if (err) return send(res, 404, { error: 'not found' });
    res.writeHead(200, {
      'content-type': MIME[path.extname(file)] || 'application/octet-stream',
      'cache-control': 'no-store',
      'content-length': buf.length,
    });
    res.end(buf);
  });
}

async function api(req, res, url) {
  const p = url.pathname;

  if (p === '/api/info') {
    return send(res, 200, {
      port: opts.port,
      tls: opts.tls,
      phone: `${proto}://${LAN}:${opts.port}/`,
      stream: `${proto}://localhost:${opts.port}/stream`,
    });
  }

  if (req.method === 'POST' && p === '/api/join') {
    const body = await readJson(req);
    return send(res, 200, join(body.role === 'sender' ? 'sender' : 'receiver'));
  }

  if (req.method === 'POST' && p === '/api/send') {
    const body = await readJson(req);
    deliver(body);
    return send(res, 200, { ok: true });
  }

  if (p === '/api/poll') {
    const peer = peers.get(url.searchParams.get('sid'));
    if (!peer) return send(res, 404, { error: 'no such session' });
    peer.lastSeen = Date.now();
    await wait(peer, POLL_WAIT_MS);
    peer.lastSeen = Date.now();
    const messages = peer.queue.splice(0);
    return send(res, 200, { messages });
  }

  if (req.method === 'POST' && p === '/api/leave') {
    const body = await readJson(req).catch(() => ({}));
    const peer = peers.get(body.sid);
    if (peer) {
      peers.delete(peer.sid);
      for (const q of peers.values()) if (q.role !== peer.role) push(q, { type: 'peer-left' });
    }
    return send(res, 200, { ok: true });
  }

  return send(res, 404, { error: 'unknown endpoint' });
}

const handler = (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  if (url.pathname.startsWith('/api/')) {
    api(req, res, url).catch((err) => send(res, 500, { error: String((err && err.message) || err) }));
    return;
  }
  if (req.method !== 'GET' && req.method !== 'HEAD') return send(res, 405, { error: 'method not allowed' });
  serveStatic(res, url.pathname);
};

// --------------------------------------------------------------------- boot

function parseArgs(argv) {
  const o = { port: 8765, tls: false, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--port' || a === '-p') o.port = Number(argv[++i]);
    else if (a === '--tls') o.tls = true;
    else if (a === '--help' || a === '-h') o.help = true;
    else if (/^\d+$/.test(a)) o.port = Number(a);
    else {
      console.error('unknown option: ' + a);
      process.exit(2);
    }
  }
  if (!Number.isInteger(o.port) || o.port < 1 || o.port > 65535) {
    console.error('bad port');
    process.exit(2);
  }
  return o;
}

function lanAddress() {
  const found = [];
  for (const list of Object.values(os.networkInterfaces())) {
    for (const n of list || []) {
      if (n.family === 'IPv4' && !n.internal) found.push(n.address);
    }
  }
  const priv = found.filter((a) => /^(192\.168\.|10\.|172\.(1[6-9]|2\d|3[01])\.)/.test(a));
  return priv[0] || found[0] || '127.0.0.1';
}

function selfSigned() {
  const key = path.join(CERT_DIR, 'key.pem');
  const cert = path.join(CERT_DIR, 'cert.pem');
  if (fs.existsSync(key) && fs.existsSync(cert)) return { key: fs.readFileSync(key), cert: fs.readFileSync(cert) };
  fs.mkdirSync(CERT_DIR, { recursive: true });
  try {
    execFileSync('openssl', [
      'req', '-x509', '-newkey', 'rsa:2048', '-nodes',
      '-keyout', key, '-out', cert, '-days', '825',
      '-subj', '/CN=local-mix',
      '-addext', `subjectAltName=DNS:localhost,IP:127.0.0.1,IP:${LAN}`,
    ], { stdio: 'ignore' });
  } catch (err) {
    console.error('\ncannot make a certificate: openssl is not available.');
    console.error('plain http works for receiving audio on iOS. see README.md.\n');
    process.exit(1);
  }
  return { key: fs.readFileSync(key), cert: fs.readFileSync(cert) };
}

const server = opts.tls ? https.createServer(selfSigned(), handler) : http.createServer(handler);

server.listen(opts.port, '0.0.0.0', () => {
  const one = (label, value) => console.log('  ' + label.padEnd(7) + value);
  console.log('');
  console.log('  local mix · dev streamer');
  console.log('');
  one('stream', `${proto}://localhost:${opts.port}/stream   ← open this on the computer`);
  one('phone', `${proto}://${LAN}:${opts.port}/   ← open this on the phone`);
  if (opts.tls) console.log('\n  self-signed certificate: the phone will warn once, tap "advanced" / "show details" and continue.');
  console.log('');
});
