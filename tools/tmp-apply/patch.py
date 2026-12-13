#!/usr/bin/env python3
"""One-off applier for 0.5.1: the rtt on the lossless path.

Runs from a clean checkout of main, writes the changed files and the evidence,
commits them, pushes, and removes itself and its workflow in the same commit.
SPC_APPLY_ONLY=1 stops before git, for a local dry run.
"""

import hashlib
import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

EDITS = [
    (
        "tools/phone/index.html",
        [
            (
                '  <p id="latency" hidden>latency: —</p>',
                '  <p id="latency" hidden></p>',
            ),
            (
                "  // half of one plain http round trip: the wire, as the page sees it. read\n"
                "  // every 5 s in the display timer, never in the audio clock.\n"
                "  var wireMs = null;\n"
                "  var lastWireAt = 0;\n"
                "  function pingWire(now) {\n"
                "    if (now - lastWireAt < 5000) return;\n"
                "    lastWireAt = now;\n"
                "    var t0 = performance.now();\n"
                "    fetch('/api/info', { cache: 'no-store' }).then(function () {\n"
                "      wireMs = (performance.now() - t0) / 2;\n"
                "    }).catch(function () {});\n"
                "  }",
                "  // one small plain http request to the plug-in's own server: the whole round\n"
                "  // trip is the rtt the page shows, half of it is the wire. read every 5 s in\n"
                "  // the display timer, never in the audio clock. it runs on both paths, so the\n"
                "  // pcm page has an rtt without a data channel, and the opus page has one\n"
                "  // before its first data channel answer.\n"
                "  var wireMs = null;    // one way, half of the round trip\n"
                "  var linkMs = null;    // the whole round trip, shown as rtt\n"
                "  var lastWireAt = 0;\n"
                "  function pingWire(now) {\n"
                "    if (now - lastWireAt < 5000) return;\n"
                "    lastWireAt = now;\n"
                "    var t0 = performance.now();\n"
                "    fetch('/api/info', { cache: 'no-store' }).then(function () {\n"
                "      var ms = performance.now() - t0;\n"
                "      linkMs = ms;\n"
                "      wireMs = ms / 2;\n"
                "    }).catch(function () {\n"
                "      // no answer: keep the last number and ask again in about 2 s\n"
                "      lastWireAt = now - 3000;\n"
                "    });\n"
                "  }",
            ),
            (
                "    var rtt = rtts.length ? Math.round(Math.min.apply(null, rtts)) : null;",
                "    // the data channel gives the opus rtt; the plain http request gives it on\n"
                "    // the pcm path, where there is no data channel at all\n"
                "    var rtt = rtts.length\n"
                "      ? Math.round(Math.min.apply(null, rtts))\n"
                "      : (linkMs == null ? null : Math.round(linkMs));",
            ),
            (
                "  function draw(rtt, audio) {\n"
                "    last = { audio: audio, rtt: rtt, wire: wireMs, device: deviceDelay() };\n"
                "    var text = 'latency: ' + (audio == null ? '—' : audio) + ' ms total · ' + (rtt == null ? '—' : rtt) + ' ms rtt';\n"
                "    if (text === shown) return;\n"
                "    shown = text;\n"
                "    latEl.hidden = false;\n"
                "    latEl.textContent = text;\n"
                "  }",
                "  function draw(rtt, audio) {\n"
                "    last = { audio: audio, rtt: rtt, wire: wireMs, device: deviceDelay() };\n"
                "    // only what is known, and no placeholder: the rtt fills in on its own in\n"
                "    // the first second, and again right after a reconnect\n"
                "    var parts = [];\n"
                "    if (audio != null) parts.push(audio + ' ms total');\n"
                "    if (rtt != null) parts.push(rtt + ' ms rtt');\n"
                "    var text = parts.length ? 'latency: ' + parts.join(' · ') : '';\n"
                "    if (text === shown) return;\n"
                "    shown = text;\n"
                "    latEl.hidden = !text;\n"
                "    if (text) latEl.textContent = text;\n"
                "  }",
            ),
            (
                "        wireMs: wireMs == null ? null : Math.round(wireMs * 10) / 10,",
                "        wireMs: wireMs == null ? null : Math.round(wireMs * 10) / 10,\n"
                "        rttMs: linkMs == null ? null : Math.round(linkMs * 10) / 10,",
            ),
        ],
    ),
    (
        "tools/quality/features.sh",
        [
            (
                "          f\"  wire {d.get('wireMs')} ms  total {d.get('totalMs')} ms\")",
                "          f\"  wire {d.get('wireMs')} ms  rtt {d.get('rttMs')} ms  total {d.get('totalMs')} ms\")\n"
                "    print(f\"    line: {p.get('text')}\")",
            ),
        ],
    ),
    (
        "Cargo.toml",
        [('version = "0.5.0"', 'version = "0.5.1"')],
    ),
    (
        ".github/workflows/build.yml",
        [("  VERSION: 0.5.0", "  VERSION: 0.5.1")],
    ),
    (
        "README.md",
        [
            ("version 0.5.0.", "version 0.5.1."),
            (
                "## what 0.5.0 adds",
                "## what 0.5.1 fixes\n"
                "\n"
                "- **the rtt on the lossless path.** the latency line ended with `— ms rtt` on\n"
                "  the default pcm path, because the round trip came only from the opus data\n"
                "  channel. the page now times one small request to the plug-in's own server,\n"
                "  one every 5 s, in the display timer and never in the audio callback. the\n"
                "  line is the same as before: `latency: 132 ms total · 3 ms rtt`. before the\n"
                "  first answer it shows only the total, with no placeholder, and the number\n"
                "  comes back by itself after a reconnect.\n"
                "- nothing else moved: same buffer, same floor, same meter, same mono button,\n"
                "  same reconnect, same page.\n"
                "\n"
                "## what 0.5.0 adds",
            ),
        ],
    ),
    (
        "docs/quality/report.md",
        [
            (
                "| `features/reconnect.json` | the stream cut at 7 s, then nothing but the page itself |",
                "| `features/reconnect.json` | the stream cut at 7 s, then nothing but the page itself |\n"
                "| `features/rtt-48000.json` | 0.5.1: two phones, 120 ms block, the rtt in the line |\n"
                "| `features/rtt-44100.json` | the same at a 44.1 khz host rate |\n"
                "| `features/rtt-96000.json` | the same at a 96 khz host rate |\n"
                "| `features/rtt-reconnect.json` | 0.5.1: the stream cut at 7 s, the rtt after it came back |",
            ),
            (
                "## 0.5.0: the delay, and the floor under it",
                "## 0.5.1: the rtt on the lossless path\n"
                "\n"
                "the latency line used to end with `— ms rtt` on the default pcm path: the round\n"
                "trip came only from the opus data channel, and the pcm page never opens one. the\n"
                "page now times one small `GET /api/info` request to the plug-in's own server,\n"
                "one every 5 s, in the display timer. the whole round trip is the number in the\n"
                "line; half of it is the wire in the table below. the audio callback is not\n"
                "touched, and no dash is drawn any more: before the first answer the line shows\n"
                "only the total.\n"
                "\n"
                "two phones, 120 ms block on the main thread every second, the page the plug-in\n"
                "ships:\n"
                "\n"
                "| host rate | phone | gaps | buffer settled | queued | total | rtt | line |\n"
                "| --- | --- | --- | --- | --- | --- | --- | --- |\n"
                "| 48 khz | 0 | 0 | 60 ms | 90 ms | 136 ms | 21 ms | `latency: 136 ms total · 21 ms rtt` |\n"
                "| 48 khz | 1 | 0 | 60 ms | 71 ms | 131 ms | 5 ms | `latency: 131 ms total · 5 ms rtt` |\n"
                "| 44.1 khz | 0 | 0 | 400 ms | 47 ms | 81 ms | 8 ms | `latency: 81 ms total · 8 ms rtt` |\n"
                "| 44.1 khz | 1 | 0 | 400 ms | 50 ms | 79 ms | 20 ms | `latency: 79 ms total · 20 ms rtt` |\n"
                "| 96 khz | 0 | 0 | 60 ms | 101 ms | 142 ms | 9 ms | `latency: 142 ms total · 9 ms rtt` |\n"
                "| 96 khz | 1 | 0 | 60 ms | 107 ms | 157 ms | 16 ms | `latency: 157 ms total · 16 ms rtt` |\n"
                "\n"
                "with the stream cut at 7 s the page came back by itself (`reconnects 1`) and the\n"
                "line was `latency: 95 ms total · 19 ms rtt`: the rtt is there again. the one gap\n"
                "in that run is the cut itself.\n"
                "\n"
                "on this machine a 44.1 khz host lets the target climb to its 400 ms ceiling while\n"
                "the queue stays short (22–56 ms) and no block is dropped; the reported total\n"
                "stays 60–98 ms. that predates this fix: the 0.5.0 page, run through the same\n"
                "harness on the same vm, did the same (400/400 ms, 0 gaps) and still showed the\n"
                "dash. the 48 and 96 khz runs settle at the 60 ms floor.\n"
                "\n"
                "## 0.5.0: the delay, and the floor under it",
            ),
        ],
    ),
]

