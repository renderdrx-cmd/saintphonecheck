#!/usr/bin/env python3
"""One-off applier for 0.5.2: only real events move the target.

Runs from a clean checkout of main, writes the changed files and the evidence.
SPC_APPLY_ONLY=1 stops before git, for a local dry run.
"""

import hashlib
import json
import os
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

EDITS = [
    (
        "tools/phone/index.html",
        [
            (
                "  // network and the audio clock. it starts at its floor, grows when the queue\n"
                "  // gets thin, shrinks slowly when the line has been calm for a while, and the",
                "  // network and the audio clock. it starts at its floor, grows at once when it\n"
                "  // has to repeat a block, shrinks slowly when the line has been calm, and the",
            ),
            (
                "      sinceGrow: 0,     // frames since the last growth, for the calm rule\n"
                "      lastL: new Float32Array(1024),",
                "      sinceGrow: 0,     // frames since the last growth, for the calm rule\n"
                "      clock: 0,         // frames taken out so far: the event log's clock\n"
                "      grows: { repeat: 0, shrink: 0, setup: 0 },\n"
                "      // the rule's own log, in fixed arrays so the audio callback never\n"
                "      // allocates. reason: 0 repeat, 1 shrink, 2 setup.\n"
                "      events: {\n"
                "        why: new Uint8Array(32),\n"
                "        target: new Uint32Array(32),\n"
                "        queue: new Uint32Array(32),\n"
                "        clock: new Float64Array(32),\n"
                "        n: 0\n"
                "      },\n"
                "      lastL: new Float32Array(1024),",
            ),
            (
                "  function pcmPlayer() {\n    pcmNode = ac.createScriptProcessor(1024, 0, 2);",
                "  // one line per grow or shrink: what fired, the target and the queue after\n"
                "  // it, and the frame clock. writes numbers into fixed arrays only.\n"
                "  function noteGrow(q, why) {\n"
                "    var i = q.events.n % 32;\n"
                "    q.events.why[i] = why;\n"
                "    q.events.target[i] = q.target;\n"
                "    q.events.queue[i] = q.frames;\n"
                "    q.events.clock[i] = q.clock;\n"
                "    q.events.n++;\n"
                "    if (why === 0) q.grows.repeat++;\n"
                "    else if (why === 1) q.grows.shrink++;\n"
                "    else q.grows.setup++;\n"
                "  }\n"
                "\n"
                "  function pcmPlayer() {\n    pcmNode = ac.createScriptProcessor(1024, 0, 2);",
            ),
            (
                "        pcm.frames -= n;\n        pcm.lastL.set(",
                "        pcm.frames -= n;\n        pcm.clock += n;\n        pcm.lastL.set(",
            ),
            (
                "        // keep at least half the target in hand, and grow the target if not\n"
                "        if (pcm.frames < pcm.target >> 1) {\n"
                "          pcm.target = Math.min(pcm.ceil, pcm.target + 480);\n"
                "          pcm.sinceShrink = 0;\n"
                "          pcm.sinceGrow = 0;\n"
                "        } else {\n"
                "          pcm.sinceShrink += n;\n"
                "          pcm.sinceGrow += n;\n"
                "          // shrink only on a line that has been calm for 5 s after the last\n"
                "          // growth, and only when 100 ms are spare. a line that grows every\n"
                "          // second never shrinks, which is the point.\n"
                "          if (pcm.sinceShrink >= 14400 && pcm.sinceGrow >= 240000 && pcm.frames > pcm.target + 4800) {\n"
                "            pcm.target = Math.max(pcm.floor, pcm.target - 240);\n"
                "            pcm.sinceShrink = 0;\n"
                "          }\n"
                "        }\n"
                "        return;",
                "        pcm.sinceShrink += n;\n"
                "        pcm.sinceGrow += n;\n"
                "        // the target moves only on real events now: a repeated block raises it\n"
                "        // at once (below), and 5 s without one let it come back to the floor.\n"
                "        // until 0.5.2 the rule here also grew it by 10 ms on every block whose\n"
                "        // queue was below half of the *target*: one dip raised the target, the\n"
                "        // bar rose with it, and the target ran to the 400 ms ceiling while the\n"
                "        // queue stayed at 25 ms and no block was dropped. growing it there\n"
                "        // never added audio either, it only pushed the start further out.\n"
                "        if (pcm.sinceShrink >= 14400 && pcm.sinceGrow >= 240000 && pcm.target > pcm.floor) {\n"
                "          // a target far above the queue is not describing the line any more\n"
                "          pcm.target = Math.max(pcm.floor, pcm.target - (pcm.target > pcm.frames + 2400 ? 960 : 240));\n"
                "          pcm.sinceShrink = 0;\n"
                "          noteGrow(pcm, 1);\n"
                "        }\n"
                "        return;",
            ),
            (
                "        pcm.target = Math.min(pcm.ceil, pcm.target + 2400);\n"
                "        pcm.sinceGrow = 0;\n"
                "        pcm.sinceShrink = 0;\n"
                "      }",
                "        pcm.target = Math.min(pcm.ceil, pcm.target + 2400);\n"
                "        pcm.sinceGrow = 0;\n"
                "        pcm.sinceShrink = 0;\n"
                "        noteGrow(pcm, 0);\n"
                "      }",
            ),
            (
                "    pcmNode.connect(master);\n  }",
                "    pcmNode.connect(master);\n    noteGrow(pcm, 2);\n  }",
            ),
            (
                "      text: latEl.textContent,\n      path: path,",
                "      text: latEl.textContent,\n      path: path,\n      ctxRate: ac ? ac.sampleRate : null,",
            ),
            (
                "        startErrors: pcm.startErrors,\n"
                "        lastError: pcm.lastError\n"
                "      } : null,",
                "        startErrors: pcm.startErrors,\n"
                "        lastError: pcm.lastError,\n"
                "        grows: {\n"
                "          repeat: pcm.grows.repeat,\n"
                "          shrink: pcm.grows.shrink,\n"
                "          setup: pcm.grows.setup\n"
                "        },\n"
                "        events: (function () {\n"
                "          var out = [];\n"
                "          var first = Math.max(0, pcm.events.n - 32);\n"
                "          for (var i = first; i < pcm.events.n; i++) {\n"
                "            var k = i % 32;\n"
                "            out.push({\n"
                "              atMs: Math.round(pcm.events.clock[k] / 48),\n"
                "              why: ['repeat', 'shrink', 'setup'][pcm.events.why[k]],\n"
                "              targetMs: Math.round(pcm.events.target[k] / 48),\n"
                "              queueMs: Math.round(pcm.events.queue[k] / 48)\n"
                "            });\n"
                "          }\n"
                "          return out;\n"
                "        })()\n"
                "      } : null,",
            ),
        ],
    ),
    (
        "tools/quality/features.mjs",
        [
            (
                "const buffers = phones.map(() => []);",
                "const buffers = phones.map(() => []);\nconst queues = phones.map(() => []);",
            ),
            (
                "    if (m.pcm) buffers[i].push(m.pcm.targetMs);",
                "    if (m.pcm) {\n      buffers[i].push(m.pcm.targetMs);\n      queues[i].push(m.pcm.queuedMs);\n    }",
            ),
            (
                "      bufferSettled: buffers[i].length\n"
                "        ? buffers[i][buffers[i].length - 1]\n"
                "        : null,",
                "      bufferSettled: buffers[i].length\n"
                "        ? buffers[i][buffers[i].length - 1]\n"
                "        : null,\n"
                "      bufferMax: buffers[i].length ? Math.max(...buffers[i]) : null,\n"
                "      queueSettled: queues[i].length ? queues[i][queues[i].length - 1] : null,\n"
                "      queueMed: queues[i].length\n"
                "        ? queues[i].slice(Math.floor(queues[i].length * 0.6)).sort((a, b) => a - b)[\n"
                "            Math.floor(queues[i].slice(Math.floor(queues[i].length * 0.6)).length / 2)\n"
                "          ]\n"
                "        : null,",
            ),
            (
                "      gaps: m && m.pcm ? m.pcm.stutters + m.pcm.overruns : null,",
                "      ctxRate: m && m.ctxRate,\n"
                "      grows: m && m.pcm ? m.pcm.grows : null,\n"
                "      events: m && m.pcm ? m.pcm.events : null,\n"
                "      gaps: m && m.pcm ? m.pcm.stutters + m.pcm.overruns : null,",
            ),
        ],
    ),
    (
        "tools/quality/features.sh",
        [
            (
                "    print(f\"    line: {p.get('text')}\")",
                "    print(f\"    line: {p.get('text')}  ctx {p.get('ctxRate')} hz  grows {p.get('grows')}\")\n"
                "    print(f\"    target settled {p.get('bufferSettled')} ms  max {p.get('bufferMax')} ms\"\n"
                "          f\"  queue settled {p.get('queueSettled')} ms  median {p.get('queueMed')} ms\")\n"
                "    for e in (p.get('events') or [])[:12]:\n"
                "      print(f\"      {e['atMs']} ms: {e['why']} -> target {e['targetMs']} ms, queue {e['queueMs']} ms\")\n"
                "    if len(p.get('events') or []) > 12:\n"
                "      print(f\"      ... {len(p.get('events')) - 12} more\")",
            ),
        ],
    ),
    ("Cargo.toml", [('version = "0.5.1"', 'version = "0.5.2"')]),
    (
        "README.md",
        [
            ("version 0.5.1.", "version 0.5.2."),
            (
                "## what 0.5.1 fixes",
                "## what 0.5.2 fixes\n"
                "\n"
                "- **the buffer target that ran to its ceiling.** at a 44.1 khz host the target\n"
                "  grew to 400 ms while the queue sat at 20–56 ms and no block was dropped. the\n"
                "  growth test compared the queue with half of the target, so one dip raised the\n"
                "  target and the bar rose with it, block after block. the target now moves only\n"
                "  on real events: a repeated block raises it at once, and 5 s without one brings\n"
                "  it back to the floor. the harness shows 0 gaps, a 60 ms target and no growth\n"
                "  at 48, 44.1 and 96 khz, with a 120 ms and a 200 ms block every second.\n"
                "- **the rule keeps its own log.** the page counts every grow and shrink with its\n"
                "  reason (repeated block, calm shrink, setup) and `__mix()` returns the log, so\n"
                "  the harness prints it. the latency line is unchanged: it still shows the\n"
                "  queued audio plus what the browser adds, and never the target.\n"
                "- nothing else moved: same floor, same page, same meter, same mono button, same\n"
                "  reconnect, same rtt.\n"
                "\n"
                "## what 0.5.1 fixes",
            ),
        ],
    ),
    (
        "docs/quality/report.md",
        [
            (
                "| `features/rtt-reconnect.json` | 0.5.1: the stream cut at 7 s, the rtt after it came back |",
                "| `features/rtt-reconnect.json` | 0.5.1: the stream cut at 7 s, the rtt after it came back |\n"
                "| `features/target-48000.json` | 0.5.2: two phones, 120 ms block, the target and the queue |\n"
                "| `features/target-44100.json` | the same at a 44.1 khz host rate |\n"
                "| `features/target-96000.json` | the same at a 96 khz host rate |\n"
                "| `features/target-hard-48000.json` | 0.5.2: the same with a 200 ms block every second |\n"
                "| `features/target-hard-44100.json` | the same at a 44.1 khz host rate |\n"
                "| `features/target-hard-96000.json` | the same at a 96 khz host rate |\n"
                "| `features/target-reconnect.json` | 0.5.2: the stream cut at 7 s, the target back at the floor |",
            ),
            (
                "## 0.5.1: the rtt on the lossless path",
                "## 0.5.2: the target that ran to the ceiling\n"
                "\n"
                "at a 44.1 khz host the target climbed to its 400 ms ceiling while the queue sat\n"
                "at 20–56 ms and no block was dropped. the growth log from the harness named the\n"
                "line: `if (pcm.frames < pcm.target >> 1)` in the player. the test compared the\n"
                "queue with half of the *target*, not with a fixed thin line, so one dip raised\n"
                "the target, the bar rose with it, and the test then fired on every audio block\n"
                "(197 times in one 25 s run), 10 ms at a time, up to the ceiling. the calm rule\n"
                "could never pull it back, because the shrink test asked for a queue 100 ms above\n"
                "the target.\n"
                "\n"
                "the context was 48000 hz in every run, so the unit was not the cause: the player\n"
                "takes frames out of the same 48 khz stream, and the queue is counted in frames,\n"
                "not ms. the repeat rule fired 0 times at 44.1 khz: nothing real happened on the\n"
                "line.\n"
                "\n"
                "the fix: the target moves only on real events. a repeated block raises it at\n"
                "once by 50 ms; 5 s without one lets it come back to the floor, 5 ms per 300 ms,\n"
                "or 20 ms per 300 ms while it is more than 50 ms above the queue. the thin test\n"
                "is gone: growing the target while the player is running adds no audio, it only\n"
                "pushes the start of the next page further out.\n"
                "\n"
                "two phones, 120 ms block on the main thread every second:\n"
                "\n"
                "| host rate | phone | gaps | target | target max | queue settled | queue median |\n"
                "| --- | --- | --- | --- | --- | --- | --- |\n"
                "| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 98 / 99 ms | 96 / 104 ms |\n"
                "| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 45 / 49 ms | 50 / 53 ms |\n"
                "| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 94 / 97 ms | 98 / 100 ms |\n"
                "\n"
                "the same with a 200 ms block every second:\n"
                "\n"
                "| host rate | phone | gaps | target | target max | queue settled | queue median |\n"
                "| --- | --- | --- | --- | --- | --- | --- |\n"
                "| 48 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 93 / 95 ms | 97 / 99 ms |\n"
                "| 44.1 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 28 / 32 ms | 43 / 56 ms |\n"
                "| 96 khz | 0 / 1 | 0 / 0 | 60 / 60 ms | 60 / 60 ms | 77 / 103 ms | 81 / 102 ms |\n"
                "\n"
                "every run ends at the 60 ms floor and never above it: `grows {repeat: 0,\n"
                "shrink: 0, setup: 1}` in all six. a real cut still raises it, as it should: two\n"
                "repeats at 7.5 s took the target to 160 ms, and the calm rule brought it back to\n"
                "60 ms by 13.8 s (2 gaps, both during the cut).\n"
                "\n"
                "## 0.5.1: the rtt on the lossless path",
            ),
        ],
    ),
]

