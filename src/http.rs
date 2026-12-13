//! The tiny http server that the phone page talks to: the page itself, and the
//! four signalling endpoints the page already used with the test streamer.
//! Plain http, plain std threads, no dependencies.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;

use crate::state::{PcmSink, PhoneLink, Shared, Signal};

/// The phone page, byte for byte the file in tools/phone/index.html.
pub static PAGE: &[u8] = include_bytes!("../tools/phone/index.html");

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The wait a client may take before a write is given up. A phone that stops
/// reading must not pin its connection thread, and its queue has to go with it.
const WRITE_TIMEOUT: Duration = Duration::from_millis(300);

pub fn serve(
    listener: TcpListener,
    tx: UnboundedSender<Signal>,
    shared: Arc<Shared>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("spc-http".into())
        .spawn(move || {
            loop {
                if shared.stopped() {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let tx = tx.clone();
                        let shared = shared.clone();
                        std::thread::Builder::new()
                            .name("spc-conn".into())
                            .spawn(move || {
                                // the socket is registered, so a stop can shut it
                                // down and wake this thread out of a read
                                let guard = stream
                                    .try_clone()
                                    .ok()
                                    .map(|clone| ConnGuard::new(shared.clone(), clone));
                                handle(stream, tx, shared);
                                drop(guard);
                            })
                            .ok();
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            // the listener dies with this thread, so accept cannot keep it alive
            drop(listener);
        })
        .expect("http thread")
}

/// One open connection, counted for as long as its thread runs.
struct ConnGuard {
    shared: Arc<Shared>,
    id: u64,
}

impl ConnGuard {
    fn new(shared: Arc<Shared>, socket: TcpStream) -> Self {
        let id = shared.open_conn(socket);
        Self { shared, id }
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.shared.close_conn(self.id);
    }
}

fn reply(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn reply_json(stream: &mut TcpStream, status: u16, value: &serde_json::Value) {
    reply(stream, status, "application/json; charset=utf-8", value.to_string().as_bytes());
}

fn handle(mut stream: TcpStream, tx: UnboundedSender<Signal>, shared: Arc<Shared>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_nodelay(true);
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };

    let mut request_line = String::new();
    if read_line_limited(&mut reader, &mut request_line, MAX_LINE).is_err() {
        return;
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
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
        let line = header.trim_end();
        if line.is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }

    let mut body = vec![0u8; content_length.min(1 << 20)];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };

    // the page itself carries no audio and no state; every request that does
    // has to present the token from the qr url
    if !open_path(&path) && !authorized(&shared, &query) {
        reply_json(&mut stream, 403, &serde_json::json!({ "error": "forbidden" }));
        return;
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            reply(&mut stream, 200, "text/html; charset=utf-8", PAGE)
        }
        ("GET", "/api/poll") => poll(&mut stream, &shared, &query),
        ("POST", "/api/join") => join(&mut stream, &tx, &shared, &body),
        ("POST", "/api/send") => forward(&mut stream, &tx, &body),
        ("POST", "/api/leave") => leave(&mut stream, &shared),
        ("GET", "/pcm") => pcm(stream, &shared),
        ("GET", "/api/info") => {
            let address = shared.address.lock().unwrap().clone();
            let lossless = shared.lossless.load(Ordering::Relaxed);
            let (listeners, held) = match shared.pcm_clients.lock() {
                Ok(clients) => (
                    clients.len(),
                    clients.iter().map(|(_, sink)| sink.frames()).sum::<u64>(),
                ),
                Err(_) => (0, 0),
            };
            reply_json(
                &mut stream,
                200,
                &serde_json::json!({
                    "phone": address,
                    "peer": true,
                    "path": if lossless { "lossless" } else { "opus" },
                    "listeners": listeners,
                    // frames of the 48 khz stream captured so far: the page
                    // measures the real delay with it
                    "pos": shared.pcm_pos.load(Ordering::Relaxed),
                    // frames held for the listeners right now: the harness uses
                    // it to show that a stalled page holds no backlog
                    "held": held,
                }),
            );
        }
        ("GET", "/favicon.ico") => reply(&mut stream, 204, "text/plain", b""),
        _ => reply_json(&mut stream, 404, &serde_json::json!({ "error": "not found" })),
    }
}

