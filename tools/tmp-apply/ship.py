"""One-off: bring main to 0.5.3 by anchored replacement.

Every (old, new) pair must match exactly once, or the script stops without
writing anything. The file hashes at the end must match the release tree, or
the workflow fails before the commit.
"""
import hashlib
import pathlib
import sys

EDITS = [
    # --- src/state.rs
    ("src/state.rs", """    /// the address to type on the phone
    pub address: Mutex<String>,
""", """    /// the address to type on the phone
    pub address: Mutex<String>,
    /// the secret in that address. every request that carries audio or the
    /// api has to present it, so a device that never scanned the qr code
    /// cannot listen to the mix.
    pub token: Mutex<String>,
"""),
    ("src/state.rs", """            address: Mutex::new(String::new()),
""", """            address: Mutex::new(String::new()),
            token: Mutex::new(String::new()),
"""),

    # --- src/http.rs
    ("src/http.rs", """        404 => "Not Found",
""", """        403 => "Forbidden",
        404 => "Not Found",
"""),
    ("src/http.rs", """    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
""", """    let mut request_line = String::new();
    if read_line_limited(&mut reader, &mut request_line, MAX_LINE).is_err() {
        return;
    }
"""),
    ("src/http.rs", """    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
""", """    let mut content_length = 0usize;
    let mut header_bytes = 0usize;
    loop {
        let mut header = String::new();
        match read_line_limited(&mut reader, &mut header, MAX_LINE) {
            Ok(0) => break,
            Ok(n) => header_bytes += n,
            Err(_) => return,
        }
        if header_bytes > MAX_HEADERS {
            return;
        }
"""),
    ("src/http.rs", """        None => (target.clone(), String::new()),
    };

    match (method.as_str(), path.as_str()) {
""", """        None => (target.clone(), String::new()),
    };

    // the page itself carries no audio and no state; every request that does
    // has to present the token from the qr url
    if !open_path(&path) && !authorized(&shared, &query) {
        reply_json(&mut stream, 403, &serde_json::json!({ "error": "forbidden" }));
        return;
    }

    match (method.as_str(), path.as_str()) {
"""),
    ("src/http.rs", """fn query_value(query: &str, key: &str) -> Option<String> {
""", """/// The page itself may load without the token: it is a static file and has no
/// audio, no counters and no state.
fn open_path(path: &str) -> bool {
    matches!(path, "/" | "/index.html" | "/favicon.ico")
}

/// True when the request carries the instance's token. An empty token means the
/// server never started, so nothing is allowed.
fn authorized(shared: &Shared, query: &str) -> bool {
    let token = match shared.token.lock() {
        Ok(token) => token.clone(),
        Err(_) => return false,
    };
    !token.is_empty() && query_value(query, "s").as_deref() == Some(token.as_str())
}

const MAX_LINE: usize = 8 * 1024;
const MAX_HEADERS: usize = 32 * 1024;

/// `BufRead::read_line`, but it stops at `max` bytes instead of growing without
/// a limit. One client that never sends a newline must not be able to run the
/// whole process out of memory with one request.
fn read_line_limited<R: BufRead>(
    reader: &mut R,
    out: &mut String,
    max: usize,
) -> std::io::Result<usize> {
    out.clear();
    loop {
        let filled = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(err) => return Err(err),
        };
        if filled.is_empty() {
            return Ok(out.len());
        }
        let (take, done) = match filled.iter().position(|b| *b == b'\\n') {
            Some(at) => (at + 1, true),
            None => (filled.len(), false),
        };
        if out.len() + take > max {
            reader.consume(take);
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "line too long",
            ));
        }
        out.push_str(&String::from_utf8_lossy(&filled[..take]));
        reader.consume(take);
        if done {
            return Ok(out.len());
        }
    }
}

fn query_value(query: &str, key: &str) -> Option<String> {
"""),
    ("src/http.rs", """    out.push_str("]}");
    reply(stream, 200, "application/json; charset=utf-8", out.as_bytes());
}
""", """    out.push_str("]}");
    reply(stream, 200, "application/json; charset=utf-8", out.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_without_the_token_is_refused() {
        let shared = Shared::new();
        *shared.token.lock().unwrap() = "0a1b2c3d".to_string();
        assert!(!authorized(&shared, ""));
        assert!(!authorized(&shared, "s="));
        assert!(!authorized(&shared, "s=00000000"));
        assert!(!authorized(&shared, "sid=p1&s=0a1b2c3"));
        assert!(authorized(&shared, "s=0a1b2c3d"));
        assert!(authorized(&shared, "sid=p1&s=0a1b2c3d"));
    }

    #[test]
    fn a_line_longer_than_the_cap_is_refused() {
        let long = vec![b'a'; MAX_LINE + 1];
        let mut reader = std::io::BufReader::new(&long[..]);
        let mut line = String::new();
        assert!(read_line_limited(&mut reader, &mut line, MAX_LINE).is_err());

        let short = b"GET /pcm HTTP/1.1\\r\\n";
        let mut reader = std::io::BufReader::new(&short[..]);
        assert_eq!(read_line_limited(&mut reader, &mut line, MAX_LINE).unwrap(), 19);
        assert_eq!(line, "GET /pcm HTTP/1.1\\r\\n");
    }

    #[test]
    fn the_page_loads_without_a_token_but_the_audio_does_not() {
        assert!(open_path("/"));
        assert!(open_path("/index.html"));
        assert!(!open_path("/pcm"));
        assert!(!open_path("/api/info"));
    }
}
"""),

    # --- src/stream.rs
    ("src/stream.rs", """use std::net::TcpListener;
""", """use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::TcpListener;
"""),
    ("src/stream.rs", """    let address = format!("http://{}:{}/", lan_ip(), PORT);
""", """    // one secret per instance, in the qr code and in the address. without it
    // /pcm and the api answer 403, so a device that never scanned the qr code
    // cannot listen to the mix. eight hex digits is 4 billion tries, and a lan
    // request is not free.
    let token = new_token();
    *shared.token.lock().unwrap() = token.clone();
    let address = format!("http://{}:{}/?s={}", lan_ip(), PORT, token);
"""),
    ("src/stream.rs", """fn num_env(name: &str) -> Option<i32> {
""", """/// Eight random hex digits from the standard library's seeded hasher: no new
/// dependency, and the seed comes from the operating system.
fn new_token() -> String {
    let mut hasher = RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.write_u128(nanos);
    format!("{:08x}", (hasher.finish() & 0xffff_ffff) as u32)
}

fn num_env(name: &str) -> Option<i32> {
"""),
    ("src/stream.rs", """    let mut resampler = Resampler::new(shared.sample_rate.load(Ordering::Relaxed) as f64);
""", """    let mut host_rate = shared.sample_rate.load(Ordering::Relaxed);
    let mut resampler = Resampler::new(host_rate as f64);
"""),
    ("src/stream.rs", """    while !shared.stopped() {
        tokio::select! {
""", """    while !shared.stopped() {
        // the host can change its rate with a phone already connected. the
        // resampler has to follow, or the stream plays at the wrong speed from
        // then on and the phone's queue runs away.
        let rate_now = shared.sample_rate.load(Ordering::Relaxed);
        if rate_now != host_rate && rate_now > 0 {
            host_rate = rate_now;
            resampler.set_rate(host_rate as f64);
        }

        tokio::select! {
"""),
    ("src/stream.rs", """        let Some(encoder) = encoder.as_mut() else {
            continue;
        };
""", """        let Some(encoder) = encoder.as_mut() else {
            // no encoder: keep nothing, or the buffer grows for ever
            pcm.clear();
            continue;
        };
"""),
    ("src/stream.rs", """impl Resampler {
    fn new(source_rate: f64) -> Self {
        let rate = if source_rate > 0.0 { source_rate } else { 48000.0 };
        Self {
            step: rate / RATE,
            position: 0.0,
            last: None,
        }
    }
""", """impl Resampler {
    fn new(source_rate: f64) -> Self {
        let mut this = Self {
            step: 1.0,
            position: 0.0,
            last: None,
        };
        this.set_rate(source_rate);
        this
    }

    /// Follow a new host rate. The read position starts again: the samples in
    /// hand were recorded at the old rate, and one tick of a seam is better
    /// than a stream that plays at the wrong speed for the rest of the session.
    fn set_rate(&mut self, source_rate: f64) {
        let rate = if source_rate > 0.0 { source_rate } else { 48000.0 };
        self.step = rate / RATE;
        self.position = 0.0;
        self.last = None;
    }
"""),
    ("src/stream.rs", """            assert_eq!(seams, 0, "{rate} hz: {seams} seams, worst step error {worst:.3}");
        }
    }
}
""", """            assert_eq!(seams, 0, "{rate} hz: {seams} seams, worst step error {worst:.3}");
        }
    }

    /// A rate change on the host must be picked up: one second of input gives
    /// one second of output at the new rate too, not at the old one.
    #[test]
    fn resampler_follows_a_rate_change() {
        fn run(resampler: &mut Resampler, rate: f64, out: &mut Vec<f32>) {
            let frames = rate as usize;
            let block = 480usize;
            let mut done = 0usize;
            while done < frames {
                let n = block.min(frames - done);
                let mut buf = Vec::with_capacity(n * 2);
                for _ in 0..n {
                    buf.push(0.0);
                    buf.push(0.0);
                }
                resampler.push(&buf, out);
                done += n;
            }
        }

        let mut resampler = Resampler::new(48000.0);
        let mut out = Vec::new();
        run(&mut resampler, 48000.0, &mut out);
        let first = out.len() / 2;
        resampler.set_rate(96000.0);
        run(&mut resampler, 96000.0, &mut out);
        let second = out.len() / 2 - first;
        assert!((first as i64 - 48000).abs() <= 2, "{first} frames at 48 khz");
        assert!(
            (second as i64 - 48000).abs() <= 2,
            "{second} frames at 96 khz after the change"
        );
    }
}
"""),

    # --- tools/phone/index.html
    ("tools/phone/index.html", """  function post(pathname, body) {
    return fetch(pathname, {
""", """  // every request that carries audio or the api has to present the token from
  // the qr url. the server answers 403 without it, so a phone that never
  // scanned the code cannot listen. the page itself loads without it.
  function withToken(pathname) {
    if (!session) return pathname;
    return pathname + (pathname.indexOf('?') < 0 ? '?' : '&') + 's=' + encodeURIComponent(session);
  }

  function post(pathname, body) {
    return fetch(withToken(pathname), {
"""),
    ("tools/phone/index.html", """        res = await fetch('/pcm', {
""", """        res = await fetch(withToken('/pcm'), {
"""),
    ("tools/phone/index.html", """    fetch('/api/info', { cache: 'no-store' }).then(function () {
""", """    fetch(withToken('/api/info'), { cache: 'no-store' }).then(function () {
"""),
    ("tools/phone/index.html", """          var res = await fetch('/api/poll?sid=' + encodeURIComponent(sid), { cache: 'no-store' });
""", """          var res = await fetch(withToken('/api/poll?sid=' + encodeURIComponent(sid)), { cache: 'no-store' });
"""),
    ("tools/phone/index.html", """      var info = await (await fetch('/api/info', { cache: 'no-store' })).json();
""", """      var info = await (await fetch(withToken('/api/info'), { cache: 'no-store' })).json();
"""),

    # --- tools/quality/features.mjs
    ("tools/quality/features.mjs", """const FLOOR = process.env.FLOOR || ''; // ask the page for another buffer floor
""", """const FLOOR = process.env.FLOOR || ''; // ask the page for another buffer floor
const TOKEN = process.env.PAGE_TOKEN || ''; // the ?s= from the plugin's address
"""),
    ("tools/quality/features.mjs", """  const query = [];
  if (WANT) query.push('path=' + WANT);
""", """  const query = [];
  if (TOKEN) query.push('s=' + TOKEN);
  if (WANT) query.push('path=' + WANT);
"""),
    ("tools/quality/features.mjs", """  const r = await fetch('/api/info', { cache: 'no-store' });
""", """  const token = window.__mix().session;
  const r = await fetch('/api/info?s=' + encodeURIComponent(token), { cache: 'no-store' });
"""),

    # --- tools/quality.mjs
    ("tools/quality.mjs", """await phone.goto(BASE + '/' + (WANT ? '?path=' + WANT : ''));
""", """const query = [];
if (process.env.PAGE_TOKEN) query.push('s=' + process.env.PAGE_TOKEN);
if (WANT) query.push('path=' + WANT);
await phone.goto(BASE + '/' + (query.length ? '?' + query.join('&') : ''));
"""),

    # --- tools/quality/features.sh
    ("tools/quality/features.sh", """  echo "=== $name (host rate $rate)"
  ( cd "$PLAYWRIGHT_DIR" && env OUT="$OUT" BASE="$BASE" NAME="$name" "$@" node features.mjs > "$OUT/$name.log" 2>&1 )
""", """  # the token the plugin puts in its address; the page needs it, or /pcm is 403
  TOKEN=$(grep -o 's=[0-9a-f]*' "$OUT/server-$name.log" | head -1 | cut -d= -f2)
  echo "=== $name (host rate $rate, token ${TOKEN:-none})"
  ( cd "$PLAYWRIGHT_DIR" && env OUT="$OUT" BASE="$BASE" NAME="$name" PAGE_TOKEN="$TOKEN" "$@" node features.mjs > "$OUT/$name.log" 2>&1 )
"""),
    ("tools/quality/features.sh", """if [ "$PHASE" = "all" ] || [ "$PHASE" = "reconnect" ]; then
""", """# the token: the audio and the api must be refused without it, and the page
# itself must still load
if [ "$PHASE" = "all" ] || [ "$PHASE" = "auth" ]; then
  stop_server
  SPC_WAV="$SOURCE" SPC_RATE=48000 "$BIN" > "$OUT/server-auth.log" 2>&1 &
  for _ in $(seq 1 60); do
    ss -ltn | grep -q 8765 && break
    sleep 0.25
  done
  TOKEN=$(grep -o 's=[0-9a-f]*' "$OUT/server-auth.log" | head -1 | cut -d= -f2)
  no_pcm=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/pcm")
  ok_pcm=$(curl -s -m 1 -o /dev/null -w '%{http_code}' "$BASE/pcm?s=$TOKEN" || true)
  no_info=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/api/info")
  ok_info=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/api/info?s=$TOKEN")
  no_page=$(curl -s -o /dev/null -w '%{http_code}' "$BASE/")
  echo "=== auth (token ${TOKEN:-none})"
  echo "  /pcm no token $no_pcm, with token $ok_pcm"
  echo "  /api/info no token $no_info, with token $ok_info"
  echo "  / no token $no_page"
  printf '{\"token\":\"%s\",\"pcmNoToken\":%s,\"pcmToken\":%s,\"infoNoToken\":%s,\"infoToken\":%s,\"pageNoToken\":%s}\\n' \\
    "$TOKEN" "$no_pcm" "$ok_pcm" "$no_info" "$ok_info" "$no_page" > "$OUT/auth.json"
  stop_server
fi

if [ "$PHASE" = "all" ] || [ "$PHASE" = "reconnect" ]; then
"""),

    # --- tools/quality/gaprun.sh
    ("tools/quality/gaprun.sh", """  echo "=== host rate $rate hz, $DURATION s, stall ${STALL} ms"
  ( cd "$PLAYWRIGHT_DIR" && SECONDS="$DURATION" STALL="$STALL" OUT="$OUT" BASE="$BASE" \\
      NAME="rate-$rate" node quality.mjs > "$OUT/rate-$rate.log" 2>&1 )
""", """  TOKEN=$(grep -o 's=[0-9a-f]*' "$OUT/server-$rate.log" | head -1 | cut -d= -f2)
  echo "=== host rate $rate hz, $DURATION s, stall ${STALL} ms, token ${TOKEN:-none}"
  ( cd "$PLAYWRIGHT_DIR" && SECONDS="$DURATION" STALL="$STALL" OUT="$OUT" BASE="$BASE" \\
      PAGE_TOKEN="$TOKEN" NAME="rate-$rate" node quality.mjs > "$OUT/rate-$rate.log" 2>&1 )
"""),

    # --- README.md
    ("README.md", "version 0.5.2.", "version 0.5.3."),
    ("README.md", """## what 0.5.2 fixes""", """## what 0.5.3 fixes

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

## what 0.5.2 fixes"""),

    # --- docs/quality/report.md
    ("docs/quality/report.md", "| `features/target-reconnect.json` | 0.5.2: the stream cut at 7 s, the target back at the floor |", "| `features/target-reconnect.json` | 0.5.2: the stream cut at 7 s, the target back at the floor |\n| `features/auth-token.json` | 0.5.3: the http codes without and with the token |"),
    ("docs/quality/report.md", """## 0.5.2: the target that ran to the ceiling""", """## 0.5.3: the audit, and four fixes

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

## 0.5.2: the target that ran to the ceiling"""),

    # --- Cargo.toml
    ('Cargo.toml', 'version = "0.5.2"', 'version = "0.5.3"'),
]

