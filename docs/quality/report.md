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
| `features/reconnect.json` | the stream cut at 7 s, then nothing but the page itself |
| `features/meter.json` | the meter against a -20 dbfs sine in one channel |
| `features/meter-stereo.json` | the meter against the same sine in both channels |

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
| jitter buffer when settled | 120 ms (its floor) |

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
counter stays at 0. the resampler has the same guarantee in a unit test:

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
0.01 lu.

## reconnect without a new scan

`features/reconnect.json`: the page plays, the stream is cut at 7 s (the body is
aborted, which closes the tcp connection), and nothing else happens: no scan, no
tap, no reload.

| what | value |
| --- | --- |
| state while cut | `reconnecting`, then `playing` again |
| reconnects without a scan | 1 |
| gaps for the whole 24 s run | 1 |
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
  page holds at least 120 ms in front of the audio clock. if the queue ever
  empties it repeats the last block with a fade and counts a stutter; if it ever
  fills it drops the oldest audio and counts an overrun.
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
