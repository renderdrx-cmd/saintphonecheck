// Dev-only check. Opens the streamer page and the phone page in two pages of
// one real Chromium, connects them through the server, and prints the numbers.
// Needs playwright (dev machine only, not part of the page):
//   npm i playwright && npx playwright install chromium
//   node tools/measure.mjs
// BASE=http://127.0.0.1:8765 by default. Both pages run on the same computer,
// so the network part is loopback: treat the audio number as the useful one.

import { chromium } from 'playwright';

const BASE = process.env.BASE || 'http://127.0.0.1:8765';
const IPHONE_UA =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';

const browser = await chromium.launch({
  args: [
    '--no-sandbox',
    '--autoplay-policy=no-user-gesture-required',
    '--use-fake-ui-for-media-stream',
    '--disable-features=WebRtcHideLocalIpsWithMdns',
    '--disable-dev-shm-usage',
  ],
});

const log = [];

// SKIP_STREAMER=1: the audio comes from the plug-in or from `streamtest`, so
// only the phone page is opened here.
let sender = null;
if (!process.env.SKIP_STREAMER) {
  sender = await browser.newPage();
  sender.on('console', (m) => log.push('stream: ' + m.text()));
  sender.on('pageerror', (e) => log.push('stream error: ' + e.message));
  await sender.goto(BASE + '/stream');
  await sender.click('button[data-mode="loop"]');
  await sender.waitForTimeout(500);
}

const phone = await browser.newPage({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  userAgent: IPHONE_UA,
});
phone.on('console', (m) => log.push('phone: ' + m.text()));
phone.on('pageerror', (e) => log.push('phone error: ' + e.message));
await phone.goto(BASE + '/');
await phone.click('#listen');

const samples = [];
for (let i = 0; i < 18; i++) {
  await phone.waitForTimeout(1000);
  const m = await phone.evaluate(() => (window.__mix ? window.__mix() : null));
  const s = sender
    ? await sender.evaluate(() => (window.__stream ? window.__stream() : null))
    : null;
  samples.push({ t: i + 1, m, s });
}

const dbg = await phone.evaluate(() => (window.__dbg ? window.__dbg() : null));
const userAgent = await phone.evaluate(() => navigator.userAgent);

const warm = samples.slice(2);
const nums = (key) => warm.map((x) => x.m && x.m.lat && x.m.lat[key]).filter((v) => typeof v === 'number');
const stat = (list) => {
  if (!list.length) return null;
  const s = list.slice().sort((a, b) => a - b);
  const q = (p) => s[Math.min(s.length - 1, Math.floor(p * (s.length - 1)))];
  return {
    n: s.length,
    min: +s[0].toFixed(1),
    median: +q(0.5).toFixed(1),
    p90: +q(0.9).toFixed(1),
    max: +s[s.length - 1].toFixed(1),
  };
};

const audio = stat(nums('audio'));
const bytes = (dbg && dbg.inbound && dbg.inbound.bytesReceived) || 0;
const packets = (dbg && dbg.inbound && dbg.inbound.packetsReceived) || 0;

const out = {
  measuredIn: 'chromium headless, phone page emulated with an iPhone user agent and viewport, both pages on one computer (loopback network)',
  userAgent,
  sampleCount: audio ? audio.n : 0,
  connectedState: samples[samples.length - 1].m && samples[samples.length - 1].m.state,
  audioDelayMs: audio,
  dataChannelRttMs: stat(nums('rtt')),
  audioReceived: { bytes, packets },
  senderChannels: samples[samples.length - 1].s && samples[samples.length - 1].s.channels,
  codec: dbg && dbg.codec,
  audioContext: dbg && dbg.ctx,
  inbound: dbg && dbg.inbound,
  log,
};

console.log(JSON.stringify(out, null, 2));

const last = samples[samples.length - 1].m || {};
console.log('');
console.log('phone state: ' + (last.state || 'unknown') + ' · connection: ' + (last.conn || 'unknown'));
console.log('audio received: ' + bytes + ' bytes, ' + packets + ' packets');
if (audio) {
  console.log(
    'audio delay over ' + audio.n + ' samples: min ' + audio.min + ' ms · median ' +
      audio.median + ' ms · max ' + audio.max + ' ms',
  );
} else {
  console.log('audio delay: no samples');
}

await browser.close();

if (bytes === 0 || packets === 0 || !audio) {
  console.error('\nno audio arrived on the phone page');
  process.exit(1);
}
