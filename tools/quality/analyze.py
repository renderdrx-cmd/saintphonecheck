#!/usr/bin/env python3
"""Compare what the phone page received with the source signal.

usage: analyze.py source.wav received.wav [--kbps 300] [--out docs/quality] [--label text]

Everything here is computed from the two files: the alignment is a real cross
correlation (the capture can drift or lose a block), the SNR is a real null
test after that alignment, and the pictures are drawn from the aligned
material. Gaps are runs of exact digital silence: the source has none, so any
such run is audio that never arrived.
"""

import argparse
import json
import os
import wave

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np

RATE = 48000
CAP_DB = 150.0


def read_wav(path):
    with wave.open(path, "rb") as w:
        channels = w.getnchannels()
        width = w.getsampwidth()
        rate = w.getframerate()
        raw = w.readframes(w.getnframes())
    if width != 2:
        raise SystemExit(f"{path}: expected 16 bit pcm, got {width * 8} bit")
    data = np.frombuffer(raw, dtype="<i2").astype(np.float64) / 32768.0
    return data.reshape(-1, channels), rate


def coarse_lag(source, received, probe=RATE):
    """Where source[0:1s] starts in the received signal."""
    a = source[:probe, 0]
    b = received[:, 0]
    n = 1 << int(np.ceil(np.log2(len(a) + len(b))))
    corr = np.fft.irfft(np.fft.rfft(b, n) * np.conj(np.fft.rfft(a, n)), n)
    hi = max(0, len(b) - len(a))
    return int(np.argmax(corr[: hi + 1]))


def best_fit(src_seg, rec, around, search):
    """Best position for src_seg in rec near `around`, and the gain there.

    One fft correlation over the search window: a loop over every lag would
    take minutes per block.
    """
    length = len(src_seg)
    lo = max(0, around - search)
    hi = min(len(rec), around + search + length)
    if hi - lo <= length:
        return None
    chunk = rec[lo:hi, 0]
    n = 1 << int(np.ceil(np.log2(len(chunk) + length)))
    corr = np.fft.irfft(np.fft.rfft(chunk, n) * np.conj(np.fft.rfft(src_seg, n)), n)
    first = max(0, around - search - lo)
    last = min(len(chunk) - length, around + search - lo)
    if last < first:
        return None
    band = corr[first : last + 1]
    k = int(np.argmax(band)) + first
    energy = float(np.dot(src_seg, src_seg)) or 1e-12
    return (float(corr[k]) / energy, lo + k)


def count_gaps(rec, min_run=256):
    """Runs of exact digital silence: a dropout the page could not cover.

    The source has no 256-sample run of zeros, so any such run is a gap.
    """
    silent = np.all(rec == 0.0, axis=1)
    pad = np.concatenate(([False], silent, [False]))
    starts = np.flatnonzero(~pad[:-1] & pad[1:])
    ends = np.flatnonzero(pad[:-1] & ~pad[1:])
    runs = ends - starts
    return int((runs >= min_run).sum()), [int(s) for s in starts[runs >= min_run][:50]]


