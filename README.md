# saintphonecheck

a vst3 plug-in for windows x64 that sends the stereo mix of the daw to a phone
on the same network. the phone opens a page over the local network, taps once
(only if the browser asks), and hears the mix. no app, no account, nothing
leaves the lan.

version 0.5.3.

## what it does

- stereo in, stereo out. the audio passes through unchanged: the plug-in only
  reads the buffers, it never writes to them. latency reported to the host: 0.
- the local server starts when the editor opens and stops when the plug-in is
  removed. one instance owns port 8765; a second instance shows
  `another instance owns the port` instead of failing silently.
- the editor shows a qr code (dark on light, inverted in dark mode), the phone
  address as text, and how many phones are playing (`2 phones connected`).
- the phone page is served by the plug-in itself, byte for byte the file in
  `tools/phone/index.html`.
- only your LAN, no account, nothing leaves your network. the page says so, and
  the plug-in makes no request to anything outside your network.

## what 0.5.3 fixes

- **the audio needs the code from the qr.** `GET /pcm` had no token, so any
  device on the same wifi could open `http://<pc>:8765/pcm` and hear the mix
  without scanning anything. every instance now makes a random eight digit
  code, puts it in the qr code and in the address, and refuses `/pcm` and every
  `/api/*` request without it (403). the page sends it with every request, also
  after a reconnect. the page itself still loads without the code, so a visitor
  sees the page and hears nothing.
- **a long line cannot kill the plug-in.** the request line and the headers are
  capped at 8 kb each, 32 kb in total. before this, one client could send a
  line with no newline and grow the DAW process until it died.
- **a sample rate change is followed.** the stream thread built its resampler
  once at start, so a host rate change with a phone connected made the phone
  play at the wrong speed. it now reads the host rate every tick and rebuilds
  when it changes.
- **no leak when opus cannot start.** if the encoder failed to open and a
  webrtc peer was connected, the resampled buffer was never cleared; it is now.
- nothing else moved: same page, same look, same 60 ms floor, same meter, same
  mono button, same reconnect, same latency line, same opus fallback. the audit
  is in `docs/audit.md`.

## what 0.5.2 fixes

- **the buffer target that ran to its ceiling.** at a 44.1 khz host the target
  grew to 400 ms while the queue sat at 20–56 ms and no block was dropped. the
  growth test compared the queue with half of the target, so one dip raised the
  target and the bar rose with it, block after block. the target now moves only
  on real events: a repeated block raises it at once, and 5 s without one brings
  it back to the floor. the harness shows 0 gaps, a 60 ms target and no growth
  at 48, 44.1 and 96 khz, with a 120 ms and a 200 ms block every second.
- **the rule keeps its own log.** the page counts every grow and shrink with its
  reason (repeated block, calm shrink, setup) and `__mix()` returns the log, so
  the harness prints it. the latency line is unchanged: it still shows the
  queued audio plus what the browser adds, and never the target.
- nothing else moved: same floor, same page, same meter, same mono button, same
  reconnect, same rtt.

## what 0.5.1 fixes

- **the rtt on the lossless path.** the latency line ended with `— ms rtt` on
  the default pcm path, because the round trip came only from the opus data
  channel. the page now times one small request to the plug-in's own server,
  one every 5 s, in the display timer and never in the audio callback. the
  line is the same as before: `latency: 132 ms total · 3 ms rtt`. before the
  first answer it shows only the total, with no placeholder, and the number
  comes back by itself after a reconnect.
- nothing else moved: same buffer, same floor, same meter, same mono button,
  same reconnect, same page.

## what 0.5.0 adds

- **a lower buffer, and a number to prove it.** the jitter buffer now starts at
  **60 ms** instead of 150 ms and never goes below it on a calm line. it still
  grows by 10 ms when the queue gets thin, still grows at once when it has to
  repeat a block, and still tops out at 400 ms. it shrinks again by 5 ms only
  after 5 s without a growth, so a line that stalls every second never gets its
  buffer taken away. that is about 90–120 ms less delay than 0.4.0 on the same
  line, with 0 gaps in every run.