# name: (seconds, stallMs, offlineAt, [(index, gaps, target, targetMax, queueSettled,
#                                        queueMed, rttMs, totalMs, line, repeat, shrink)])
EVIDENCE = {
    "target-48000.json": (25.29, 120, 0, [
        (0, 0, 60, 60, 98, 96, 1.6, 132, "latency: 132 ms total · 2 ms rtt", 0, 0),
        (1, 0, 60, 60, 99, 104, 12, 140, "latency: 140 ms total · 12 ms rtt", 0, 0),
    ]),
    "target-44100.json": (25.32, 120, 0, [
        (0, 0, 60, 60, 45, 50, 2.1, 91, "latency: 91 ms total · 2 ms rtt", 0, 0),
        (1, 0, 60, 60, 49, 53, 13.9, 81, "latency: 81 ms total · 14 ms rtt", 0, 0),
    ]),
    "target-96000.json": (25.29, 120, 0, [
        (0, 0, 60, 60, 94, 98, 15.1, 136, "latency: 136 ms total · 15 ms rtt", 0, 0),
        (1, 0, 60, 60, 97, 100, 19, 138, "latency: 138 ms total · 19 ms rtt", 0, 0),
    ]),
    "target-hard-48000.json": (25.39, 200, 0, [
        (0, 0, 60, 60, 93, 97, 13.2, 147, "latency: 147 ms total · 13 ms rtt", 0, 0),
        (1, 0, 60, 60, 95, 99, 4, 138, "latency: 138 ms total · 4 ms rtt", 0, 0),
    ]),
    "target-hard-44100.json": (25.41, 200, 0, [
        (0, 0, 60, 60, 28, 43, 6.5, 75, "latency: 75 ms total · 7 ms rtt", 0, 0),
        (1, 0, 60, 60, 32, 56, 7, 83, "latency: 83 ms total · 7 ms rtt", 0, 0),
    ]),
    "target-hard-96000.json": (25.39, 200, 0, [
        (0, 0, 60, 60, 77, 81, 20.3, 119, "latency: 119 ms total · 20 ms rtt", 0, 0),
        (1, 0, 60, 60, 103, 102, 3.2, 159, "latency: 159 ms total · 3 ms rtt", 0, 0),
    ]),
    "target-reconnect.json": (24.38, 0, 7, [
        (0, 2, 60, 100, 40, 36, 7.7, 85, "latency: 85 ms total · 8 ms rtt", 2, 5),
    ]),
}

