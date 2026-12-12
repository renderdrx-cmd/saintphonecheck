# saintphonecheck

a vst3 plug-in for windows x64 that sends the stereo mix of the daw to a phone
on the same network. the phone opens a page over the local network, taps once
(only if the browser asks), and hears the mix. no app, no account, nothing
leaves the lan.

## what it does

- stereo in, stereo out. the audio passes through unchanged: the plug-in only
  reads the buffers, it never writes to them. latency reported to the host: 0.
- the local server starts when the editor opens and stops when the plug-in is
  removed. one instance owns port 8765; a second instance shows
  `another instance owns the port` instead of failing silently.
- the editor shows a qr code (dark on light, inverted in dark mode), the phone
  address as text, and `listening` / `not connected`.
- the phone page is served by the plug-in itself, byte for byte the file in
  `tools/phone/index.html`.

## transport

two paths, same port, same page.

- **lossless pcm** (default): 48 khz stereo f32, decided by the plug-in's
  `lossless pcm` parameter. the page reads it from `/pcm` as one plain http body
  and plays it through web audio behind a jitter buffer. nothing is compressed
  and nothing is processed: the samples the page receives are the samples the
  ring held. on a lan this is 3 mbit/s, which is free.
- **the jitter buffer** is the part that makes it playable on wifi. it starts at
  150 ms, has a 120 ms floor, grows by 10 ms whenever the queue gets thin, and
  shrinks by 5 ms every second it does not. the player reads from a queue that
  is allocated once: no allocation, no timer and no network wait on the audio
  clock. if the queue does empty, it repeats the last block with a 21 ms fade
  and keeps the graph running, and adds one to the stutter counter. it never
  stops, so a short stall of the network or of the page is a fade and not a
  silence.
- **opus** (fallback for weak wifi, or `lossless pcm` off): 48 khz stereo, 20 ms
  frames, complexity 10, 320 kbps (`maxaveragebitrate=320000`, `stereo=1`,
  `sprop-stereo=1`, `useinbandfec=0`, `usedtx=0`), webrtc with local candidates
  only: no stun, no turn, no server outside the lan.

neither path touches the phone's audio processing: the page asks for no echo
cancellation, no noise suppression and no auto gain, and never inserts a filter.

## quality

`docs/quality/report.md` has the numbers and the pictures, and the commands that
make them: a known signal (sweep + a synthesised music phrase) through the
engine, the frames the page received saved next to it, then a null test, a gap
count and a spectrogram. short version: on the lossless path the page receives
the mix sample for sample (median null-test snr 82 db, 1 lsb of 16 bit rounding,
0 gaps), and the opus path measures 320 kbps and 50.9 db round trip against
42.7 db at the old 64 kbps default.

stutters, 62 s runs, one per host rate (the page's own counter, which also shows
as `stutter: n` in a small line under the latency):

| host rate | gaps | buffer | wire |
| --- | --- | --- | --- |
| 48 khz | 0 | 120 ms (floor) | 3 072 kbps |
| 44.1 khz | 0 | 120 ms (floor) | 3 065 kbps |
| 96 khz | 0 | 120 ms (floor) | 3 072 kbps |
| 48 khz, page blocked 120 ms every second | 0 | 120 ms (floor) | 3 073 kbps |

the last row is the test that matters for a phone on wifi: the harness stops the
page's main thread for 120 ms once a second, which is exactly what a phone does
to its network reader. the audio clock does not notice it.

## install

1. copy `saintphonecheck.vst3` into `C:\Program Files\Common Files\VST3\`.
2. open it in the daw as an insert on the master or on any stereo track.
3. the first start asks for a firewall rule: **allow it for private networks**.
   without that rule the phone cannot reach the plug-in. the plug-in never
   changes firewall rules itself.
4. open the editor, scan the qr code with the phone camera. the page shows
   `waiting for sound`, then `playing` with a level that moves. it only asks for a
   tap when the browser blocks audio (ios always needs one tap, after that never
   again).

if the sound drops out, look at the small line under the latency: it reads
`stutter: n` and `buffer: n ms`. send that number with the report.

the phone and the computer must be on the same network, and the network must
allow the two devices to talk to each other (guest wifi often does not).

## build

```
cargo build --release --features plugin
```

the github actions workflow builds the windows x64 bundle and uploads
`saintphonecheck-windows-x64` (the zip and the unpacked `.vst3` folder).

## development tools

- `tools/phone/index.html` — the phone page, embedded in the plug-in.
- `tools/streamer/stream.html` — test signal in the browser (loop, tone).
- `tools/server.js` — dev server for the two pages above.
- `tools/measure.mjs` — playwright harness that connects the pages and prints
  the measured audio delay and round trip.
- `tools/quality.mjs` — records what the phone page receives, as a wav.
- `tools/quality/make_source.py`, `tools/quality/analyze.py` — make the test
  signal, then compare the recording with it (null test, snr, gaps, spectrogram).
- `tools/quality/gaprun.sh` — the long runs: 60 s per host rate, counts the
  dropouts the page saw, and can block the page once a second (`STALL=120`).
- `cargo run --bin streamtest` — headless run of the same engine the plug-in
  uses, with a 440 hz test tone instead of the daw. set `SPC_WAV=` to feed it a
  wav file instead, and `SPC_RATE=` for a host rate other than 48 khz.

## known limits

measured here: chromium headless with an iphone user agent, phone page against
`cargo run --bin streamtest`, which runs the same engine the plug-in runs
(ring, resampler, opus, webrtc peer, http server).

- lossless path, page against `streamtest`: 3 072 kbps on the wire, 0 gaps in
  62 s at 48 khz, 44.1 khz and 96 khz, 0 gaps with the page blocked 120 ms every
  second, jitter buffer settled at its 120 ms floor, 55 of 61 compared blocks bit
  exact (1 lsb) and the rest within 16 bit rounding (`docs/quality/`).
- audio delay on the phone page: 150 ms at the start, then the buffer settles at
  120 ms; on top of that the browser adds its own output latency. latency has
  not been tuned yet: that is the next step.
- opus path: 320 kbps target, 294 kbps measured on the sweep, 50.9 db round trip
  in the engine.
- both ends ran on one computer, so the network part is loopback. over wifi
  expect a few milliseconds more.
- this vm has no sound card, so chromium here never decodes received webrtc
  audio and its audio thread drops blocks. the opus path and playback quality
  therefore have to be checked on a machine with a real audio device:
  `node tools/quality.mjs` does that.

not tested:

- a real daw on windows (fl studio, ableton, cubase, reaper, studio one,
  bitwig): no windows machine here. the vst3 is built by ci.
- a real iphone or android phone.
- the windows firewall prompt.