- **the latency line shows the real total.** `latency: 129 ms total · 9 ms rtt`
  is the audio in the queue plus what the browser adds on its own. it used to
  show only part of it.
- **a peak that does not fall.** the meter line holds the highest peak of the
  last 0.7 s, so a sine at -20 dbfs shows -20.0, not a decayed value.
- nothing else moved: same page, same look, same meter and mono button, same
  120 ms floor rule for the player never stopping, same 400 ms ceiling.

## what 0.4.0 adds

- **a meter on the phone page**, in the same quiet line as the latency:
  `peak -12.4 / -12.6 db · short-term -14.2 lufs`. peak is per channel, and the
  loudness is short-term (3 s) in the style of ITU-R BS.1770: k-weighting, no
  gating, no true peak. it is computed from the samples that go to the phone's
  speakers, in the audio callback path, without allocation. the number is read
  by the display twice a second, so it costs the sound clock nothing.
- **a `mono` button.** it sums left and right at half each in the player and
  plays that. press it again for stereo. it says `mono on` while it is on. the
  stream, the buffer and the counters do not change, so there is no gap and no
  new handshake.
- **several phones at once.** every open stream has its own buffer and its own
  counters, and a new phone that scans the code does not push out a phone that
  is already playing. the editor counts them.
- **reconnect without a new scan.** the page keeps a session token in its url
  (`?s=…`) and in localStorage. if the stream goes away (screen off, wifi blip,
  phone leaves the room) the page shows `reconnecting`, asks again by itself,
  and goes back to `playing` with nothing to scan and nothing to tap. it tries
  for about 40 s, and only then shows one line: `scan the code again to connect`.

## transport

two paths, same port, same page.

- **lossless pcm** (default): 48 khz stereo f32, decided by the plug-in's
  `lossless pcm` parameter. the page reads it from `/pcm` as one plain http body
  and plays it through web audio behind a jitter buffer. nothing is compressed
  and nothing is processed: the samples the page receives are the samples the
  ring held. on a lan this is 3 mbit/s, which is free.
- **the jitter buffer** is the part that makes it playable on wifi. it starts at
  the floor (60 ms), has that same floor under it, grows by 10 ms whenever the
  queue gets thin, 50 ms more when it ever has to repeat a block, and shrinks by
  5 ms only after 5 s without a growth. the player reads from a queue that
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

`docs/quality/report.md` has the numbers, the pictures and the exact commands
that make them: a known signal (sweep + a synthesised music phrase) through the
engine, the frames the page received saved next to it, a null test, a gap count,
a spectrogram. short version: on the lossless path the page receives the mix
sample for sample (median null-test snr 82 db, 1 lsb of 16 bit rounding, 0 gaps),
and the opus path measures 320 kbps and 50.9 db round trip against 42.7 db at
the old 64 kbps default.

dropouts, 62 s per host rate (the page's own counter, which also shows as
`stutter: n` in a small line under the latency):

| host rate | gaps | buffer | wire |
| --- | --- | --- | --- |
| 48 khz | 0 | 120 ms (floor) | 3 072 kbps |
| 44.1 khz | 0 | 120 ms (floor) | 3 065 kbps |
| 96 khz | 0 | 120 ms (floor) | 3 072 kbps |
| 48 khz, page blocked 120 ms every second | 0 | 120 ms (floor) | 3 073 kbps |

and the same with the 0.4.0 features running: two phones at the same time, the
120 ms block every second, and mono pressed on one of them:

| host rate | phone 0 gaps | phone 1 gaps | listeners | mono |
| --- | --- | --- | --- | --- |
| 48 khz | 0 | 0 | 2 | on |
| 44.1 khz | 0 | 0 | 2 | on |
| 96 khz | 0 | 0 | 2 | on |

the meter is checked against a 1 khz sine at -20 dbfs in one channel, the
reference case of ITU-R BS.1770: peak -20.0 dbfs, short-term **-23.01 lufs**
(the standard says -23.0). the same sine in both channels reads -20.0 lufs,
which is 3 lu more because the two channels add up.

reconnect: with the stream cut at 7 s the page showed `reconnecting`, came back
by itself, and the gap counter went from 0 to 1, not more.

### the delay, and the floor under it (0.5.0)

