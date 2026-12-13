# quality check

what the phone page actually receives, compared with the signal that went in.

everything below is produced by the files in this folder and the tools next to
them. no number here is estimated:

```
python3 tools/quality/make_source.py                      # docs/quality/source.wav
SPC_SECONDS=60 python3 tools/quality/make_source.py       # source-60s.wav, for the long runs
SPC_SIGNAL=sine-left python3 tools/quality/make_source.py # sine-left-10s.wav, the meter reference
SPC_WAV=docs/quality/source.wav cargo run --bin streamtest # the engine, fed with that file
node tools/quality.mjs                                    # records the phone page
python3 tools/quality/analyze.py docs/quality/source.wav \
    docs/quality/page-received.wav --kbps 3072
tools/quality/gaprun.sh                                   # the 60 s runs at each host rate
tools/quality/features.sh                                 # meter, mono, two phones, reconnect
tools/quality/features.sh PHASE=hard                      # the 200 ms block every second
FLOOR=50 tools/quality/features.sh PHASE=hard             # the same at a lower floor
```

`tools/quality/analyze.py` finds the capture inside the source with a real cross
correlation (the engine loops the source, so the reference wraps with it), then
does a real null test: fit one gain, subtract, measure the energy left. it also
counts gaps, which are runs of 256 samples of exact digital silence: the source
has none, so any such run is audio that never arrived.

## the source

`source.wav` is synthesised, not a commercial recording: 2.5 s log sweep
100 hz → 10 khz, then 3.5 s of chords, a bass line and hats. deterministic, so
the same file is produced on every run. 48 khz, stereo, 16 bit. `SPC_SECONDS=60`
repeats that pattern to `source-60s.wav` for the long runs, and
`SPC_SIGNAL=sine-left` writes a 1 khz sine at exactly -20 dbfs in the left
channel, which is the itu-r BS.1770 reference for the loudness meter.

## the files

the wav captures are 3.8 mb each and are **not** in the repository: the scripts
above make the sources, and `node tools/quality.mjs` makes the captures. the
report, the numbers, the pictures and the feature runs are here.

| file | what it is |
| --- | --- |
| `report.md` | this file |
| `numbers.json` | the numbers from the last analyze run |
| `capture.json` | what the page reported while recording |
| `spectrogram.png` | source and received, aligned, one above the other |
| `spectrum.png` | average spectrum, source against received |
| `features/feat-48000.json` | two phones, 120 ms block every second, mono on phone 0 |
| `features/feat-44100.json` | the same at a 44.1 khz host rate |
| `features/feat-96000.json` | the same at a 96 khz host rate |
| `features/hard-48000.json` | two phones, a 200 ms block every second, floor 60 ms |
| `features/hard-44100.json` | the same at a 44.1 khz host rate |
| `features/hard-96000.json` | the same at a 96 khz host rate |
| `features/reconnect.json` | the stream cut at 7 s, then nothing but the page itself |
| `features/rtt-48000.json` | 0.5.1: two phones, 120 ms block, the rtt in the line |
| `features/rtt-44100.json` | the same at a 44.1 khz host rate |
| `features/rtt-96000.json` | the same at a 96 khz host rate |
| `features/rtt-reconnect.json` | 0.5.1: the stream cut at 7 s, the rtt after it came back |
| `features/target-48000.json` | 0.5.2: two phones, 120 ms block, the target and the queue |
| `features/target-44100.json` | the same at a 44.1 khz host rate |
| `features/target-96000.json` | the same at a 96 khz host rate |
| `features/target-hard-48000.json` | 0.5.2: the same with a 200 ms block every second |
| `features/target-hard-44100.json` | the same at a 44.1 khz host rate |
| `features/target-hard-96000.json` | the same at a 96 khz host rate |
| `features/target-reconnect.json` | 0.5.2: the stream cut at 7 s, the target back at the floor |
| `features/auth-token.json` | 0.5.3: the http codes without and with the token |
| `features/meter.json` | the meter against a -20 dbfs sine in one channel |
| `features/meter-stereo.json` | the meter against the same sine in both channels |

## 0.5.3: the audit, and four fixes