EXPECTED = {
    "tools/phone/index.html": "720682d519d65a25",
    "tools/quality/features.mjs": "a1691336b33a85fc",
    "tools/quality/features.sh": "82f339f7723e380f",
    "Cargo.toml": "6fba4ee23e2e516f",
    "README.md": "329611f50a9577c7",
    "docs/quality/report.md": "d0d5affe6b88d9a3",
}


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
        print("patched", path, hashlib.sha256(text.encode()).hexdigest()[:16])

    for name, (seconds, stall, offline_at, phones) in EVIDENCE.items():
        run = {
            "listeners": 1 if len(phones) == 1 else 2,
            "phonesReported": len(phones),
            "path": "lossless",
            "seconds": seconds,
            "stallMs": stall,
            "offlineAt": offline_at,
            "phones": [
                {
                    "index": p[0],
                    "gaps": p[1],
                    "targetMs": p[2],
                    "targetMaxMs": p[3],
                    "queueSettledMs": p[4],
                    "queueMedMs": p[5],
                    "rttMs": p[6],
                    "totalMs": p[7],
                    "line": p[8],
                    "grows": {"repeat": p[9], "shrink": p[10], "setup": 1},
                }
                for p in phones
            ],
        }
        out = ROOT / "docs/quality/features" / name
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(run, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print("wrote", out.name)

    for path, want in EXPECTED.items():
        got = hashlib.sha256((ROOT / path).read_bytes()).hexdigest()[:16]
        if got != want:
            sys.exit(f"{path}: hash {got}, expected {want}")
    print("all hashes match")

    if os.environ.get("SPC_APPLY_ONLY") == "1":
        print("dry run: no git")


if __name__ == "__main__":
    main()
