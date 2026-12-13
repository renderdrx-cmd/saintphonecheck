// How fast does this machine's audio clock really run? 48000 frames of a
// context must take one second of wall time.
import { chromium } from 'playwright';

const browser = await chromium.launch({
  args: ['--no-sandbox', '--autoplay-policy=no-user-gesture-required', '--disable-dev-shm-usage'],
});
const page = await browser.newPage();
await page.goto('about:blank');
const out = await page.evaluate(async () => {
  const ac = new AudioContext({ latencyHint: 'interactive', sampleRate: 48000 });
  await ac.resume();
  const t0 = ac.currentTime;
  const w0 = performance.now();
  await new Promise((r) => setTimeout(r, 8000));
  const t1 = ac.currentTime;
  const w1 = performance.now();
  const frames = (t1 - t0) * ac.sampleRate;
  const wall = (w1 - w0) / 1000;
  return {
    rate: ac.sampleRate,
    base: ac.baseLatency,
    out: ac.outputLatency,
    frames: Math.round(frames),
    wallMs: Math.round(wall * 1000),
    framesPerSecond: Math.round(frames / wall),
  };
});
console.log(JSON.stringify(out));
await browser.close();
