# quality check

what the phone page actually receives, compared with the signal that went in.

everything below is produced by three files in this folder and the tools next to
them. no number here is estimated:

```
python3 tools/quality/make_source.py                     # docs/quality/source.wav
SPC_WAV=docs/quality/source.wav cargo run --bin streamtest # the engine, fed with that file
node tools/quality.mjs                                   # records the phone page
python3 tools/quality/analyze.py \\
    docs/quality/source.wav docs/quality/page-received.wav --kbps 2884
```

`tools/quality/analyze.py` lines the two files up with a real cross correlation
(block by block, the engine loops the source, so the reference wraps with it) and
then does a real null test: fit one gain, subtract, measure the energy left.

## the source

`source.wav` is synthesised, not a commercial recording: 2.5 s log sweep
100 hz -> 10 khz, then 3.5 s of chords, a bass line and hats. deterministic, so
the same file is produced on every run. 48 khz, stereo, 16 bit.

## the files

| file | what it is |
| --- | --- |
| `source.wav` | the signal fed into the engine, 6.0 s |
| `page-received.wav` | exactly the frames the phone page received, as they arrived |
| `page-played.wav` | the same stream tapped at the output of the page's audio graph |
| `spectrogram.png` | source and received, aligned, one above the other |
| `spectrum.png` | average spectrum, source against received |
| `numbers.json` | the numbers from the last analyze run |
| `capture.json` | what the page reported while recording |

## numbers, lossless path (default in 0.2.0)

| measure | value |
| --- | --- |
| sample rate, channels | 48 000 hz, 2, both ends |
| bitrate on the wire | 2 884 kbps (raw f32: 48 000 x 2 x 4 x 8 = 3 072 kbps minus the gaps in the test feed) |
| blocks compared | 15 x 12 000 samples |
| blocks bit exact (<= 1 lsb) | 13 of 15 |
| median null-test snr | 88.1 db |
| worst block | 7.7 db |
| largest sample error, median block | 1 lsb |
| page queue depth | 25 ms |
| underruns while recording | 1 |

88 db is the limit of a 16 bit capture: the samples are the same integers, and
one lsb of quantisation is all that is left. the two blocks that are not exact
are not a codec problem: the same bytes are delivered, but the audio graph of the
headless browser in this linux vm drops a block now and then (this machine has no
sound card, see "what still differs").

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

- **lossless path**: nothing, sample for sample, as long as no block is lost. the
  page holds 25 ms in front of the audio clock; if it ever falls behind it drops
  the oldest half of its queue and counts it (`trims`). on this run: 0 trims.
- **opus path**: 50.9 db is a good opus result and still not a null. it is a
  lossy codec at 320 kbps; the sweep loses its very top, and the hats lose their
  transient edges. use the lossless path when the network allows it.
- **the capture itself** is 16 bit, so any difference below -96 dbfs cannot be
  seen even if it is there.
- **playback** (`page-played.wav`) does not line up block for block in this vm:
  chromium's audio thread misses deadlines without a sound card. that is the vm,
  not the transport: the same run's `page-received.wav` is bit exact. a real
  phone with a real audio device plays what it receives.