the audit is in `docs/audit.md`. it found 18 items: 2 unsafe, 3 broken (one
rare), and the rest cosmetic or dead code. four are fixed, the rest are written
down and left. one test per fixed item:

| fix | test | result |
| --- | --- | --- |
| the token on the stream and the api | `PHASE=auth` in the harness, real http | `/pcm` 403 without, 200 with; `/api/info` 403 without, 200 with; `/` 200 |
| the token check itself | `cargo test a_request_without_the_token_is_refused` | ok |
| the page still loads without a token | `cargo test the_page_loads_without_a_token_but_the_audio_does_not` | ok |
| the line cap | `cargo test a_line_longer_than_the_cap_is_refused` | ok |
| the rate change | `cargo test resampler_follows_a_rate_change` | ok |

two phones, 120 ms block on the main thread every second, the page loaded with
the token like a phone that scanned the qr code:

| host rate | phone | gaps | target | queue settled / median |
| --- | --- | --- | --- | --- |
| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 107 / 107 ms · 95 / 100 ms |
| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 52 / 53 ms · 65 / 58 ms |
| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 101 / 106 ms · 94 / 109 ms |

the same with a 200 ms block every second:

| host rate | phone | gaps | target | queue settled / median |
| --- | --- | --- | --- | --- |
| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 104 / 85 ms · 92 / 85 ms |
| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 64 / 46 ms · 65 / 46 ms |
| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 89 / 135 ms · 86 / 120 ms |

every run: 0 gaps, target and target max 60 ms, no growth. the audio callback
was not touched by any of this.

## 0.5.2: the target that ran to the ceiling

at a 44.1 khz host the target climbed to its 400 ms ceiling while the queue sat
at 20–56 ms and no block was dropped. the growth log from the harness named the
line: `if (pcm.frames < pcm.target >> 1)` in the player. the test compared the
queue with half of the *target*, not with a fixed thin line, so one dip raised
the target, the bar rose with it, and the test then fired on every audio block
(197 times in one 25 s run), 10 ms at a time, up to the ceiling. the calm rule
could never pull it back, because the shrink test asked for a queue 100 ms above
the target.

the context was 48000 hz in every run, so the unit was not the cause: the player
takes frames out of the same 48 khz stream, and the queue is counted in frames,
not ms. the repeat rule fired 0 times at 44.1 khz: nothing real happened on the
line.

the fix: the target moves only on real events. a repeated block raises it at
once by 50 ms; 5 s without one lets it come back to the floor, 5 ms per 300 ms,
or 20 ms per 300 ms while it is more than 50 ms above the queue. the thin test
is gone: growing the target while the player is running adds no audio, it only
pushes the start of the next page further out.

two phones, 120 ms block on the main thread every second:

| host rate | phone | gaps | target | target max | queue settled | queue median |
| --- | --- | --- | --- | --- | --- | --- |
| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 98 / 99 ms | 96 / 104 ms |
| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 45 / 49 ms | 50 / 53 ms |
| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 94 / 97 ms | 98 / 100 ms |

the same with a 200 ms block every second:

| host rate | phone | gaps | target | target max | queue settled | queue median |
| --- | --- | --- | --- | --- | --- | --- |
| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 93 / 95 ms | 97 / 99 ms |
| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 28 / 32 ms | 43 / 56 ms |
| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 77 / 103 ms | 81 / 102 ms |

every run ends at the 60 ms floor and never above it: `grows {repeat: 0,
shrink: 0, setup: 1}` in all six. a real cut still raises it, as it should: two
repeats at 7.5 s took the target to 160 ms, and the calm rule brought it back to
60 ms by 13.8 s (2 gaps, both during the cut).

## 0.5.1: the rtt on the lossless path

the latency line used to end with `— ms rtt` on the default pcm path: the round
trip came only from the opus data channel, and the pcm page never opens one. the
page now times one small `GET /api/info` request to the plug-in's own server,
one every 5 s, in the display timer. the whole round trip is the number in the
line; half of it is the wire in the table below. the audio callback is not
touched, and no dash is drawn any more: before the first answer the line shows
only the total.

two phones, 120 ms block on the main thread every second, the page the plug-in
ships:

