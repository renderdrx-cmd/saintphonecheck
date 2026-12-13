# saintphonecheck

a vst3 plug-in for windows x64 and macos (apple silicon and intel) that sends
the stereo mix of the daw to a phone on the same network. the phone opens a page
over the local network, taps once (only if the browser asks), and hears the mix.
no app, no account, nothing leaves the lan.

version 0.6.3.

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

## what 0.6.3 fixes

- **a reload starts at the live edge.** the player trimmed its own queue, but
  the audio that arrives after a reload has been waiting in front of the page:
  in the server, in a socket, in the browser. a live source is never delivered
  faster than real time, so that backlog never drains by itself and the page
  plays it seconds late. now the page skips whole chunks until the newest one
  (measured against the plug-in's own position), then keeps the target depth and
  settles there. a start now reads about 120 ms and is 95-139 ms after 60 s.
- **the server holds less than a block.** every `/pcm` listener has a bounded
  ring of **40 ms** that keeps the newest audio and drops the oldest, so a
  reloaded page, a hidden tab or a slow socket cannot be handed seconds of old
  mix. a page that closes its socket frees its queue in **about 5 ms** (the pcm
  thread watches for the end of the socket instead of waiting for a write to
  time out), and a client that stops reading is dropped and its socket closed
  (measured: 8.4 s after it stopped, with its ring never above 40 ms).
- **the delay no longer creeps.** the read speed now has two parts. a slow part
  learns the clock difference from the frames that arrived against the frames
  the phone played, measured on the display timer and never in the audio
  callback. a fast part answers the jitter, with **0.17 ms** of dead band and a
  ceiling of 3 %. the queue error is smoothed over a few callbacks, so the read
  speed settles instead of flipping between its two limits, and a bend under
  0.0015 % is dropped, so a phone whose clock matches the stream still works
  sample for sample.
- **tighter caps.** the hard cap is **300 ms** (was 500), a restart comes at
  450 ms of delay for 2 ticks (was 900 ms for 3), a second restart can follow
  after 4 s (was 10), and a backlog that is confirmed in front of the page is
  cut by a fresh body at the live edge, at most three times a session.

what the harness measured here (chromium headless, phone page against the real
engine, one page; the delay is the one the page shows):

| run | seconds | start | middle | worst | reload: 0.5 s / 1 s / 60 s |
| --- | --- | --- | --- | --- | --- |
| wall clock, three reloads | 270 | 106 ms | 130 ms | 150 ms | 120 / 121 / 139, then 97 / 102 / 136, then 120 / 101 / 99 |
| source 2 % slow, main thread frozen 5 s once, tab hidden 10 s | 200 | 100 ms | 106 ms | 5113 ms* | 121 / 95 / 98 |
| source 2 % fast, page at 44.1 khz, tab hidden 8 s | 150 | 124 ms | 88 ms | 118 ms | 132 / 122 / 99 |

\* the page's own thread was stopped for 5 s, so the first sample after it
counts the whole stop. four seconds later the page was back at 153 ms and then
at its usual 100 ms, with no gap and no drop.

the server side, from a plain socket with no browser:

| case | result |
| --- | --- |
| a listener reading 8 kb/s against a 384 kb/s stream | the server never held more than 40 ms for it |
| a listener that stops reading | dropped after 8.4 s, socket closed |
| a page that closes its socket | its queue gone in 5 ms |

nothing was dropped in the 270 s run and in the 2 % slow run: 0 gaps, 0 drops,
0 restarts. the 44.1 khz run had one stutter, from this vm's own audio clock.

## what 0.6.2 fixes

- **the delay no longer grows.** saint measured about **15 s** after a while on
a real phone, while the page showed the small number it computed at start. two
things were wrong. the player took one frame out of the queue for every frame
the phone played, so a phone clock that runs a hair fast or slow (or a safari
context that is 44.1 khz while the stream is 48) filled the queue a little more
every second, and the page only ever showed its own queue, never the delay the
listener hears. now the page reads from the queue at the speed the queue needs:
1 ms of dead band around the target, then a correction in proportion to the
error, up to **2 %** (a phone is never off by more than a few thousandths of a
percent, so on a real phone the bend is not audible). the queue has a hard cap
of **500 ms**; if it ever gets past it, the page drops the stale audio back to
the target and fades the cut in over 3 ms, so there is no click. this holds the
buffer at its depth for the whole session.
- **the page shows the real end-to-end delay.** every `/pcm` chunk now starts
with a 16 byte head: a magic, the frame count and the frame position on the
plug-in's own capture clock. the page compares the position of the frame it is
playing with the position the plug-in has captured (read from `/api/info`,
refreshed about once a second) and shows that, plus the wire and what the
browser adds. the line reads `latency: 96 ms · max 116 ms · 4 ms rtt`: live,
with the worst of the session next to it. it cannot show 60 ms while the truth
is seconds, because the two numbers it needs are positions, not clocks. if the
cap fires, the small line under it says so: `dropped 4.9 s`.
- **a stream that stalled upstream is restarted.** if the delay stays above
900 ms for about 2 s, the backlog is sitting in a socket the page cannot reach,
so the page drops what it has and asks again. the new stream starts at the live
edge, and the line says `restarted 1`.
- **`keep screen on` really keeps the screen on.** the wake lock is asked for
again every time the system releases it (the `release` event fires when the
phone turns it off) and every time the page comes back to the front; a request
that is refused falls back to the video instead of giving up. the fallback is a
real 16x16 element inside the card, nearly transparent, muted, looping and
`playsinline`, and it is started again if it pauses. the button shows the true
state, and if neither path works the page says `this browser will not keep the
screen on` in one short line instead of pretending.
- **the two buttons show their state with light, not words.** `mono` and
`keep screen on` ended with `mono on` and `keep screen on: on` in 0.6.1. now the
label and the outline get brighter while the control is on, the same shape as
the rest of the page, and nothing else moved: same place, same size, no check
mark, no `on` or `off` text.

what a long run measured here (chromium headless, phone page against the real
engine, one page):

| run | seconds | buffer | delay the page showed | gaps |
| --- | --- | --- | --- | --- |
| source at the wall clock | 200 | 28-176 ms, middle 52 | 98 ms middle, 222 ms worst | 0 |
| source 2 % fast (a phone clock 2 % off) | 200 | 31-61 ms, middle 46 | 101 ms middle, 127 ms worst | 0 |
| page at 44.1 khz, stream at 48 | 130 | 36-113 ms, middle 51 | 96 ms middle, 156 ms worst | 0 blocks dropped |
| page's main thread frozen 5 s once | 75 | back to the target | 285 ms worst, never seconds | 4.9 s dropped |

no run grew: the first and the last number are the same size. the 44.1 khz run
is the one that mattered: before this fix it filled the queue by 8 % of a second
every second, which is 15 s in three minutes.

## what 0.6.1 fixes

- **removing the plug-in no longer closes the host.** the old stop waited for
  the streaming thread with no limit, while the http thread and one thread per
  phone kept running. when that wait was long the host unloaded the dll, and
  code that was no longer in memory ran. the stop is bounded now: the flag is
  set, every client socket is shut down (a thread blocked in a read or a write
  wakes at once), the pcm queues are dropped (a writer waiting for the next
  chunk wakes too), the listener dies with its accept loop, `pump` returns on the
  flag and on a closed channel, and the drop waits at most **250 ms** for the two
  threads and for the open connections. a thread that is late is reported in one
  line and left behind, never waited for. the check: five rounds with a phone
  reading the stream and a second client stopped halfway through a request line,
  worst stop **2.2 ms**, 0 connection threads left in every round.
- **the peak and the lufs readouts are gone from the phone page.** the numbers
  saint did not want are removed. the level bar is unchanged and reads the same
  samples. the format, the sample rate, the kbps, the buffer, the rtt and the
  latency line stay, and so do the mono button and the status line (`playing`,
  `waiting for sound`, `reconnecting`). the peak and lufs figures in the older
  sections below are from 0.4.0 to 0.6.0.
- **a page that cannot start no longer looks like it is playing.** the page said
  `playing` as soon as the stream body answered, without checking that the audio
  clock runs. a browser that kept its context suspended showed `playing` with no
  sound, no level and no hint — only a reload helped, sometimes the third. now
  the clock is resumed after the first frame, the player is built with a real
  input channel count and a silent source so every browser drives it, one tap
  anywhere on the page resumes the context until it runs, and a watchdog shows
  `tap to start` and `no sound? tap to start` when frames arrive but the clock
  has not taken one within a second.
- **keep screen on.** a small control under the mono button, off by default. it
  asks for `navigator.wakeLock.request('screen')` where the page has a secure
  context, and falls back to a muted, looping two second video, which is what
  keeps a phone awake on a plain http lan page. the button shows the state
  (`keep screen on: on`), the lock is taken again when the page comes back to the
  front, and the lock and the video are released when the page is closed. the
  layout is otherwise unchanged.

## what 0.6.0 adds

- **a macos build.** `saintphonecheck-0.6.0-macos.zip` holds one universal
  `saintphonecheck.vst3`: apple silicon (arm64) and intel (x86_64) in the same
  bundle, so the same file works on both. fl studio, ableton, bitwig, reaper and
  the rest load it as a normal vst3. this workspace has no mac, so the bundle is
  compiled, signed and checked by the github actions macos runner, not by hand
  here.
- **it has no apple developer signature.** there is no apple developer account
  and no paid certificate, so the bundle is only ad-hoc signed (`codesign
  --sign -`). that is enough for macos to load it, but gatekeeper still treats
  the download as an app from an unknown developer. the install section below
  says how to get past that once.
- **the phone part is the same on a mac.** same wlan, same qr code, same small
  page, same `?s=` code in the address. the page is served by the plug-in
  itself, so nothing else is needed.
- **nothing moved on windows.** same dll, same behaviour, same editor, same
  page, same `?s=` code. the windows job in the build is unchanged.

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
  ring held. on a lan this is 3 mbit/s, which is free. every chunk carries a
  16 byte head, `SPC2` then the frame count and the frame position on the
  capture clock, which is what the page measures the delay with. the server
  keeps at most 40 ms per listener and drops the oldest first, so a page that
  reloads or stops reading never gets old mix.
- **the jitter buffer** is the part that makes it playable on wifi. it starts at
  the floor (60 ms), has that same floor under it, grows by 10 ms whenever the
  queue gets thin, 50 ms more when it ever has to repeat a block, and shrinks by
  5 ms only after 5 s without a growth. the player reads from a queue that
  is allocated once: no allocation, no timer and no network wait on the audio
  clock. if the queue does empty, it repeats the last block with a 21 ms fade
  and keeps the graph running, and adds one to the stutter counter. it never
  stops, so a short stall of the network or of the page is a fade and not a
  silence. the player takes frames out at the speed the queue needs (up to 3 %
  faster or slower than one for one), so a clock that differs from the stream
  does not move the delay, and a queue past the 300 ms hard cap is dropped back
  to the target with a 3 ms fade in. the position in the header lets the page
  skip to the live edge when the audio in front of it is old, and restart the
  stream when the backlog sits in a socket it cannot reach.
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

the meter (0.4.0 to 0.6.0, gone in 0.6.1) was checked against a 1 khz sine at
-20 dbfs in one channel, the reference case of ITU-R BS.1770: peak -20.0 dbfs,
short-term **-23.01 lufs**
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

## install on windows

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

## install on macos

1. unzip `saintphonecheck-0.6.3-macos.zip`.
2. copy `saintphonecheck.vst3` into `~/Library/Audio/Plug-Ins/VST3/` for your own
   user, or into `/Library/Audio/Plug-Ins/VST3/` to install it for every user on
   the mac (that one asks for an admin password). in the finder, `go` → `go to
   folder` takes you there.
3. gatekeeper: the plug-in has no apple developer signature, only an ad-hoc one,
   so macos may say it cannot be opened. do one of these once:
   - in the finder, right-click (or ctrl-click) `saintphonecheck.vst3`, pick
     `open`, then confirm;
   - or open the terminal and run
     `xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/saintphonecheck.vst3`
     (use the `/Library/...` path when it is installed for every user).
4. rescan the vst3 folder in the daw (in fl studio: options → manage plugins →
   find more plugins). the plug-in is called `saintphonecheck`, vendor `saint`.
5. the rest is the same as on windows: load it as an insert on the master or on
   any stereo track, allow the incoming connection if macos asks for it, open the
   editor and scan the qr code with a phone on the same wlan. the address carries
   the same `?s=` code, whatever the computer is.

the quarantine flag comes from the downloaded zip, so the `xattr` line has to
point at `saintphonecheck.vst3` where it sits after you copy it.

if the sound drops out, look at the small line under the latency: it reads
`stutter: n`, `buffer: n/n ms` (queued over target) and, when it happened,
`dropped 4.9 s` or `restarted 1`. send that line with the report. the latency
line above it is the delay a listener hears, with the worst of the session next
to it.

the phone and the computer must be on the same network, and the network must
allow the two devices to talk to each other (guest wifi often does not).

## what only saint can test on his own machines

this workspace has no windows machine, no mac, no sound card, no phone and no
wifi. these are the parts that need his machines and his ears:

- the plug-in in fl studio on windows: does it load, does the editor open, does
  the qr code scan, is the phone count right when two phones are open.
- the plug-in in fl studio on macos, on apple silicon and on intel: does the
  vst3 show up after a rescan, does it load, does the editor open, does the qr
  code scan, and does the phone reach the plug-in through the mac firewall.
- removing the plug-in from a mixer slot in fl studio on windows and on macos:
  the host must stay open, also when a phone is playing at that moment.
- the first load on a real iphone and android: does the page start without a
  tap, and does it show `tap to start` when the browser blocks the sound.
- `keep screen on` on a real iphone and android: does the screen stay awake for
  a long session (the page held a 16x16 muted video for 200 s here, but no real
  phone can be asked), does it come back after the page was hidden and shown
  again, and does the little line stay empty.
- the delay after ten minutes on a real phone: the page here held the buffer for
  200 s against a source running 2 % fast and at a 44.1 khz page rate, and the
  number it showed was the same at the end as at the start. a real phone and a
  real daw have their own clocks, so the numbers to compare are the ones the
  page shows.
- the real firewall prompt on the first start, and whether the phone reaches the
  plug-in on his network.
- a real iphone or android: the silent switch, one tap on ios, the mono button
  by touch, and whether the reconnect works when the phone's screen goes off or
  the phone leaves the room.
- the delay in his own room now that the buffer is 60 ms: the numbers here say
  the samples arrive, not how quick it feels to him on his keyboard.

## build

```
cargo build --release --features plugin
```

the github actions workflow builds two bundles and uploads them as artifacts:

- `saintphonecheck-windows-x64` — the windows x64 zip and the unpacked `.vst3`
  folder.
- `saintphonecheck-macos` — the universal macos `.vst3` bundle and the zip. a
  macos runner compiles both architectures (`aarch64-apple-darwin` and
  `x86_64-apple-darwin`), joins them with `lipo`, writes `Contents/Info.plist`
  and `Contents/PkgInfo`, and signs the bundle ad-hoc.

the release assets are `saintphonecheck-<version>-windows-x64.zip` and
`saintphonecheck-<version>-macos.zip`, each with a `.sha256` file next to it.

## development tools

- `tools/phone/index.html` — the phone page, embedded in the plug-in.
- `tools/streamer/stream.html` — test signal in the browser (loop, tone).
- `tools/server.js` — dev server for the two pages above.
- `tools/measure.mjs` — playwright harness that connects the pages and prints
  the measured audio delay and round trip.
- `tools/quality.mjs` — records what the phone page receives, as a wav.
- `tools/quality/features.mjs` — the feature runs: mono, two pages, a cut
  stream and a reconnect, all against the real engine, plus the delay parts and
  `FREEZE_AT` / `FREEZE_FOR` for one long block of the page's main thread.
- `tools/quality/soak.mjs` — one page for minutes, printing the buffer and the
  delay once a second, so growth shows up. `RATE=44100` asks the page for a
  44.1 khz context, `SPC_TEMPO=0.98` on `streamtest` makes the source 2 % slow.
- `tools/quality/reload.mjs` — one page for minutes with reloads, a hidden tab
  and a frozen main thread, and the delay 0.5 s, 1 s, 2 s, 5 s, 10 s, 30 s and
  60 s after every reload.
- `tools/quality/stall.mjs` — a plain socket against `/pcm`: a reader at 8 kb/s,
  a reader that stops for 20 s, and a socket that closes, with what the server
  held for each and how long its queue lived.
- `tools/quality/ui.mjs` — the two buttons and both keep-screen-on paths, with a
  fake wake lock that answers and one that refuses.
- `tools/quality/ratetest.mjs` — how fast this machine's audio clock really runs,
  and `tools/quality/rates.mjs` — frames in and frames out per second, which is
  where a growing queue comes from.
- `tools/quality/make_source.py`, `tools/quality/analyze.py` — make the test
  signal, then compare the recording with it (null test, snr, gaps, spectrogram).
  `make_source_plain.py` makes the same signal without numpy.
- `tools/quality/gaprun.sh`, `tools/quality/features.sh` — the long runs at each
  host rate, and the feature and floor runs (`PHASE=hard FLOOR=50`).
- `cargo run --bin streamtest` — headless run of the same engine the plug-in
  uses, with a 440 hz test tone instead of the daw. set `SPC_WAV=` to feed it a
  wav file instead, `SPC_RATE=` for a host rate other than 48 khz, and
  `SPC_TEMPO=` to run the source slower or faster than the wall clock.

## known limits

measured here: chromium headless with an iphone user agent, phone page against
`cargo run --bin streamtest`, which runs the same engine the plug-in runs
(ring, resampler, opus, webrtc peer, http server).

- lossless path, page against `streamtest`: 3 072 kbps on the wire, 0 gaps in
  62 s at 48 khz, 44.1 khz and 96 khz, 0 gaps with the page blocked 120 ms every
  second, 0 gaps with two phones and mono on, jitter buffer settled at 60 ms.
- the delay on the phone page is measured, not inferred: the page compares the
  capture position in the stream with the position it is playing, so the wire,
  the socket, the queue and the browser are all in the number. 270 s with three
  reloads showed 106 ms at the start, 130 ms in the middle and 150 ms at worst;
  a source 2 % slow showed 100 / 106 / 118 ms and a 44.1 khz page with a source
  2 % fast showed 124 / 88 / 118 ms. every reload was back near 100 ms within a
  second and stayed there 60 s later.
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
- the macos build in a mac daw: ci compiles, packages and signs it on a macos
  runner and checks the architecture, the plist and the signature, but nobody
  here has a mac, a mac daw or a mac audio device, so it was never loaded in fl
  studio on macos.

## license

MIT, see [LICENSE](LICENSE). `Cargo.toml` says `license = "MIT"`.
