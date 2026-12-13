// What comes in, what goes out, and what the queue does about it.
import { chromium } from 'playwright';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const TOKEN = process.env.PAGE_TOKEN || '';
const RATE = process.env.RATE || '';
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

const browser = await chromium.launch({
  args: ['--no-sandbox', '--autoplay-policy=no-user-gesture-required', '--disable-dev-shm-usage'],
});
const context = await browser.newContext({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  userAgent: IPHONE_UA,
});
const page = await context.newPage();
const q = [];
if (TOKEN) q.push('s=' + TOKEN);
if (RATE) q.push('rate=' + RATE);
await page.goto(BASE + '/' + (q.length ? '?' + q.join('&') : ''));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 60; i++) {
  await sleep(500);
  const m = await page.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) break;
}

const snap = () =>
  page.evaluate(() => {
    const m = window.__mix();
    return {
      bytes: m.pcm.bytes,
      frames: m.pcm.queuedFrames,
      step: m.pcm.step,
      now: performance.now(),
      ctx: m.pcm.clock,
    };
  });

const rows = [];
let prev = await snap();
for (let i = 0; i < 10; i++) {
  await sleep(5000);
  const cur = await snap();
  const wall = (cur.now - prev.now) / 1000;
  rows.push({
    wall: +wall.toFixed(2),
    inFrames: Math.round((cur.bytes - prev.bytes) / 8),
    outFrames: Math.round(cur.ctx - prev.ctx),
    inRate: Math.round((cur.bytes - prev.bytes) / 8 / wall),
    outRate: Math.round((cur.ctx - prev.ctx) / wall),
    queue: cur.frames,
    step: +cur.step.toFixed(5),
  });
  prev = cur;
}
console.log(JSON.stringify(rows, null, 1));
await browser.close();