| host rate | phone | gaps | buffer settled | queued | total | rtt | line |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 48 khz | 0 | 0 | 60 ms | 90 ms | 136 ms | 21 ms | `latency: 136 ms total · 21 ms rtt` |
| 48 khz | 1 | 0 | 60 ms | 71 ms | 131 ms | 5 ms | `latency: 131 ms total · 5 ms rtt` |
| 44.1 khz | 0 | 0 | 400 ms | 47 ms | 81 ms | 8 ms | `latency: 81 ms total · 8 ms rtt` |
| 44.1 khz | 1 | 0 | 400 ms | 50 ms | 79 ms | 20 ms | `latency: 79 ms total · 20 ms rtt` |
| 96 khz | 0 | 0 | 60 ms | 101 ms | 142 ms | 9 ms | `latency: 142 ms total · 9 ms rtt` |
| 96 khz | 1 | 0 | 60 ms | 107 ms | 157 ms | 16 ms | `latency: 157 ms total · 16 ms rtt` |

with the stream cut at 7 s the page came back by itself (`reconnects 1`) and the
line was `latency: 95 ms total · 19 ms rtt`: the rtt is there again. the one gap
in that run is the cut itself.

on this machine a 44.1 khz host lets the target climb to its 400 ms ceiling while
the queue stays short (22–56 ms) and no block is dropped; the reported total
stays 60–98 ms. that predates this fix: the 0.5.0 page, run through the same
harness on the same vm, did the same (400/400 ms, 0 gaps) and still showed the
dash. the 48 and 96 khz runs settle at the 60 ms floor.

## 0.5.0: the delay, and the floor under it

the delay on the lossless path is four things: the audio in the jitter buffer,
the wire, what the browser adds after the queue, and (on the opus path only) its
own jitter buffer and decode. the harness reads each one from the page, so the
sum is measured, not guessed. one page of the 48 khz run, two phones open:

| part | how it is measured | 0.4.0 | 0.5.0 |
| --- | --- | --- | --- |
| buffer floor | the page's `target` | 120 ms | **60 ms** |
| audio queued at the sample | `queuedMs` | 161–232 ms | 72–109 ms |
| wire, one way | half of one http round trip to `/api/info` | 1–10 ms | 4–10 ms |
| what the browser adds | `baseLatency` + `outputLatency` | 42 ms | 42 ms (10 + 32, chrome headless here) |
| **total the page reports** | queued + browser | — (the old line showed the queue only) | **91–153 ms** |
| opus path | its own webrtc jitter buffer + decode | not measurable here | not measurable here |

the 42 ms of browser output is from this vm's chromium. a phone adds its own
output latency on top; that part the page cannot remove and this report does
not claim to know it.

### the floor scan

same harness, two pages at once, mono pressed on page 0, 25 s per run, the
injected block every second. `FLOOR=` asks the page for a lower floor; the
default is the floor that ships.

| floor | 120 ms block: 48 / 44.1 / 96 khz | 200 ms block: 48 / 44.1 / 96 khz |
| --- | --- | --- |
| 80 ms | 0 / 0 / 0 gaps | 0 / 0 / 0 gaps |
| 60 ms | 0 / 0 / 0 gaps (run twice) | 0 / 0 / 0 gaps (run twice) |
| 50 ms | 0 / **1** / 0 gaps | 0 / 0 / 0 gaps |
| 40 ms | 0 / **1** / 0 gaps | 0 / **1** / 0 gaps |

zero gaps means the page's own counter (`stutters + overruns`) stayed at 0 for
the whole run. the break point is at 44.1 khz, where the resampler hands over
chunks of its own size: 50 ms already drops one block there, 40 ms drops one in
both cases, and 60 ms held in every run, twice.

**so 60 ms is the new default**, and 50 ms is where the line breaks. the floor
is not split per path: opus does not use this buffer, it has its own webrtc
jitter buffer with a 60 ms target, so there is nothing to lower there.

### the hard case, with the shipped default

the 200 ms block every second is a phone on a busy wifi: the page gets no main
thread for 200 ms, then catches up in one burst.

