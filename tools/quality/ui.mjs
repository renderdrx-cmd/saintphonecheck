// The two buttons: no state words, only a brighter outline and label, and the
// keep-screen-on control really running one of its two paths.
//
//   BASE=http://127.0.0.1:8765 node tools/quality/ui.mjs      (a secure origin: the lock path)
//   BASE=http://192.168.1.5:8765 node tools/quality/ui.mjs    (a plain http lan: the video path)
import { chromium } from 'playwright';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const TOKEN = process.env.PAGE_TOKEN || '';
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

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
page.on('console', (m) => log.push(m.text()));
await page.goto(BASE + '/' + (TOKEN ? '?s=' + TOKEN : ''));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const look = () =>
  page.evaluate(() => {
    const style = (el) => {
      const s = getComputedStyle(el);
      return { color: s.color, border: s.borderTopColor, cls: el.className, text: el.textContent.trim() };
    };
    const v = document.getElementById('sleeper');
    let video = null;
    if (v) {
      const r = v.getBoundingClientRect();
      const s = getComputedStyle(v);
      video = {
        w: Math.round(r.width),
        h: Math.round(r.height),
        x: Math.round(r.x),
        y: Math.round(r.y),
        opacity: s.opacity,
        display: s.display,
        visibility: s.visibility,
        paused: v.paused,
        muted: v.muted,
        loop: v.loop,
        playsinline: v.hasAttribute('playsinline'),
        time: +v.currentTime.toFixed(2),
        ready: v.readyState,
        inMain: v.parentElement ? v.parentElement.id : null,
        inViewport: r.top >= 0 && r.left >= 0 && r.bottom <= innerHeight && r.right <= innerWidth,
      };
    }
    const m = window.__mix ? window.__mix() : null;
    return {
      mono: style(document.getElementById('mono')),
      wake: style(document.getElementById('wake')),
      note: document.getElementById('wakenote').hidden
        ? null
        : document.getElementById('wakenote').textContent,
      wakeState: m ? m.wake : null,
      wakeMode: m ? m.wakeMode : null,
      playing: m ? m.playing : null,
      latency: m ? m.text : null,
      video,
      secure: window.isSecureContext,
      hasLock: !!(navigator.wakeLock && navigator.wakeLock.request),
    };
  });

for (let i = 0; i < 40; i++) {
  await sleep(500);
  const m = await page.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) break;
}

const out = { base: BASE, idle: await look() };

await page.click('#mono');
await sleep(300);
out.monoOn = await look();
await page.click('#mono');
await sleep(300);
out.monoOff = await look();

await page.click('#wake');
await sleep(2500);
out.wakeOn = await look();
const t1 = out.wakeOn.video ? out.wakeOn.video.time : null;
await sleep(3000);
out.wakeLater = await look();
out.videoAdvanced = t1 != null && out.wakeLater.video && out.wakeLater.video.time !== t1;
// the pause handler must start it again
await page.evaluate(() => {
  const v = document.getElementById('sleeper');
  if (v) v.pause();
});
await sleep(1500);
out.afterPause = await look();

await page.click('#wake');
await sleep(600);
out.wakeOff = await look();

out.log = log;

// a lock that answers: the page must take it, and take it again after the
// system lets it go (the release event)
const lockPage = await context.newPage();
await lockPage.addInitScript(() => {
  window.__lockCalls = 0;
  var fake = {
    request: function () {
      window.__lockCalls++;
      var listeners = [];
      var lock = {
        addEventListener: function (t, f) {
          if (t === 'release') listeners.push(f);
        },
        release: function () {
          listeners.forEach(function (f) { f(); });
        },
      };
      window.__lock = lock;
      return Promise.resolve(lock);
    },
  };
  Object.defineProperty(navigator, 'wakeLock', { value: fake, configurable: true });
});
await lockPage.goto(BASE + '/' + (TOKEN ? '?s=' + TOKEN : ''));
for (let i = 0; i < 40; i++) {
  await sleep(500);
  const m = await lockPage.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) break;
}
await lockPage.click('#wake');
await sleep(1500);
const lockOn = await lockPage.evaluate(() => {
  const v = document.getElementById('sleeper');
  return {
    calls: window.__lockCalls,
    mode: window.__mix().wakeMode,
    on: document.getElementById('wake').className,
    videoPaused: v ? v.paused : null,
  };
});
// the phone turns the lock off: the page must ask again
await lockPage.evaluate(() => {
  if (window.__lock) window.__lock.release();
});
await sleep(1200);
const lockAgain = await lockPage.evaluate(() => ({
  calls: window.__lockCalls,
  mode: window.__mix().wakeMode,
}));
out.lockOn = lockOn;
out.lockAgain = lockAgain;

// a lock that refuses: the page must use the video and say nothing it cannot
// back up
const refusePage = await context.newPage();
await refusePage.addInitScript(() => {
  window.__lockCalls = 0;
  var fake = {
    request: function () {
      window.__lockCalls++;
      return Promise.reject(new Error('not allowed'));
    },
  };
  Object.defineProperty(navigator, 'wakeLock', { value: fake, configurable: true });
});
await refusePage.goto(BASE + '/' + (TOKEN ? '?s=' + TOKEN : ''));
for (let i = 0; i < 40; i++) {
  await sleep(500);
  const m = await refusePage.evaluate(() => (window.__mix ? window.__mix() : null));
  if (m && m.playing) break;
}
await refusePage.click('#wake');
await sleep(2000);
out.refuse = await refusePage.evaluate(() => {
  const v = document.getElementById('sleeper');
  const m = window.__mix();
  return {
    calls: window.__lockCalls,
    mode: m.wakeMode,
    on: m.wake,
    cls: document.getElementById('wake').className,
    note: document.getElementById('wakenote').hidden
      ? null
      : document.getElementById('wakenote').textContent,
    videoPaused: v ? v.paused : null,
    playing: m.playing,
  };
});

console.log(JSON.stringify(out, null, 1));
await browser.close();
