# audit of saintphonecheck 0.5.2

I read every file in `src/`, the page in `tools/phone/`, and the http server, on
2026-12-13. Severity is in my words: **breaks** for the user, **unsafe**,
**only cosmetic**, or **dead code**. "sure" means I read the code and, where I
could, tried it. "guess" means I did not.

## server and network

1. **unsafe, sure** — `GET /pcm` had no token. Any device on the same Wi-Fi
   could open `http://<pc>:8765/pcm` and hear the mix without the QR code. The
   token in the QR was only compared for `/api/poll`, and `/api/join` accepted
   any id, so the whole signalling path was open to the LAN too.
2. **unsafe, sure** — a request line or header with no newline had no size
   limit. One client could send a 1 GB line and the whole DAW process grows
   until it dies.
3. **only cosmetic, sure** — the server binds `0.0.0.0:8765`, so every
   interface is open, not only the LAN one. That is the design (the phone has
   to reach it); the Windows firewall rule is what keeps the internet out.
4. **only cosmetic, sure** — the page itself (`GET /`) needs no token. A
   visitor can load and read it, but without the token the stream and the API
   answer 403, so there is no audio and no state.
5. **only cosmetic, sure** — the port is fixed at 8765, not random. A second
   instance cannot bind it, sets `port_busy`, and the editor says "another
   instance owns the port". No crash; the second ring fills and drops.
6. **only cosmetic, sure** — `/api/info` always answers `"peer": true`. Nothing
   reads that field.

## disk

7. **sure** — the server touches no file. The page is `include_bytes!`. The only
   paths that come from a request are the URL path and query; the path is
   matched against a fixed list, never joined to a directory. No request can
   read or write a file. `streamtest` reads a wav from `SPC_WAV`, an environment
   variable, not from a request.

## robustness

8. **breaks, sure** — a host sample rate change while a phone is connected. The
   resampler on the streaming thread was built once with the rate at start and
   never looked at `shared.sample_rate` again. After a change the 48 kHz stream
   is wrong: the phone plays at the wrong speed and the queue runs away.
9. **only cosmetic, sure** — a phone that leaves the Wi-Fi: the socket write
   fails or times out, the client is removed, the page reconnects by itself.
   The ring keeps the DAW safe.
10. **only cosmetic, sure** — closing the plug-in while a phone plays: `stop` is
    set, the stream thread ends at the next 2 ms tick, the `/pcm` body closes
    within 2 s, the connection threads exit on their own. The DAW only joins
    the stream thread.
11. **only cosmetic, sure** — two DAW projects each hold an instance: the second
    gets no port, no stream, and the editor says so. No crash.
12. **only cosmetic, sure** — firewall blocks the port: the server still runs
    and listens; the phone says `waiting for sound`. Nothing breaks.
13. **only cosmetic, sure** — garbage to the API: bad JSON is ignored, a bad
    header ends the request, bodies are capped at 1 MiB. Only the line cap from
    item 2 was missing.

## audio path

14. **sure** — the audio callback copies the input into a lock free ring: no
    lock, no allocation, no wait, no file, no log. A slow or dead listener
    cannot reach it — when the ring is full it drops its own samples, and the
    http thread drops chunks. A buffer size change is fine (any length is
    accepted). This part did not need a change.
15. **only cosmetic, guess** — the output is only correct when the host
    processes in place (input buffer = output buffer). nih-plug and the DAWs
    tried so far do that. A host with separate buffers would get silence out. I
    did not test another host.
16. **breaks, sure (rare)** — if the Opus encoder failed to open and a WebRTC
    peer was connected, the resampled buffer was never cleared and grew until
    memory ran out.

## dead code

17. **dead code, sure** — `Signal::Left` is never sent. `Report` and its stages
    are written by the WebRTC path but read only by `streamtest`. `packets`,
    `pcm_sent` and `pcm_dropped` are never read by the page or the editor. Left
    in place: removing them touches the streaming thread for no user gain, and
    `streamtest` prints the stages.
18. **only cosmetic, sure** — `window.__mix` and `window.__dbg` are test hooks
    in the shipped page. The harness needs them. They cost nothing.

## what I fixed

- item 1: a random token per instance, in the QR and the address, checked on
  `/pcm` and on every `/api/*` request. The page sends it. Without it the
  server answers 403. The page itself still loads.
- item 2: the request line and the headers are capped at 8 KB each and 32 KB in
  total. A line over the cap ends the request.
- item 8: the streaming thread reloads the host rate and rebuilds the resampler
  when it changes.
- item 16: the resampled buffer is cleared when there is no encoder.

## what I left

- items 3–6, 9–13, 15, 17, 18: not unsafe and not broken. The fixed port, the
  `0.0.0.0` bind and the open page are the design; the token now covers what
  they expose.
- the Opus path: the page still needs it (fallback when `/pcm` fails), so it
  stays.