| host rate | phone | gaps | buffer settled | queued | browser | total |
| --- | --- | --- | --- | --- | --- | --- |
| 48 000 hz | 0 | 0 | 60 ms | 95 ms | 42 ms | 148 ms |
| 48 000 hz | 1 | 0 | 60 ms | 99 ms | 42 ms | 138 ms |
| 44 100 hz | 0 | 0 | 70 ms | 37 ms | 42 ms | 91 ms |
| 44 100 hz | 1 | 0 | 400 ms | 40 ms | 42 ms | 77 ms |
| 96 000 hz | 0 | 0 | 60 ms | 101 ms | 42 ms | 123 ms |
| 96 000 hz | 1 | 0 | 60 ms | 83 ms | 42 ms | 115 ms |

at 44.1 khz the target climbed (to 70 ms on one page, to its 400 ms ceiling on
the other) instead of dropping a block: the growth rule did its job.

what a 60 ms floor costs when the line really goes away: in the reconnect run
the new buffer repeated its block twice over the 4 s cut (2 gaps) where 120 ms
repeated it once. that is the trade the floor makes, and it is why the counter
is on the page.

## numbers, lossless path (default since 0.2.0)

| measure | value |
| --- | --- |
| sample rate, channels | 48 000 hz, 2, both ends |
| bitrate on the wire | 3 072 kbps (raw f32: 48 000 × 2 × 4 × 8) |
| blocks compared | 61 × 12 000 samples |
| blocks within 1 lsb | 55 of 61 |
| median null-test snr | 82.1 db |
| worst block | 67.7 db |
| largest sample error, median block | 1.03 lsb |
| gaps (runs of exact silence ≥ 256 samples) | 0 |
| gaps per 10 s | 0 |
| stutter counter on the page | 0 |
| jitter buffer when settled | 60 ms (its floor, since 0.5.0) |

82 db is the limit of a 16 bit capture: the samples are the same numbers, and the
residue is one lsb of rounding in the wav writer, not a codec. there is no
compression and no processing anywhere in that path.

## dropouts, 62 s per host rate

one browser per run, page against the engine, `tools/quality/gaprun.sh`,
`DURATION=62`:

| host rate | gaps | stutter counter | buffer | wire |
| --- | --- | --- | --- | --- |
| 48 000 hz | 0 | 0 | 120 ms | 3 072 kbps |
| 44 100 hz | 0 | 0 | 120 ms | 3 065 kbps |
| 96 000 hz | 0 | 0 | 120 ms | 3 072 kbps |
| 48 000 hz, page main thread blocked 120 ms every second | 0 | 0 | 120 ms | 3 073 kbps |

the last row is the important one. `STALL=120` stops the page's own thread for
120 ms once a second, which is what a phone on wifi does to its network reader.
the audio clock reads from a queue it does not share, so the run plays on and the
counter stays at 0. the buffer column is from 0.4.0; the 0.5.0 runs repeat the
same shape at a 60 ms floor and are above. the resampler has the same guarantee
in a unit test:

```
cargo test --no-default-features --lib
```

`resampler_has_no_seam_at_44100_48000_96000` pushes 60 s of a ramp through the
resampler at each rate and asserts that every output step is the same size (a
dropped or repeated frame changes one step) and that the output length matches
the input length. it passes at 44.1, 48 and 96 khz.

## the features of 0.4.0, measured

`tools/quality/features.sh` opens the real page against the real engine. the
runs below have **two pages at the same time**, the 120 ms block injected every
second, and the `mono` button pressed on page 0 after 8 s:

| host rate | phone 0 gaps | phone 1 gaps | buffer each | listeners the editor sees | mono | meter on page 0 |
| --- | --- | --- | --- | --- | --- | --- |
| 48 000 hz | 0 | 0 | 120 ms | 2 | on | peak -5.8 / -5.8 db, short-term -6.7 lufs |
| 44 100 hz | 0 | 0 | 120 ms | 2 | on | peak -7.9 / -7.9 db, short-term -5.9 lufs |
| 96 000 hz | 0 | 0 | 120 ms | 2 | on | peak -5.4 / -5.4 db, short-term -6.1 lufs |

