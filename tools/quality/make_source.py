#!/usr/bin/env python3
"""Make the test signal for the quality check.

2.5 s log sweep 100 Hz -> 10 kHz, then 3.5 s of a music-like phrase (chords,
bass, hats). Deterministic, 48 kHz, stereo, 16 bit. Not a commercial
recording: it is synthesised so the source is known exactly.

SPC_SECONDS=60 repeats the 6 s pattern into source-60s.wav, for the long gap
runs. SPC_DIR writes the file somewhere else. SPC_SIGNAL=sine-left writes the
itu-r bs.1770 reference: a 1 khz sine at -20 dbfs in one channel.
"""

import math
import os
import struct
import wave

import numpy as np

RATE = 48000
SWEEP = 2.5
MUSIC = 3.5
TOTAL = SWEEP + MUSIC


def sweep(n):
    t = np.arange(n) / RATE
    f0, f1 = 100.0, 10000.0
    k = math.log(f1 / f0) / SWEEP
    phase = 2 * math.pi * f0 * (np.exp(k * t) - 1) / k
    env = np.ones(n)
    fade = int(0.01 * RATE)
    env[:fade] = np.linspace(0, 1, fade)
    env[-fade:] = np.linspace(1, 0, fade)
    return 0.25 * env * np.sin(phase)


def music(n):
    out = np.zeros(n)
    t = np.arange(n) / RATE
    # three chords, one per bar
    chords = [(220.0, 277.18, 329.63), (196.0, 246.94, 293.66), (174.61, 220.0, 261.63)]
    bar = MUSIC / len(chords)
    for i, chord in enumerate(chords):
        start = int(i * bar * RATE)
        length = int(bar * RATE)
        seg = t[:length] - t[0]
        env = np.exp(-seg * 1.6)
        for hz in chord:
            for harm, gain in ((1, 1.0), (2, 0.35), (3, 0.18), (5, 0.07)):
                out[start:start + length] += 0.055 * gain * env * np.sin(
                    2 * math.pi * hz * harm * seg
                )
        # bass note on the root, one octave down
        out[start:start + length] += 0.12 * np.exp(-seg * 2.2) * np.sin(
            2 * math.pi * chord[0] / 2 * seg
        )
    # hats: short noise bursts every 0.25 s
    rng = np.random.default_rng(7)
    for k in range(int(MUSIC / 0.25)):
        start = int(k * 0.25 * RATE)
        length = int(0.05 * RATE)
        if start + length >= n:
            break
        noise = rng.standard_normal(length) * np.linspace(1, 0, length) ** 6
        out[start:start + length] += 0.05 * noise
    return out


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    out_dir = os.environ.get("SPC_DIR") or os.path.join(here, "..", "..", "docs", "quality")
    os.makedirs(out_dir, exist_ok=True)

    mono = np.concatenate([sweep(int(SWEEP * RATE)), music(int(MUSIC * RATE))])

    # SPC_SECONDS repeats the 6 s pattern: the long gap runs need 60 s
    want = float(os.environ.get("SPC_SECONDS", "0") or 0)
    name = "source.wav"
    if want > TOTAL:
        times = int(math.ceil(want / TOTAL))
        mono = np.tile(mono, times)[: int(want * RATE)]
        name = f"source-{int(round(want))}s.wav"

    # SPC_SIGNAL=sine-left: the itu-r bs.1770 reference. a 1 khz sine at
    # -20 dbfs in ONE channel reads -23.0 lufs; the same sine in both channels
    # reads 3 lu more (-20.0), because the two channels add up.
    signal = os.environ.get("SPC_SIGNAL")
    if signal in ("sine", "sine-left"):
        seconds = want if want > 0 else 10.0
        n = int(seconds * RATE)
        t = np.arange(n) / RATE
        tone = 0.1 * np.sin(2 * math.pi * 1000.0 * t)
        right = tone if signal == "sine" else np.zeros(n)
        pcm = np.clip(np.stack([tone, right], axis=1) * 32768.0, -32768, 32767).astype("<i2")
        suffix = "" if signal == "sine" else "-left"
        path = os.path.join(out_dir, f"sine{suffix}-{int(round(seconds))}s.wav")
        with wave.open(path, "wb") as w:
            w.setnchannels(2)
            w.setsampwidth(2)
            w.setframerate(RATE)
            w.writeframes(pcm.tobytes())
        print(f"{path}  {len(pcm) / RATE:.1f} s  {RATE} hz  1 khz at -20 dbfs  {signal}")
        return

    left = mono
    right = np.roll(mono, 0) * 0.97  # almost the same, a little wider

    peak = max(np.abs(left).max(), np.abs(right).max())
    scale = 0.7 / peak if peak > 0 else 1.0
    data = np.stack([left * scale, right * scale], axis=1)
    pcm = np.clip(data * 32767.0, -32768, 32767).astype("<i2")

    path = os.path.join(out_dir, name)
    with wave.open(path, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm.tobytes())

    print(f"{path}  {len(pcm) / RATE:.1f} s  {RATE} hz  stereo  {os.path.getsize(path)} bytes")


if __name__ == "__main__":
    main()