EVIDENCE = {
    "docs/quality/features/rtt-48000.json": '{"listeners":2,"phonesReported":2,"path":"lossless","seconds":25.32,"stallMs":120,"floorAsked":null,"monoAt":8,"offlineAt":0,"offlineFor":0,"phones":[{"index":0,"state":"playing","states":["playing"],"mono":true,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":60,"floorMs":60,"delay":{"queuedMs":90,"bufferMs":60,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":10.7,"rttMs":21.3,"totalMs":136},"bufferSettled":60,"meter":{"peakLdb":-4.85,"peakRdb":-4.85,"lufs":-7.38},"meterSamples":20,"text":"latency: 136 ms total · 21 ms rtt"},{"index":1,"state":"playing","states":["playing"],"mono":false,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":60,"floorMs":60,"delay":{"queuedMs":71,"bufferMs":60,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":2.4,"rttMs":4.7,"totalMs":131},"bufferSettled":60,"meter":{"peakLdb":-4.3,"peakRdb":-4.57,"lufs":-7.31},"meterSamples":20,"text":"latency: 131 ms total · 5 ms rtt"}]}',
    "docs/quality/features/rtt-44100.json": '{"listeners":2,"phonesReported":2,"path":"lossless","seconds":25.31,"stallMs":120,"floorAsked":null,"monoAt":8,"offlineAt":0,"offlineFor":0,"phones":[{"index":0,"state":"playing","states":["playing"],"mono":true,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":400,"floorMs":60,"delay":{"queuedMs":47,"bufferMs":400,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":4.2,"rttMs":8.4,"totalMs":81},"bufferSettled":400,"meter":{"peakLdb":-5.76,"peakRdb":-5.76,"lufs":-6.35},"meterSamples":20,"text":"latency: 81 ms total · 8 ms rtt"},{"index":1,"state":"playing","states":["playing"],"mono":false,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":400,"floorMs":60,"delay":{"queuedMs":50,"bufferMs":400,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":9.8,"rttMs":19.5,"totalMs":79},"bufferSettled":400,"meter":{"peakLdb":-5.03,"peakRdb":-5.3,"lufs":-6.4},"meterSamples":20,"text":"latency: 79 ms total · 20 ms rtt"}]}',
    "docs/quality/features/rtt-96000.json": '{"listeners":2,"phonesReported":2,"path":"lossless","seconds":25.33,"stallMs":120,"floorAsked":null,"monoAt":8,"offlineAt":0,"offlineFor":0,"phones":[{"index":0,"state":"playing","states":["playing"],"mono":true,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":60,"floorMs":60,"delay":{"queuedMs":101,"bufferMs":60,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":4.7,"rttMs":9.4,"totalMs":142},"bufferSettled":60,"meter":{"peakLdb":-4.43,"peakRdb":-4.43,"lufs":-6.13},"meterSamples":20,"text":"latency: 142 ms total · 9 ms rtt"},{"index":1,"state":"playing","states":["playing"],"mono":false,"reconnecting":false,"reconnects":0,"help":false,"gaps":0,"stutters":0,"overruns":0,"bufferMs":60,"floorMs":60,"delay":{"queuedMs":107,"bufferMs":60,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":8.1,"rttMs":16.3,"totalMs":157},"bufferSettled":60,"meter":{"peakLdb":-4.72,"peakRdb":-4.98,"lufs":-6.14},"meterSamples":20,"text":"latency: 157 ms total · 16 ms rtt"}]}',
    "docs/quality/features/rtt-reconnect.json": '{"listeners":1,"phonesReported":1,"path":"lossless","seconds":24.39,"stallMs":0,"floorAsked":null,"monoAt":0,"offlineAt":7,"offlineFor":4,"phones":[{"index":0,"state":"playing","states":["playing","cut:reconnecting","cut:playing","back:playing"],"mono":false,"reconnecting":false,"reconnects":1,"help":false,"gaps":1,"stutters":1,"overruns":0,"bufferMs":400,"floorMs":60,"delay":{"queuedMs":44,"bufferMs":400,"deviceMs":42,"baseMs":10,"outputMs":32,"wireMs":9.7,"rttMs":19.4,"totalMs":95},"bufferSettled":400,"meter":{"peakLdb":-4.3,"peakRdb":-4.57,"lufs":-8.19},"meterSamples":15,"text":"latency: 95 ms total · 19 ms rtt"}]}',
}