`listeners` is the number `/api/info` reports, and the editor line
`2 phones connected` reads the same count. mono is visible in the numbers: the
two peaks are equal on the page that pressed the button, and different on the
other one. neither page lost a block when the second phone joined, and neither
lost a block when mono was switched on.

the meter numbers above are from the music source, so only the equality and the
sanity of the range matter. the meter is checked against a known signal below.
these runs were made with 0.4.0 and its 120 ms floor; the 0.5.0 runs of the same
shape are in the floor scan above and in `features/feat-*` and
`features/hard-*`, all with 0 gaps.

## the meter against the reference sine

`features/meter.json`, one page, `SPC_SIGNAL=sine-left`, 1 khz at -20 dbfs in the
left channel only:

| what | expected (itu-r bs.1770) | measured |
| --- | --- | --- |
| peak left | -20.0 dbfs | -20.0 dbfs |
| peak right | silence | -inf dbfs |
| short-term loudness | -23.0 lufs | **-23.01 lufs** |

`features/meter-stereo.json`, the same sine in both channels:

| what | expected | measured |
| --- | --- | --- |
| peak left and right | -20.0 dbfs | -20.0 dbfs each |
| short-term loudness | -20.0 lufs | **-20.0 lufs** |

that 3 lu difference is not an error. BS.1770 adds the channels up, so a sine in
both channels is 3 lu louder than the same sine in one channel. the -23.0 lufs
reference in the standard is the one-channel case, and the meter hits it within
0.01 lu. since 0.5.0 the peak holds until the display reads it, so a steady sine
reads its true peak and not a decayed value.

## reconnect without a new scan

`features/reconnect.json`: the page plays, the stream is cut at 7 s (the body is
aborted, which closes the tcp connection), and nothing else happens: no scan, no
tap, no reload.

| what | value |
| --- | --- |
| state while cut | `reconnecting`, then `playing` again |
| reconnects without a scan | 1 |
| gaps for the whole 24 s run | 1 at a 120 ms floor, 2 at 60 ms |
| buffer after the cut | grew to its 400 ms ceiling, then shrank again |
| session token | in the url (`?s=`) and in localStorage |

one gap is the 4 s of silence itself: the queue emptied once, the player held its
last block with a fade, and the counter went up by one. it does not run away.

## numbers, opus path (fallback, 320 kbps)

measured inside the engine with a reference decoder, on the same source, so the
two settings can be compared directly:

| setting | wire bitrate | codec round trip snr |
| --- | --- | --- |
| old: library defaults, 64 kbps, complexity 9 | 68 kbps | 42.7 db |
| new: 320 kbps, complexity 10, 20 ms frames, fec off, dtx off | 320 kbps | 50.9 db |

the browser side of the opus path could not be checked on this machine: chromium
here has no audio output device, so it receives the packets and never decodes
them (`totalSamplesReceived` stays 0, `packetsDiscarded` counts every packet).
that is a limit of this vm, not of the path. run `node tools/quality.mjs` on a
machine with a sound card to capture the opus path the same way
(`PATH=opus node tools/quality.mjs`).

## what still differs from the source, and why

- **lossless path**: nothing, sample for sample, as long as no chunk is lost. the
  page holds at least 60 ms in front of the audio clock since 0.5.0. if the queue
  ever empties it repeats the last block with a fade and counts a stutter; if it
  ever fills it drops the oldest audio and counts an overrun.
- **mono** sums the two channels at 0.5 each in the player, after the jitter
  buffer. the stream, the buffer and the counters do not change.
- **the meter** reads the samples that go to the speakers, so it shows what the
  phone plays, not what the engine sends. it is BS.1770 short-term (3 s) without
  gating and without true peak.
- **opus path**: 50.9 db is a good opus result and still not a null. it is a
  lossy codec at 320 kbps; the sweep loses its very top, and the hats lose their
  transient edges. use the lossless path when the network allows it.
- **the capture itself** is 16 bit, so any difference below −96 dbfs cannot be
  seen even if it is there.
- **playback** (`page-played.wav`) does not line up block for block in this vm:
  chromium's audio thread misses deadlines without a sound card. that is the vm,
  not the transport: the same run's `page-received.wav` is sample exact. a real
  phone with a real audio device plays what it receives.
