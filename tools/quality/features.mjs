// Feature check: the meter, the mono button, two phones at once, a reconnect
// after the stream is cut, and the delay behind it all.
//
// One or more pages against the real engine, headless:
//
//   PAGES=2 STALL=120 MONO_AT=8 SECONDS=25 node tools/quality/features.mjs
//   PAGES=2 STALL=200 MONO_AT=8 FLOOR=60 node tools/quality/features.mjs
//   OFFLINE_AT=7 OFFLINE_FOR=4 SECONDS=22 node tools/quality/features.mjs
//   SOURCE=sine node tools/quality/features.mjs        # reads the meter numbers
//
// The page counts its own gaps: stutters (queue empty) + overruns (queue full).

import { chromium } from 'playwright';
import { mkdirSync, writeFileSync } from 'node:fs';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const OUT = process.env.OUT || 'docs/quality';
const NAME = process.env.NAME || 'features';
const PAGES = Number(process.env.PAGES || 1);
const SECONDS = Number(process.env.SECONDS || 20);
const STALL = Number(process.env.STALL || 0);
const MONO_AT = Number(process.env.MONO_AT || 0);
const OFFLINE_AT = Number(process.env.OFFLINE_AT || 0);
const OFFLINE_FOR = Number(process.env.OFFLINE_FOR || 3);
const WANT = process.env.PATH || '';
const FLOOR = process.env.FLOOR || ''; // ask the page for another buffer floor
const TOKEN = process.env.PAGE_TOKEN || ''; // the ?s= from the plugin's address
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch({
  args: [
    '--no-sandbox',
    '--autoplay-policy=no-user-gesture-required',
    '--use-fake-ui-for-media-stream',
    '--disable-features=WebRtcHideLocalIpsWithMdns',
    '--disable-dev-shm-usage',
  ],
});

const phones = [];
for (let i = 0; i < PAGES; i++) {
  // one context each: two phones do not share a localStorage
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    userAgent: IPHONE_UA,
  });
  const page = await context.newPage();
  const log = [];
  page.on('console', (m) => log.push('phone' + i + ': ' + m.text()));
  page.on('pageerror', (e) => log.push('phone' + i + ' error: ' + e.message));
  const query = [];
  if (TOKEN) query.push('s=' + TOKEN);
  if (WANT) query.push('path=' + WANT);
  if (FLOOR) query.push('floor=' + FLOOR);
  await page.goto(BASE + '/' + (query.length ? '?' + query.join('&') : ''));
  phones.push({ context, page, log });
}

const mix = (phone) => phone.page.evaluate(() => (window.__mix ? window.__mix() : null));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let started = false;
for (let i = 0; i < 40; i++) {
  await sleep(500);
  const all = await Promise.all(phones.map(mix));
  if (all.every((m) => m && m.playing)) {
    started = true;
    break;
  }
}
if (!started) {
  console.log(JSON.stringify({
    error: 'not every page played',
    mixes: await Promise.all(phones.map(mix)),
    log: phones.map((p) => p.log),
  }, null, 2));
  await browser.close();
  process.exit(1);
}

const states = phones.map(() => new Set());
const meters = phones.map(() => []);
const buffers = phones.map(() => []);
const queues = phones.map(() => []);
const t0 = Date.now();
let stalled = false;
let monoDone = false;
let offlineDone = false;

while ((Date.now() - t0) / 1000 < SECONDS) {
  const elapsed = (Date.now() - t0) / 1000;

  if (STALL > 0 && !stalled) {
    stalled = true;
    for (const phone of phones) {
      await phone.page.evaluate((ms) => {
        window.__stallTimer = setInterval(() => {
          const t = performance.now();
          while (performance.now() - t < ms) { /* block the main thread */ }
        }, 1000);
      }, STALL);
    }
  }

  if (MONO_AT > 0 && !monoDone && elapsed >= MONO_AT) {
    monoDone = true;
    // the real button, not a private hook: click it on the first page only
    await phones[0].page.click('#mono');
  }

  if (OFFLINE_AT > 0 && !offlineDone && elapsed >= OFFLINE_AT) {
    offlineDone = true;
    // kill the stream: the body is aborted, which closes the tcp connection
    await phones[0].page.evaluate(() => window.__cut());
    // sample fast for a moment: the page must say reconnecting before it is back
    for (let i = 0; i < 20; i++) {
      await sleep(100);
      const m = await mix(phones[0]);
      if (m) states[0].add('cut:' + m.state);
    }
    await sleep(OFFLINE_FOR * 1000);
    // and it must come back with no scan and no tap
    let back = null;
    for (let i = 0; i < 40; i++) {
      await sleep(250);
      const m = await mix(phones[0]);
      if (m && m.playing) { back = m; break; }
    }
    states[0].add('back:' + (back ? back.state : 'no'));
  }

  const all = await Promise.all(phones.map(mix));
  all.forEach((m, i) => {
    if (!m) return;
    states[i].add(m.state);
    if (m.meter) meters[i].push(m.meter);
    if (m.pcm) {
      buffers[i].push(m.pcm.targetMs);
      queues[i].push(m.pcm.queuedMs);
    }
  });
  await sleep(500);
}

