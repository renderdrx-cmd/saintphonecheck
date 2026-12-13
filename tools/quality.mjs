// Quality check: plays a known signal through the engine, records what the
// phone page actually receives, and writes both files for analyze.py.
//
//   SPC_WAV=docs/quality/source.wav cargo run --release --bin streamtest
//   node tools/quality.mjs            (needs playwright + chromium)
//
// BASE defaults to http://127.0.0.1:8765. PATH=opus forces the opus path.
// STALL=120 blocks the page's main thread for 120 ms every second, which is
// what a phone on wifi does to its network reader.

import { chromium } from 'playwright';
import { mkdirSync, writeFileSync } from 'node:fs';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const OUT = process.env.OUT || 'docs/quality';
const SECONDS = Number(process.env.SECONDS || 6.5);
const WANT = process.env.PATH || '';
const NAME = process.env.NAME || 'capture';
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

const phone = await browser.newPage({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  userAgent: IPHONE_UA,
});
const log = [];
phone.on('console', (m) => log.push('phone: ' + m.text()));
phone.on('pageerror', (e) => log.push('phone error: ' + e.message));

const query = [];
if (process.env.PAGE_TOKEN) query.push('s=' + process.env.PAGE_TOKEN);
if (WANT) query.push('path=' + WANT);
await phone.goto(BASE + '/' + (query.length ? '?' + query.join('&') : ''));

let started = false;
for (let i = 0; i < 40; i++) {
  await phone.waitForTimeout(500);
  const m = await phone.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) { started = true; break; }
}
if (!started) {
  console.log(JSON.stringify({
    error: 'the page never played',
    mix: await phone.evaluate(() => (window.__mix ? window.__mix() : null)),
    log,
  }, null, 2));
  await browser.close();
  process.exit(1);
}

// measure the bitrate while the recording runs
const before = await phone.evaluate(() => window.__mix());
const t0 = Date.now();
await phone.evaluate(() => window.__recordStart());

// STALL=120 blocks the page's main thread for 120 ms every second, which is
// what a phone on wifi does to the network reader. the audio clock must not
// notice it.
const stall = Number(process.env.STALL || 0);
if (stall > 0) {
  const every = Number(process.env.STALL_EVERY || 1000);
  await phone.evaluate(
    ([ms, gap]) => {
      window.__stallTimer = setInterval(() => {
        const t = performance.now();
        while (performance.now() - t < ms) { /* block the main thread */ }
      }, gap);
    },
    [stall, every],
  );
}

await phone.waitForTimeout(SECONDS * 1000);
if (stall > 0) await phone.evaluate(() => clearInterval(window.__stallTimer));
const rec = await phone.evaluate(() => window.__recordStop(48000));
const seconds = (Date.now() - t0) / 1000;
const after = await phone.evaluate(() => window.__mix());
const dbg = await phone.evaluate(() => window.__dbg());

if (!rec || !rec.b64) {
  console.log(JSON.stringify({ error: 'no recording came back', log }, null, 2));
  await browser.close();
  process.exit(1);
}

writeFileSync(`${OUT}/${NAME}.wav`, Buffer.from(rec.b64, 'base64'));
if (rec.received && rec.received.b64) {
  writeFileSync(`${OUT}/${NAME}-received.wav`, Buffer.from(rec.received.b64, 'base64'));
}

const pcmBytes = after.pcm && before.pcm ? after.pcm.bytes - before.pcm.bytes : 0;
const wireBytes =
  after.bytes && before.bytes && after.bytes > before.bytes
    ? after.bytes - before.bytes
    : pcmBytes;
const kbps = seconds > 0 ? (wireBytes * 8) / seconds / 1000 : 0;

const report = {
  path: after.path,
  seconds: +seconds.toFixed(2),
  recordedFrames: rec.frames,
  receivedFrames: rec.received ? rec.received.frames : 0,
  recordedRate: rec.rate,
  wireBytes,
  wireKbps: +kbps.toFixed(1),
  state: after.state,
  audioDelay: after.lat && after.lat.audio,
  rtt: after.lat && after.lat.rtt,
  pcm: after.pcm,
  stutter: after.pcm ? after.pcm.stutters : null,
  overruns: after.pcm ? after.pcm.overruns : null,
  bufferMs: after.pcm ? after.pcm.targetMs : null,
  stallMs: stall,
  codec: dbg && dbg.codec,
  conn: after.conn,
  log,
};
writeFileSync(`${OUT}/${NAME}.json`, JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));

await browser.close();
