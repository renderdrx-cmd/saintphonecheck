//! The tiny http server that the phone page talks to: the page itself, and the
//! four signalling endpoints the page already used with the test streamer.
//! Plain http, plain std threads, no dependencies.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;

use crate::state::{PhoneLink, Shared, Signal};

/// The phone page, byte for byte the file in tools/phone/index.html.
pub static PAGE: &[u8] = include_bytes!("../tools/phone/index.html");

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn serve(listener: TcpListener, tx: UnboundedSender<Signal>, shared: Arc<Shared>) {
    std::thread::Builder::new()
        .name("spc-http".into())
        .spawn(move || loop {
            if shared.stopped() {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let tx = tx.clone();
                    let shared = shared.clone();
                    std::thread::Builder::new()
                        .name("spc-conn".into())
                        .spawn(move || handle(stream, tx, shared))
                        .ok();
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        })
        .ok();
}

fn reply(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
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
    if reader.read_line(&mut request_line).is_err() {
        return;
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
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
            reply_json(
                &mut stream,
                200,
                &serde_json::json!({
                    "phone": address,
                    "peer": true,
                    "path": if lossless { "lossless" } else { "opus" },
                    "listeners": shared.pcm_clients.lock().unwrap().len()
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
    // one second of slack: a phone that pauses for a moment must not lose a
    // chunk. the page reads this body in its own loop and never waits, and the
    // jitter buffer in front of the audio clock covers what is left.
    let (tx, rx) = std::sync::mpsc::sync_channel::<bytes::Bytes>(512);
    shared.pcm_clients.lock().unwrap().push((id, tx));

    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncache-control: no-store\r\nconnection: close\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        shared.pcm_clients.lock().unwrap().retain(|(cid, _)| *cid != id);
        return;
    }
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    loop {
        if shared.stopped() {
            break;
        }
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(chunk) => {
                if stream.write_all(&chunk).is_err() {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    shared.pcm_clients.lock().unwrap().retain(|(cid, _)| *cid != id);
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