/// Raw pcm: 48 khz stereo f32, little endian, no header, until the client
/// leaves. A plain http body, so the page reads it with fetch().body like any
/// other stream. Nothing is compressed or processed on the way. Several phones
/// can read it at the same time; each gets its own queue.
fn pcm(mut stream: TcpStream, shared: &Arc<Shared>) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    // one bounded ring per listener: 40 ms of the newest audio. a page that
    // reloads, stalls or is hidden loses the oldest frames at once, so nothing
    // this server holds can turn into seconds of delay.
    let sink = PcmSink::new();
    shared.pcm_clients.lock().unwrap().push((id, sink.clone()));

    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncache-control: no-store\r\nconnection: close\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        sink.close();
        shared.pcm_clients.lock().unwrap().retain(|(cid, _)| *cid != id);
        return;
    }
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    // 1 ms, so a peek tells at once whether the page closed the socket
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));

    loop {
        if shared.stopped() {
            break;
        }
        // the page closed the socket (a reload, a closed tab): free its queue at
        // once, not after a write times out. nothing is ever sent on this body,
        // so a readable socket means the other end is gone.
        let mut probe = [0u8; 1];
        match stream.peek(&mut probe) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
        // a short wait, so a stop is seen at once even when no audio flows
        match sink.take(Duration::from_millis(100)) {
            Some(chunk) => {
                if stream.write_all(&chunk).is_err() {
                    break;
                }
            }
            None => {
                if sink.is_closed() {
                    break;
                }
            }
        }
    }

    sink.close();
    shared.pcm_clients.lock().unwrap().retain(|(cid, _)| *cid != id);
    let _ = stream.shutdown(Shutdown::Both);
}

/// The page itself may load without the token: it is a static file and has no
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
        let (take, done) = match filled.iter().position(|b| *b == b'\n') {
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
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(v.to_string())
        } else {
            None
        }
    })
}

fn join(stream: &mut TcpStream, tx: &UnboundedSender<Signal>, shared: &Arc<Shared>, body: &[u8]) {
    // a page that comes back keeps its token, so the address in its url and in
    // localStorage still names the same session
    let given = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("sid").and_then(|s| s.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty() && s.len() <= 64);
    let id = match given {
        Some(sid) => sid,
        None => format!(
            "{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ),
    };
    let link = PhoneLink::new(id.clone());
    *shared.connected.lock().unwrap() = Some(link.clone());
    let _ = tx.send(Signal::Joined(link));
    reply_json(stream, 200, &serde_json::json!({ "sid": id, "peer": true }));
}

fn forward(stream: &mut TcpStream, tx: &UnboundedSender<Signal>, body: &[u8]) {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(msg) = value.get("msg") {
            let _ = tx.send(Signal::Message(msg.clone()));
        }
    }
    reply_json(stream, 200, &serde_json::json!({ "ok": true }));
}

fn leave(stream: &mut TcpStream, shared: &Arc<Shared>) {
    *shared.connected.lock().unwrap() = None;
    let _ = stream.write_all(b"");
    reply_json(stream, 200, &serde_json::json!({ "ok": true }));
}

fn poll(stream: &mut TcpStream, shared: &Arc<Shared>, query: &str) {
    let sid = query_value(query, "sid").unwrap_or_default();
    let link = match shared.connected.lock().unwrap().clone() {
        Some(link) if link.id == sid => link,
        _ => {
            reply_json(stream, 404, &serde_json::json!({ "error": "no such session" }));
            return;
        }
    };

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut messages;
    loop {
        messages = link.take(Duration::from_millis(200));
        if !messages.is_empty() || Instant::now() >= deadline || shared.stopped() {
            break;
        }
    }

    let mut out = String::from("{\"messages\":[");
    for (i, m) in messages.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(m);
    }
    out.push_str("]}");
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

        let short = b"GET /pcm HTTP/1.1\r\n";
        let mut reader = std::io::BufReader::new(&short[..]);
        assert_eq!(read_line_limited(&mut reader, &mut line, MAX_LINE).unwrap(), 19);
        assert_eq!(line, "GET /pcm HTTP/1.1\r\n");
    }

    #[test]
    fn the_page_loads_without_a_token_but_the_audio_does_not() {
        assert!(open_path("/"));
        assert!(open_path("/index.html"));
        assert!(!open_path("/pcm"));
        assert!(!open_path("/api/info"));
    }
}
