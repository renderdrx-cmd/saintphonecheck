// Long run of one page against the real engine: print what the page shows for
// its buffer and its end-to-end delay, once per second, so growth shows up.
//
//   SECONDS=200 RATE=44100 node tools/quality/soak.mjs
import { chromium } from 'playwright';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const SECONDS = Number(process.env.SECONDS || 120);
const TOKEN = process.env.PAGE_TOKEN || '';
const RATE = process.env.RATE || '';
const FLOOR = process.env.FLOOR || '';
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

const browser = await chromium.launch({
  args: [
    '--no-sandbox',
    '--autoplay-policy=no-user-gesture-required',
    '--disable-dev-shm-usage',
  ],
});
const context = await browser.newContext({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  userAgent: IPHONE_UA,
});
const page = await context.newPage();
const log = [];
page.on('pageerror', (e) => log.push('error: ' + e.message));
const q = [];
if (TOKEN) q.push('s=' + TOKEN);
if (RATE) q.push('rate=' + RATE);
if (FLOOR) q.push('floor=' + FLOOR);
await page.goto(BASE + '/' + (q.length ? '?' + q.join('&') : ''));

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 60; i++) {
  await sleep(500);
  const m = await page.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) break;
}

const rows = [];
const t0 = Date.now();
while ((Date.now() - t0) / 1000 < SECONDS) {
  const m = await page.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.pcm) {
    rows.push({
      t: +((Date.now() - t0) / 1000).toFixed(0),
      queue: m.pcm.queuedMs,
      target: m.pcm.targetMs,
      step: +m.pcm.step.toFixed(5),
      delay: m.delay.streamMs,
      behind: m.delay.behindMs,
      gaps: m.pcm.stutters + m.pcm.overruns,
      drops: m.pcm.drops,
      resyncs: m.pcm.resyncs,
      skipped: m.pcm.skipped,
      rtt: m.delay.rttMs,
    });
  }
  await sleep(1000);
}
const final = await page.evaluate(() => window.__mix());
console.log(
  JSON.stringify(
    {
      rate: final && final.pcm ? final.pcm.rate : null,
      format: final && final.pcm ? final.pcm.format : null,
      ctxRate: final && final.ctxRate,
      rows,
      final: final && final.pcm
        ? { drops: final.pcm.drops, resyncs: final.pcm.resyncs, skipped: final.pcm.skipped, stutters: final.pcm.stutters, overruns: final.pcm.overruns }
        : null,
      text: final && final.text,
      log,
    },
    null,
    1,
  ),
);
await browser.close();