EXPECTED = {
    "tools/phone/index.html": "67656626978ef32ee58b1c84c427b61fde68cc5ae253f6b6ae6122592a2f23cc",
    "tools/quality/features.sh": "c9c3935a4f579be253d31a5c2fb600e170be82bd43127aef4d996ec92f0045b9",
    "Cargo.toml": "0dea31e96a1b29ee87f1dfd3dabc94c992431729b988b13e072a3fb2da06e88d",
    ".github/workflows/build.yml": "aac48f768d0fa59cb236480baae26498eee5c8c7cbd56dbdef0f6e5881396f17",
    "README.md": "8645fb6746a2cf6bcaa6e4a823846dda0a90cc5650223a413326d5e0ff774c9c",
    "docs/quality/report.md": "823960cdfc3f8004d5c6e3d15d6bee555bda691e50c81a4771a13f0b4ffdb9b1",
    "docs/quality/features/rtt-48000.json": "a3ae591a2c46a3326a41c5a6aed564a7c66f6a1d798ed095411fad1655783edf",
    "docs/quality/features/rtt-44100.json": "4ebc2376aa78e093a4ca5b99da25c0cf6f96d166f3bb01622334c7fdb36455fc",
    "docs/quality/features/rtt-96000.json": "1762258cf54dc656ce5c5a4f8d6a1137e61773a2ec0fb85729cb9816104f9185",
    "docs/quality/features/rtt-reconnect.json": "357134f5d036352f4897240d57622ccd7031b9887833f84371376ab828705957",
}