if (STALL > 0) {
  for (const phone of phones) {
    await phone.page.evaluate(() => clearInterval(window.__stallTimer));
  }
}

const final = await Promise.all(phones.map(mix));
// what the plugin editor reads: the same count, from /api/info
const info = await phones[0].page.evaluate(async () => {
  const token = window.__mix().session;
  const r = await fetch('/api/info?s=' + encodeURIComponent(token), { cache: 'no-store' });
  return r.json();
}).catch(() => null);

const report = {
  listeners: info ? info.listeners : null,
  phonesReported: PAGES,
  path: final[0] && final[0].path,
  seconds: +((Date.now() - t0) / 1000).toFixed(2),
  stallMs: STALL,
  floorAsked: FLOOR || null,
  monoAt: MONO_AT,
  offlineAt: OFFLINE_AT,
  offlineFor: OFFLINE_AT > 0 ? OFFLINE_FOR : 0,
  phones: final.map((m, i) => {
    const seen = Array.from(states[i]);
    // the last third of the meter samples: steady state
    const tail = meters[i].slice(Math.floor(meters[i].length * 0.6));
    const lufs = tail.map((x) => x.lufs).filter((x) => Number.isFinite(x));
    const peakL = tail.map((x) => x.peakLdb).filter((x) => Number.isFinite(x));
    const peakR = tail.map((x) => x.peakRdb).filter((x) => Number.isFinite(x));
    lufs.sort((a, b) => a - b);
    peakL.sort((a, b) => a - b);
    peakR.sort((a, b) => a - b);
    const med = (a) => (a.length ? +a[Math.floor(a.length / 2)].toFixed(2) : null);
    return {
      index: i,
      state: m && m.state,
      states: seen,
      mono: m && m.pcm ? m.pcm.mono : null,
      session: m && m.session,
      reconnecting: m && m.reconnecting,
      reconnects: m && m.reconnects,
      help: m && m.help,
      ctxRate: m && m.ctxRate,
      grows: m && m.pcm ? m.pcm.grows : null,
      events: m && m.pcm ? m.pcm.events : null,
      gaps: m && m.pcm ? m.pcm.stutters + m.pcm.overruns : null,
      stutters: m && m.pcm ? m.pcm.stutters : null,
      overruns: m && m.pcm ? m.pcm.overruns : null,
      bufferMs: m && m.pcm ? m.pcm.targetMs : null,
      floorMs: m && m.pcm ? m.pcm.floorMs : null,
      delay: m && m.delay ? m.delay : null,
      bufferSettled: buffers[i].length
        ? buffers[i][buffers[i].length - 1]
        : null,
      bufferMax: buffers[i].length ? Math.max(...buffers[i]) : null,
      queueSettled: queues[i].length ? queues[i][queues[i].length - 1] : null,
      queueMed: queues[i].length
        ? queues[i].slice(Math.floor(queues[i].length * 0.6)).sort((a, b) => a - b)[
            Math.floor(queues[i].slice(Math.floor(queues[i].length * 0.6)).length / 2)
          ]
        : null,
      meter: { peakLdb: med(peakL), peakRdb: med(peakR), lufs: med(lufs) },
      meterSamples: lufs.length,
      text: m && m.text,
    };
  }),
  log: phones.map((p) => p.log),
};

writeFileSync(`${OUT}/${NAME}.json`, JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));

await browser.close();