what the delay is made of on the lossless path, each part measured in the
harness (`docs/quality/features/`), not estimated:

| part | how it is measured | 0.5.0 |
| --- | --- | --- |
| buffer floor | the page's own `target`, set by the floor | 60 ms |
| audio queued when the sample was taken | `queuedMs`, frames in the queue | 72–109 ms |
| wire, one way | half of one http round trip to `/api/info` | 4–10 ms (loopback here) |
| what the browser adds | `baseLatency` + `outputLatency` | 42 ms (10 + 32, this vm) |
| **total the page reports** | queued + browser | **91–153 ms** |
| opus path | not measurable here, no audio device | its own jitter buffer (60 ms target) + decode |

the floor itself was found by running the same harness at four floors, two pages
at once, and counting gaps:

| floor | 120 ms block every second | 200 ms block every second |
| --- | --- | --- |
| 80 ms | 0 gaps (3 rates) | 0 gaps (3 rates) |
| 60 ms | 0 gaps (3 rates) | 0 gaps (3 rates) |
| 50 ms | 1 gap at 44.1 khz | 0 gaps |
| 40 ms | 1 gap at 44.1 khz | 1 gap at 44.1 khz |

so 60 ms is the lowest floor that held in the hard case, and it is the default.
the break point is below it: 50 ms already drops a block at a 44.1 khz host
rate, and 40 ms drops one in both cases. the floor is not lowered for opus: that
path does not use this buffer at all.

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
5. no sound and the page says `playing`? check the silent switch on the side of
   the phone, then raise the volume.

if the sound drops out, look at the small line under the latency: it reads
`stutter: n` and `buffer: n ms`. send that number with the report.

the phone and the computer must be on the same network, and the network must
allow the two devices to talk to each other (guest wifi often does not).

## what only saint can test on his own pc

this workspace has no windows machine, no sound card, no phone and no wifi. these
are the parts that need his machine and his ears:

- the plug-in in fl studio: does it load, does the editor open, does the qr code
  scan, is the phone count right when two phones are open.
- the real firewall prompt on the first start, and whether the phone reaches the
  plug-in on his network.
- a real iphone or android: the silent switch, one tap on ios, the meter and the
  mono button by touch, and whether the reconnect works when the phone's screen
  goes off or the phone leaves the room.
- the delay in his own room now that the buffer is 60 ms: the numbers here say
  the samples arrive, not how quick it feels to him on his keyboard.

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
- `tools/quality/features.mjs` — the feature runs: meter, mono, two pages, a cut
  stream and a reconnect, all against the real engine, plus the delay parts.
- `tools/quality/make_source.py`, `tools/quality/analyze.py` — make the test
  signal, then compare the recording with it (null test, snr, gaps, spectrogram).
- `tools/quality/gaprun.sh`, `tools/quality/features.sh` — the long runs at each
  host rate, and the feature and floor runs (`PHASE=hard FLOOR=50`).
- `cargo run --bin streamtest` — headless run of the same engine the plug-in
  uses, with a 440 hz test tone instead of the daw. set `SPC_WAV=` to feed it a
  wav file instead, and `SPC_RATE=` for a host rate other than 48 khz.

## known limits

measured here: chromium headless with an iphone user agent, phone page against
`cargo run --bin streamtest`, which runs the same engine the plug-in runs
(ring, resampler, opus, webrtc peer, http server).

- lossless path, page against `streamtest`: 3 072 kbps on the wire, 0 gaps in
  62 s at 48 khz, 44.1 khz and 96 khz, 0 gaps with the page blocked 120 ms every
  second, 0 gaps with two phones and mono on, jitter buffer settled at 60 ms.
- audio delay on the phone page, 0.5.0: 60 ms of buffer at rest, plus about
  42 ms of browser output in this vm, plus the wire. 91–153 ms total measured,
  where 0.4.0 measured 161–232 ms of queue. the floor was found by measurement,
  not by taste: see the table above.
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
- the editor drawing the phone count on windows, since the editor needs a
  graphics library this vm does not have.

## license

MIT, see [LICENSE](LICENSE). `Cargo.toml` says `license = "MIT"`.