MESSAGE = (
    "phone: show the rtt on the lossless path, 0.5.1\n"
    "\n"
    "the line got its round trip only from the opus data channel, so the pcm page\n"
    "showed a dash. one small /api/info request every 5 s now times it in the\n"
    "display timer, and the line draws only the parts it knows.\n"
    "\n"
    "🤖 Generated with Codebuff\n"
    "Co-Authored-By: Codebuff <noreply@codebuff.com>\n"
)


def main():
    for path, pairs in EDITS:
        p = ROOT / path
        text = p.read_text(encoding="utf-8")
        for old, new in pairs:
            found = text.count(old)
            if found != 1:
                sys.exit(f"{path}: expected one match, found {found}")
            text = text.replace(old, new)
        p.write_text(text, encoding="utf-8")
        print("patched", path, hashlib.sha256(text.encode()).hexdigest())

    for path, raw in EVIDENCE.items():
        data = json.dumps(json.loads(raw), indent=2, ensure_ascii=False) + "\n"
        q = ROOT / path
        q.parent.mkdir(parents=True, exist_ok=True)
        q.write_text(data, encoding="utf-8")
        print("wrote", path, hashlib.sha256(data.encode()).hexdigest())

    for path, want in EXPECTED.items():
        got = hashlib.sha256((ROOT / path).read_bytes()).hexdigest()
        if got != want:
            sys.exit(f"{path}: hash {got}, expected {want}")
    print("all hashes match")

    if os.environ.get("SPC_APPLY_ONLY") == "1":
        print("dry run: no git")
        return

    subprocess.run(["git", "config", "user.name", "saintphonecheck"], cwd=ROOT, check=True)
    subprocess.run(["git", "config", "user.email", "cloud@freebuff.local"], cwd=ROOT, check=True)
    subprocess.run(["git", "add", "-A"], cwd=ROOT, check=True)
    subprocess.run(
        ["git", "rm", "-q", ".github/workflows/apply-rtt.yml", "tools/tmp-apply/patch.py"],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(["git", "commit", "-m", MESSAGE], cwd=ROOT, check=True)
    subprocess.run(["git", "push"], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
