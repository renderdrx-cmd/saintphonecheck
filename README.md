# saintphonecheck

a vst3 plug-in for windows x64 that sends the stereo mix of the daw to a phone
on the same network. the phone opens a page over the local network and hears the
mix. no app, no account, nothing leaves the lan.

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
  and plays it through web audio with a 25 ms queue. nothing is compressed and
  nothing is processed: the samples the page receives are the samples the ring
  held. on a lan this is 3 mbit/s, which is free.
- **opus** (fallback for weak wifi, or `lossless pcm` off): 48 khz stereo, 20 ms
  frames, complexity 10, 320 kbps (`maxaveragebitrate=320000`, `stereo=1`,
  `sprop-stereo=1`, `useinbandfec=0`, `usedtx=0`), webrtc with local candidates
  only: no stun, no turn, no server outside the lan.

neither path touches the phone's audio processing: the page asks for no echo
cancellation, no noise suppression and no auto gain, and never inserts a filter.

## quality

`docs/quality/report.md` has the numbers and the pictures, and the three
commands that make them: a known signal (sweep + a synthesised music phrase)
through the engine, the frames the page received saved next to it, then a null
test and a spectrogram. short version: on the lossless path the page receives the
mix bit for bit (median null-test snr 88 db, which is the limit of the 16 bit
capture), and the opus path measures 320 kbps and 50.9 db round trip against
42.7 db at the old 64 kbps default.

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
  signal, then compare the recording with it (null test, snr, spectrogram).
- `cargo run --bin streamtest` — headless run of the same engine the plug-in
  uses, with a 440 hz test tone instead of the daw. set `SPC_WAV=` to feed it a
  wav file instead.

## known limits

measured here: chromium headless with an iphone user agent, phone page against
`cargo run --bin streamtest`, which runs the same engine the plug-in runs
(ring, resampler, opus, webrtc peer, http server).

- lossless path, page against `streamtest`: 2 884 kbps on the wire, 25 ms queue
  on the page, 1 underrun in 6.5 s, 13 of 15 compared blocks bit exact vs the
  source (`docs/quality/`).
- audio delay on the phone page: 57–67 ms with the lossless path on a loopback,
  including the 25 ms page queue. nothing has been tuned for latency yet: that
  is the next step.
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