EXPECTED = {
    "src/state.rs": "ae75f2d25ba7ac35",
    "src/http.rs": "bf8cbc549ad1f0d9",
    "src/stream.rs": "f48ed0145e9db642",
    "tools/phone/index.html": "2b64e0b3177bf893",
    "tools/quality/features.mjs": "d17c2f0cfd521b4a",
    "tools/quality/features.sh": "cf22d54ead014359",
    "tools/quality.mjs": "5c235a357c24cbac",
    "tools/quality/gaprun.sh": "60b3641ad12bcf1c",
    "README.md": "da1978050e4689bd",
    "docs/quality/report.md": "c52a9a51704da49e",
    "Cargo.toml": "8b7ac313d40b6391",
    "docs/audit.md": "680ed6bf0de4d5dd",
    "docs/quality/features/auth-token.json": "92994c6af30285f6",
}


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()[:16]


def main():
    root = pathlib.Path(".")
    changed = {}
    for path, old, new in EDITS:
        text = changed.get(path)
        if text is None:
            file = root / path
            if not file.is_file():
                print("missing " + path)
                return 1
            text = open(file, encoding="utf-8", newline="").read()
        hits = text.count(old)
        if hits != 1:
            print("%s: %d matches for %r" % (path, hits, old.splitlines()[0][:60]))
            return 1
        changed[path] = text.replace(old, new, 1)
    for path, content in changed.items():
        open(root / path, "w", encoding="utf-8", newline="").write(content)

    bad = 0
    for path, want in EXPECTED.items():
        file = root / path
        if not file.is_file():
            print("missing " + path)
            bad += 1
            continue
        got = sha(file)
        print(("ok   " if got == want else "MISMATCH ") + path + " " + got)
        if got != want:
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
