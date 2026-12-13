// One page for minutes, with reloads, a hidden tab and a frozen main thread in
// the middle: print the end-to-end delay the page shows, once a second, then the
// value 60 s after every reload. A backlog at a start and any creep show up here.
//
//   SECONDS=260 RELOAD_AT=20,110,200 node tools/quality/reload.mjs
//   SECONDS=200 RELOAD_AT=80 HIDE_AT=140 HIDE_FOR=8000 FREEZE_AT=40 FREEZE_FOR=5000 node tools/quality/reload.mjs
import { chromium } from 'playwright';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const TOKEN = process.env.PAGE_TOKEN || '';
const SECONDS = Number(process.env.SECONDS || 120);
const RATE = process.env.RATE || '';
const FLOOR = process.env.FLOOR || '';
const LABEL = process.env.LABEL || '';
const RELOADS = (process.env.RELOAD_AT || '')
  .split(',')
  .map((v) => Number(v))
  .filter((v) => v > 0);
const FREEZE_AT = Number(process.env.FREEZE_AT || 0);
const FREEZE_FOR = Number(process.env.FREEZE_FOR || 0);
const HIDE_AT = Number(process.env.HIDE_AT || 0);
const HIDE_FOR = Number(process.env.HIDE_FOR || 0);
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

const q = [];
if (TOKEN) q.push('s=' + TOKEN);
if (RATE) q.push('rate=' + RATE);
if (FLOOR) q.push('floor=' + FLOOR);
const URL = BASE + '/' + (q.length ? '?' + q.join('&') : '');

const browser = await chromium.launch({
  args: [
    '--no-sandbox',
    '--autoplay-policy=no-user-gesture-required',
    '--disable-dev-shm-usage',
    '--mute-audio',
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
let cdp = null;
try {
  cdp = await context.newCDPSession(page);
} catch (e) {
  log.push('no cdp: ' + e.message);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const clock = () => (Date.now() - t0) / 1000;

const sample = () =>
  page
    .evaluate(() => {
      const m = window.__mix ? window.__mix() : null;
      if (!m) return null;
      return {
        playing: !!m.playing,
        delay: m.delay.streamMs,
        behind: m.delay.behindMs,
        heldMs: m.delay.heldMs,
        queue: m.pcm ? m.pcm.queuedMs : null,
        target: m.pcm ? m.pcm.targetMs : null,
        step: m.pcm ? +m.pcm.step.toFixed(5) : null,
        bias: m.pcm ? +m.pcm.bias.toFixed(6) : null,
        chased: m.pcm ? m.pcm.chased : null,
        starts: m.pcm ? m.pcm.starts : null,
        resyncs: m.pcm ? m.pcm.resyncs : null,
        ups: m.pcm ? m.pcm.ups : null,
        drops: m.pcm ? m.pcm.drops : null,
        gaps: m.pcm ? m.pcm.stutters + m.pcm.overruns : null,
        text: m.text,
      };
    })
    .catch(() => null);

const rows = [];
const events = [];
async function record(tag) {
  const m = await sample();
  if (!m) return null;
  const row = { t: +clock().toFixed(1), tag: tag || '', ...m };
  rows.push(row);
  return row;
}

async function ready(timeoutMs) {
  const until = Date.now() + timeoutMs;
  while (Date.now() < until) {
    const m = await sample();
    if (m && m.playing) return true;
    await sleep(200);
  }
  return false;
}

/** Sample once a second until the wall clock reaches `at`. */
async function runUntil(at) {
  while (clock() < at) {
    await record();
    await sleep(1000);
  }
}

await page.goto(URL);
const started = await ready(20000);
events.push({ at: +clock().toFixed(1), what: 'open', playing: started });

const plan = [];
for (const at of RELOADS) plan.push({ at, what: 'reload' });
if (FREEZE_AT) plan.push({ at: FREEZE_AT, what: 'freeze' });
if (HIDE_AT) plan.push({ at: HIDE_AT, what: 'hide' });
plan.sort((a, b) => a.at - b.at);

for (const step of plan) {
  if (clock() < step.at) await runUntil(step.at);

  if (step.what === 'freeze') {
    events.push({ at: +clock().toFixed(1), what: 'freeze ' + FREEZE_FOR + ' ms' });
    // one long block of the page's own thread: no audio callback, no reading
    await page
      .evaluate((ms) => {
        const end = performance.now() + ms;
        while (performance.now() < end) {}
      }, FREEZE_FOR)
      .catch(() => {});
    await record('after-freeze');
    events.push({
      at: +clock().toFixed(1),
      what: 'freeze end',
      delay: (rows[rows.length - 1] || {}).delay,
    });
  }

  if (step.what === 'hide') {
    events.push({ at: +clock().toFixed(1), what: 'hide ' + HIDE_FOR + ' ms' });
    if (cdp) {
      // a tab in the background: the page keeps its socket but stops running
      await cdp.send('Page.setWebLifecycleState', { state: 'frozen' }).catch((e) => log.push('hide: ' + e.message));
      // the loop cannot talk to a frozen page, so wait out the time in the tool
      await sleep(HIDE_FOR);
      await cdp.send('Page.setWebLifecycleState', { state: 'active' }).catch((e) => log.push('show: ' + e.message));
    } else {
      await sleep(HIDE_FOR);
    }
    await sleep(300);
    await record('after-hide');
    events.push({
      at: +clock().toFixed(1),
      what: 'hide end',
      delay: (rows[rows.length - 1] || {}).delay,
    });
  }

  if (step.what === 'reload') {
    events.push({ at: +clock().toFixed(1), what: 'reload' });
    const at = clock();
    await page.reload({ waitUntil: 'domcontentloaded' }).catch((e) => log.push('reload: ' + e.message));
    // the first sample after a reload, and then the same offsets every time
    for (const offset of [0.5, 1, 2, 5, 10, 30, 60]) {
      while (clock() - at < offset) await sleep(100);
      await record('reload+' + offset + 's');
    }
    events.push({
      at: +clock().toFixed(1),
      what: 'reload settled',
      delay: (rows[rows.length - 1] || {}).delay,
    });
  }
}

await runUntil(SECONDS);
await record('end');

function median(list) {
  const v = list.filter((n) => typeof n === 'number').sort((a, b) => a - b);
  if (!v.length) return null;
  const mid = Math.floor(v.length / 2);
  return v.length % 2 ? v[mid] : Math.round((v[mid - 1] + v[mid]) / 2);
}

const steady = rows.filter((r) => !r.tag && r.t > 10 && r.delay != null).map((r) => r.delay);
const worst = steady.length ? Math.max(...steady) : null;
const first = rows.find((r) => r.tag === '' && r.delay != null);
const perReload = RELOADS.map((at) => {
  const at60 = rows.find((r) => r.tag === `reload+60s` && r.t >= at);
  const firstAfter = rows.find((r) => r.tag === 'reload+0.5s' && r.t >= at);
  const oneAfter = rows.find((r) => r.tag === 'reload+1s' && r.t >= at);
  return {
    at,
    first: firstAfter ? firstAfter.delay : null,
    oneSecond: oneAfter ? oneAfter.delay : null,
    after60: at60 ? at60.delay : null,
  };
});

console.log(
  JSON.stringify(
    {
      label: LABEL,
      rate: RATE || null,
      seconds: +clock().toFixed(0),
      playing: started,
      start: first ? first.delay : null,
      middle: median(steady),
      worst,
      reloads: perReload,
      events,
      log,
      rows,
    },
    null,
    1,
  ),
);
await browser.close();
