// What does the server do with a /pcm listener that stops reading, or reads
// slowly, or closes the socket? Three phases, one plain node process, no browser:
//
//   1. slow: read 8 kb/s (the stream is ~384 kb/s) and compare the newest
//      position the server hands over with the position it has captured
//   2. stall: stop reading for 20 s, then see whether the listener is dropped
//   3. close: close the socket and time how long its queue lives on
//
//   PAGE_TOKEN=xxxxxxxx node tools/quality/stall.mjs
import http from 'node:http';

const BASE = new URL(process.env.BASE || 'http://127.0.0.1:8765');
const TOKEN = process.env.PAGE_TOKEN || '';
const SLOW_BYTES = Number(process.env.SLOW_BYTES || 8000);
const SLOW_MS = Number(process.env.SLOW_MS || 15000);
const STALL_MS = Number(process.env.STALL_MS || 20000);
const RATE = 48000;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function get(path) {
  return new Promise((resolve, reject) => {
    const req = http.get(
      { host: BASE.hostname, port: BASE.port || 80, path, headers: { connection: 'close' } },
      (res) => resolve(res),
    );
    req.on('error', reject);
    req.setTimeout(15000, () => req.destroy(new Error('timeout')));
  });
}

async function info() {
  const res = await get('/api/info?s=' + TOKEN);
  let body = '';
  for await (const chunk of res) body += chunk;
  return JSON.parse(body);
}

/** Open /pcm and hand every position the head carries to `onChunk`. */
async function listener(onChunk) {
  const res = await get('/pcm?s=' + TOKEN);
  let buf = Buffer.alloc(0);
  let format = 0;
  let closed = false;
  res.on('data', (data) => {
    if (format === 2) return;
    buf = Buffer.concat([buf, data]);
    while (buf.length >= 16) {
      if (buf.toString('latin1', 0, 4) !== 'SPC2') {
        format = 2;
        return;
      }
      format = 1;
      const frames = buf.readUInt32LE(4);
      const pos = Number(buf.readBigUInt64LE(8));
      const need = 16 + frames * 8;
      if (buf.length < need) break;
      buf = buf.subarray(need);
      onChunk({ pos, frames, at: Date.now() });
    }
  });
  res.on('close', () => {
    closed = true;
  });
  res.on('error', () => {
    closed = true;
  });
  return {
    res,
    get closed() {
      return closed;
    },
  };
}

const out = { base: BASE.href, slowBytes: SLOW_BYTES, slowMs: SLOW_MS, stallMs: STALL_MS };

// ---- 1. a listener that reads far slower than the stream ----------------
{
  let newest = null;
  let heldMax = 0;
  const l = await listener((c) => {
    newest = c;
  });
  l.res.pause();
  const started = Date.now();
  const drip = setInterval(() => {
    if (!l.res.readableEnded) l.res.read(SLOW_BYTES);
  }, 1000);
  let worstAge = 0;
  let samples = 0;
  while (Date.now() - started < SLOW_MS) {
    await sleep(1000);
    const i = await info().catch(() => null);
    if (i) {
      heldMax = Math.max(heldMax, i.held || 0);
      if (newest) {
        const age = Math.round((i.pos + 0 - newest.pos - newest.frames) / (RATE / 1000));
        worstAge = Math.max(worstAge, age);
        samples++;
      }
    }
  }
  clearInterval(drip);
  const i = await info().catch(() => null);
  out.slow = {
    samples,
    ageMs: newest && i ? Math.round((i.pos - newest.pos - newest.frames) / (RATE / 1000)) : null,
    worstAgeMs: worstAge,
    heldFramesMax: heldMax,
    heldMsMax: Math.round(heldMax / (RATE / 1000)),
    heldNow: i ? i.held : null,
    listeners: i ? i.listeners : null,
  };
  l.res.destroy();
}

// ---- 2. a listener that stops reading for 20 s --------------------------
{
  let last = null;
  let live = true;
  const l = await listener((c) => {
    last = c;
  });
  await sleep(2000);
  l.res.pause();
  const stopped = last;
  const stallStart = Date.now();
  let droppedAt = null;
  while (Date.now() - stallStart < STALL_MS) {
    await sleep(250);
    const i = await info().catch(() => null);
    if (i && (i.listeners === 0 || i.held === 0)) {
      droppedAt = Date.now() - stallStart;
      break;
    }
  }
  l.res.resume();
  await sleep(1000);
  const i = await info().catch(() => null);
  out.stall = {
    stoppedAtPos: stopped ? stopped.pos : null,
    droppedAfterMs: droppedAt,
    socketClosed: l.closed,
    latestPos: i ? i.pos : null,
    lastPosSeen: last ? last.pos : null,
    heldNow: i ? i.held : null,
    listeners: i ? i.listeners : null,
  };
  l.res.destroy();
  live = false;
  out.stall.live = live;
}

// ---- 3. a page that closes its socket: the queue must go at once --------
{
  let newest = null;
  const l = await listener((c) => {
    newest = c;
  });
  await sleep(2000);
  const before = await info().catch(() => null);
  const closedAt = Date.now();
  l.res.destroy();
  let goneAfter = null;
  for (let i = 0; i < 200; i++) {
    const j = await info().catch(() => null);
    if (j && j.listeners === 0 && (j.held || 0) === 0) {
      goneAfter = Date.now() - closedAt;
      break;
    }
    await sleep(10);
  }
  out.close = {
    listenersBefore: before ? before.listeners : null,
    newerThanPage: newest ? true : false,
    goneAfterMs: goneAfter,
  };
}

console.log(JSON.stringify(out, null, 1));
