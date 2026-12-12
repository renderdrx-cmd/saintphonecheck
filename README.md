# saintphonecheck

a vst3 plug-in for windows x64 that sends the stereo mix of the daw to a phone
on the same network. the phone opens a page over the local network, taps once,
and hears the mix. no app, no account, nothing leaves the lan.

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

webrtc with opus at 48 khz, stereo, 10 ms frames. ice uses local candidates
only: no stun, no turn, no server outside the lan. the signalling (offer,
answer, ice) goes over plain http on the same port as the page.

## install

1. copy `saintphonecheck.vst3` into `C:\Program Files\Common Files\VST3\`.
2. open it in the daw as an insert on the master or on any stereo track.
3. the first start asks for a firewall rule: **allow it for private networks**.
   without that rule the phone cannot reach the plug-in. the plug-in never
   changes firewall rules itself.
4. open the editor, scan the qr code with the phone camera, tap `tap to listen`.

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
- `cargo run --bin streamtest` — headless run of the same engine the plug-in
  uses, with a 440 hz test tone instead of the daw.

## known limits

measured here: chromium headless with an iphone user agent, phone page against
`cargo run --bin streamtest`, which runs the same engine the plug-in runs
(ring, resampler, opus, webrtc peer, http server).

- audio delay on the phone page: min 41 ms, median 41 ms, max 43 ms, 16 samples
- data channel round trip: 1 ms
- received on the page: 91 579 bytes, 1 131 opus packets, 48 khz stereo
- both ends ran on one computer, so the network part is loopback. over wifi
  expect a few milliseconds more.

not tested:

- a real daw on windows (fl studio, ableton, cubase, reaper, studio one,
  bitwig): no windows machine here. the vst3 is built by ci.
- a real iphone or android phone.
- the windows firewall prompt.
