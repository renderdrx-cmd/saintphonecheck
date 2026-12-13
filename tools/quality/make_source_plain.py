#!/usr/bin/env python3
"""Same test signal as make_source.py, in plain python: no numpy needed.

2.5 s log sweep 100 Hz -> 10 kHz, then 3.5 s of a music-like phrase (chords,
bass, hats). 48 kHz, stereo, 16 bit. SPC_SECONDS repeats the 6 s pattern.

    SPC_SECONDS=60 SPC_DIR=/tmp python3 tools/quality/make_source_plain.py
"""

import math
import os
import struct
import wave

RATE = 48000
SWEEP = 2.5
MUSIC = 3.5
TOTAL = SWEEP + MUSIC


def tone(freq, n, amp, phase=0.0, decay=0.0):
    out = []
    for i in range(n):
        t = i / RATE
        env = 1.0 if decay == 0.0 else math.exp(-t / decay)
        out.append(amp * env * math.sin(2 * math.pi * freq * t + phase))
    return out


def pattern():
    n_sweep = int(SWEEP * RATE)
    n_music = int(MUSIC * RATE)
    left = []
    right = []

    f0, f1 = 100.0, 10000.0
    k = math.log(f1 / f0) / SWEEP
    for i in range(n_sweep):
        t = i / RATE
        phase = 2 * math.pi * f0 * (math.exp(k * t) - 1) / k
        v = 0.25 * math.sin(phase)
        left.append(v)
        right.append(v * 0.96)

    chords = [[220.0, 277.18, 329.63], [246.94, 311.13, 369.99], [196.0, 246.94, 293.66]]
    step = int(0.5 * RATE)
    for seg in range(int(math.ceil(MUSIC / 0.5))):
        notes = chords[seg % 3]
        for i in range(step):
            t = (seg * step + i) / RATE
            env = math.exp(-((i / RATE) % 0.5) / 0.35)
            l = sum(0.08 * math.sin(2 * math.pi * f * t) for f in notes) * env
            r = sum(0.08 * math.sin(2 * math.pi * f * t + 0.4) for f in notes) * env
            bass = 0.14 * math.sin(2 * math.pi * (notes[0] / 2) * t) * math.exp(-((i / RATE) % 0.5) / 0.5)
            hat = 0.0
            if (seg * step + i) % 6000 < 300:
                hat = 0.05 * (1.0 - ((seg * step + i) % 6000) / 300.0)
            left.append(l + bass + hat)
            right.append(r + bass + hat * 0.7)
    need = n_sweep + n_music
    while len(left) < need:
        left.append(0.0)
        right.append(0.0)
    return left[:need], right[:need]


def main():
    seconds = int(os.environ.get("SPC_SECONDS", "0") or 0)
    out_dir = os.environ.get("SPC_DIR", ".")
    left, right = pattern()
    total = len(left) if seconds <= 0 else int(seconds * RATE)
    path = os.path.join(out_dir, "source-60s.wav" if seconds > 0 else "source.wav")
    with wave.open(path, "wb") as f:
        f.setnchannels(2)
        f.setsampwidth(2)
        f.setframerate(RATE)
        frames = bytearray()
        for i in range(total):
            at = i % len(left)
            l = max(-1.0, min(1.0, left[at]))
            r = max(-1.0, min(1.0, right[at]))
            frames += struct.pack("<hh", int(l * 32767), int(r * 32767))
        f.writeframes(bytes(frames))
    print(f"{path}: {total} frames at {RATE} hz stereo")


if __name__ == "__main__":
    main()