def snr_of(src, rec, start):
    n = min(len(rec) - start, len(src))
    if n <= 0:
        return None
    src_cut = src[:n]
    rec_cut = rec[start : start + n]
    energy = float(np.sum(src_cut ** 2)) or 1e-12
    gain = float(np.sum(rec_cut * src_cut)) / energy
    diff = src_cut * gain - rec_cut
    snr = 10.0 * np.log10(energy / max(float(np.sum(diff ** 2)), 1e-12))
    return min(snr, CAP_DB), gain, float(np.max(np.abs(diff))) * 32768.0, n


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("source")
    ap.add_argument("received")
    ap.add_argument("--kbps", type=float, default=0.0, help="bitrate measured on the wire")
    ap.add_argument("--out", default="docs/quality")
    ap.add_argument("--label", default="lossless pcm")
    ap.add_argument("--segment", type=int, default=12000, help="samples per compared block")
    ap.add_argument("--numbers", default="numbers.json", help="file name for the json result")
    ap.add_argument("--no-pictures", action="store_true", help="skip the spectrogram and spectrum")
    ap.add_argument("--dpi", type=int, default=110, help="resolution of the pictures")
    args = ap.parse_args()

    os.makedirs(args.out, exist_ok=True)
    src, src_rate = read_wav(args.source)
    rec, rec_rate = read_wav(args.received)

    # the engine loops the source, so the reference wraps with it. the page is
    # expected to hand over the exact frames: compare at the coarse lag first,
    # and only search when a block does not match (that is a real dropout).
    lag = coarse_lag(src, rec)
    loop = len(src)
    src2 = np.vstack([src, src])
    at = lag
    aligned_src = []
    aligned_rec = []
    rows = []
    lost = 0

    while at + args.segment <= len(rec):
        s = (at - lag) % loop
        seg = src2[s : s + args.segment]
        direct = float(np.max(np.abs(rec[at : at + args.segment] - seg)))
        start = at
        if direct > 2.0:
            # lost or repeated frames: look for the signal again nearby
            fit = best_fit(seg[:, 0], rec, at, 48000 if not rows else 4096)
            if fit is None:
                lost += 1
                at += args.segment
                continue
            _gain, start = fit
            if abs(start - at) > args.segment // 2:
                lost += 1
                at += args.segment
                continue
        got = snr_of(seg, rec, start)
        if got is None:
            break
        snr, gain, maxdiff, n = got
        rows.append({"at": start, "snr": snr, "maxdiff": maxdiff})
        aligned_src.append(seg[:n])
        aligned_rec.append(rec[start : start + n])
        at = start + n

    if not rows:
        raise SystemExit("no block lined up: the received file does not contain the source")

    snrs = np.array([r["snr"] for r in rows])
    diffs = np.array([r["maxdiff"] for r in rows])
    exact = int((diffs <= 2.0).sum())

    src_cat = np.concatenate(aligned_src)
    rec_cat = np.concatenate(aligned_rec)

    gaps, gap_at = count_gaps(rec)
    seconds = len(rec) / rec_rate

    # spectrogram and spectrum of the aligned material
    if args.no_pictures:
        fig = None
    fig, axes = plt.subplots(2, 1, figsize=(9, 6), sharex=True)
    for ax, data, title in ((axes[0], src_cat[:, 0], "source"), (axes[1], rec_cat[:, 0], "received")):
        ax.specgram(data, NFFT=1024, Fs=src_rate, noverlap=768, cmap="magma", vmin=-140, vmax=-20)
        ax.set_title(title, fontsize=10, loc="left")
        ax.set_ylabel("hz")
    axes[1].set_xlabel("s")
    fig.tight_layout()
    if not args.no_pictures:
        fig.savefig(os.path.join(args.out, "spectrogram.png"), dpi=args.dpi)
    plt.close(fig)

    freqs = np.fft.rfftfreq(len(src_cat), 1 / src_rate)
    win = np.hanning(len(src_cat))
    fig, ax = plt.subplots(figsize=(9, 3.5))
    ax.plot(freqs, 20 * np.log10(np.abs(np.fft.rfft(src_cat[:, 0] * win)) + 1e-9), lw=0.6, label="source")
    ax.plot(freqs, 20 * np.log10(np.abs(np.fft.rfft(rec_cat[:, 0] * win)) + 1e-9), lw=0.6, alpha=0.8, label="received")
    ax.set_xscale("log")
    ax.set_xlim(20, 20000)
    ax.set_ylim(-160, 0)
    ax.set_xlabel("hz")
    ax.set_ylabel("db")
    ax.legend(fontsize=8, frameon=False)
    ax.set_title("spectrum, left channel, aligned material", fontsize=10, loc="left")
    fig.tight_layout()
    if not args.no_pictures:
        fig.savefig(os.path.join(args.out, "spectrum.png"), dpi=args.dpi)
    plt.close(fig)

    result = {
        "label": args.label,
        "source": {"rate": src_rate, "channels": int(src.shape[1]), "samples": int(len(src))},
        "received": {"rate": rec_rate, "channels": int(rec.shape[1]), "samples": int(len(rec))},
        "blocks": len(rows),
        "blockSamples": args.segment,
        "bitExactBlocks": exact,
        "medianSnrDb": round(float(np.median(snrs)), 2),
        "minSnrDb": round(float(np.min(snrs)), 2),
        "maxSnrDb": round(float(np.max(snrs)), 2),
        "medianMaxDiffLsb": round(float(np.median(diffs)), 2),
        "comparedSamples": int(len(src_cat)),
        "firstLagSamples": lag,
        "bitrateKbps": args.kbps,
        "receivedSeconds": round(seconds, 2),
        "lostBlocks": lost,
        "gaps": gaps,
        "gapsPer10s": round(gaps / seconds * 10.0, 2) if seconds else 0.0,
        "gapAtSamples": gap_at[:10],
    }
    print(json.dumps(result, indent=2, default=float))
    with open(os.path.join(args.out, args.numbers), "w") as f:
        json.dump(result, f, indent=2)


if __name__ == "__main__":
    main()
