//! The streaming thread: binds the port, runs the http server, feeds webrtc.
//!
//! Audio path: the audio thread writes stereo f32 into the ring; this thread
//! resamples to 48 kHz, cuts 20 ms frames, encodes them with Opus and writes
//! them into a TrackLocalStaticSample. WebRTC does DTLS, SRTP and ICE with
//! local candidates only: no STUN, no TURN, nothing outside the LAN.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use rtc::media_stream::MediaStreamTrack;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use tokio::sync::mpsc::UnboundedReceiver;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder, RTCIceConnectionState, RTCPeerConnectionIceEvent,
    RTCPeerConnectionState, RTCSessionDescription,
};
use rtc::peer_connection::transport::RTCIceCandidateInit;

use opus_pure::{Application, OpusEncoder, MAX_PACKET_BYTES};

use crate::http;
use crate::ring::Consumer;
use crate::state::{PhoneLink, Shared, Signal, PORT};

/// Opus frame: 20 ms at 48 kHz. That is the frame size Opus is tuned for at a
/// high bitrate, and it keeps the packet overhead low.
const FRAME: usize = 960;
const FRAME_MS: u64 = 20;
const RATE: f64 = 48000.0;
/// Payload type the media engine gives opus (see register_default_codecs).
const OPUS_PT: u8 = 111;
const SSRC: u32 = 0x5341_4e54; // "SANT"
/// 320 kbps stereo on a lan: the wifi has room, so quality beats size.
const OPUS_BITRATE: i32 = 320_000;
const OPUS_FMTP: &str = "minptime=10;ptime=20;stereo=1;sprop-stereo=1;maxaveragebitrate=320000;useinbandfec=0;usedtx=0";

/// The threads a running engine owns. A handle is `None` when that thread never
/// started, which happens when the port was already taken.
pub struct Threads {
    pub stream: Option<std::thread::JoinHandle<()>>,
    pub http: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(shared: Arc<Shared>, consumer: Consumer) -> Threads {
    spawn_on(shared, consumer, PORT)
}

/// Bind `port` (0 asks the system for a free one) and start both threads. The
/// listener is bound here, so the caller knows at once whether the port was
/// taken.
pub(crate) fn spawn_on(shared: Arc<Shared>, consumer: Consumer, port: u16) -> Threads {
    let listener = match TcpListener::bind(("0.0.0.0", port)) {
        Ok(listener) => listener,
        Err(_) => {
            shared.port_busy.store(true, Ordering::SeqCst);
            return Threads {
                stream: None,
                http: None,
            };
        }
    };
    let _ = listener.set_nonblocking(true);
    // the port the listener really has: 8765 unless the caller asked for another
    let port = listener.local_addr().map(|address| address.port()).unwrap_or(port);

    // one secret per instance, in the qr code and in the address. without it
    // /pcm and the api answer 403, so a device that never scanned the qr code
    // cannot listen to the mix. eight hex digits is 4 billion tries, and a lan
    // request is not free.
    let token = new_token();
    *shared.token.lock().unwrap() = token.clone();
    let address = format!("http://{}:{}/?s={}", lan_ip(), port, token);
    *shared.address.lock().unwrap() = address;

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let http = http::serve(listener, tx, shared.clone());

    let stream = std::thread::Builder::new()
        .name("spc-stream".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .enable_io()
                .build()
            {
                Ok(runtime) => runtime,
                Err(_) => return,
            };
            runtime.block_on(pump(shared, rx, consumer));
        })
        .ok();

    Threads {
        stream,
        http: Some(http),
    }
}

/// The address the phone has to type: the local ip of this computer. A udp
/// socket that is connected but never sends picks the outgoing interface.
fn lan_ip() -> String {
    for probe in ["10.255.255.255:9", "8.8.8.8:80"] {
        if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if socket.connect(probe).is_ok() {
                if let Ok(local) = socket.local_addr() {
                    let ip = local.ip().to_string();
                    if ip != "0.0.0.0" && !ip.starts_with("127.") {
                        return ip;
                    }
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

/// Eight random hex digits from the standard library's seeded hasher: no new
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
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

struct Peer {
    pc: Arc<dyn PeerConnection>,
    track: Arc<TrackLocalStaticSample>,
}

async fn pump(shared: Arc<Shared>, mut rx: UnboundedReceiver<Signal>, consumer: Consumer) {
    let mut peer: Option<Peer> = None;
    let mut encoder = OpusEncoder::new(RATE as i32, 2, Application::Audio).ok().map(|mut e| {
        // quality first: the defaults are 64 kbps at complexity 9, which is a
        // telephone, not a mix
        e.bitrate_bps = num_env("SPC_BITRATE").unwrap_or(OPUS_BITRATE);
        e.complexity = num_env("SPC_COMPLEXITY").unwrap_or(10);
        // SPC_PLAIN=1 leaves the rest at the library defaults; the bisect
        // harness uses it to tell which setting breaks the decoder
        if std::env::var("SPC_PLAIN").is_err() {
            e.use_inband_fec = false;
            e.use_dtx = false;
            e.packet_loss_perc = 0;
            e.force_channels = Some(2);
            e.signal_type = Some(opus_pure::Signal::Music);
        }
        e
    });
    let mut host_rate = shared.sample_rate.load(Ordering::Relaxed);
    let mut resampler = Resampler::new(host_rate as f64);
    // 20 ms unless asked otherwise; SPC_FRAME_MS is for the bisect harness
    let frame_ms: u64 = std::env::var("SPC_FRAME_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &u64| [10, 20, 40, 60].contains(v))
        .unwrap_or(FRAME_MS);
    let frame_size = (RATE * frame_ms as f64 / 1000.0) as usize;
    let mut raw = Vec::<f32>::new();
    let mut pcm = Vec::<f32>::new();
    let mut frame = vec![0f32; frame_size * 2];
    let mut packet = vec![0u8; MAX_PACKET_BYTES];
    // frames of the 48 khz stream made so far: the clock the phone compares
    // its own play position with
    let mut pcm_pos: u64 = 0;

    let mut ticker = tokio::time::interval(Duration::from_millis(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    while !shared.stopped() {
        // the host can change its rate with a phone already connected. the
        // resampler has to follow, or the stream plays at the wrong speed from
        // then on and the phone's queue runs away.
        let rate_now = shared.sample_rate.load(Ordering::Relaxed);
        if rate_now != host_rate && rate_now > 0 {
            host_rate = rate_now;
            resampler.set_rate(host_rate as f64);
        }

        tokio::select! {
            _ = ticker.tick() => {}
            incoming = rx.recv() => {
                match incoming {
                    Some(Signal::Joined(link)) => {
                        if let Some(old) = peer.take() {
                            let _ = old.pc.close().await;
                            shared.listening.store(false, Ordering::SeqCst);
                        }
                        match build(shared.clone(), link).await {
                            Ok(new_peer) => peer = Some(new_peer),
                            Err(err) => {
                                eprintln!("saintphonecheck: webrtc setup failed: {err}");
                                shared.listening.store(false, Ordering::SeqCst);
                            }
                        }
                    }
                    Some(Signal::Message(msg)) => {
                        match msg.get("type").and_then(|t| t.as_str()) {
                            Some("answer") => {
                                shared.report.resolve("answer");
                            }
                            Some("candidate") => {
                                shared.report.resolve("candidate");
                            }
                            _ => {}
                        }
                        if let Some(current) = peer.as_ref() {
                            handle_message(current, &msg, &shared).await;
                        }
                    }
                    Some(Signal::Left) => {
                        if let Some(old) = peer.take() {
                            let _ = old.pc.close().await;
                        }
                        shared.listening.store(false, Ordering::SeqCst);
                    }
                    None => break,
                }
                continue;
            }
        }

        // audio: ring -> resampler -> 20 ms opus frames -> webrtc
        raw.clear();
        consumer.pop_into(&mut raw);
        if !raw.is_empty() {
            resampler.push(&raw, &mut pcm);
        }

        // lossless listeners get the same 48 khz stereo samples as raw f32,
        // bit for bit, before any codec touches them. every chunk starts with
        // a 16 byte head: a magic, its frame count and where it sits on the
        // capture clock. the page needs the position to say how old the audio
        // it plays is; its own queue cannot tell it that.
        let frames_out = (pcm.len() / 2) as u64;
        if frames_out > 0 {
            shared
                .pcm_pos
                .store(pcm_pos + frames_out, Ordering::Relaxed);
        }
        if frames_out > 0 && !shared.pcm_clients.lock().unwrap().is_empty() {
            let mut bytes = Vec::with_capacity(16 + pcm.len() * 4);
            bytes.extend_from_slice(b"SPC2");
            bytes.extend_from_slice(&(frames_out as u32).to_le_bytes());
            bytes.extend_from_slice(&pcm_pos.to_le_bytes());
            for sample in &pcm {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            let chunk = Bytes::from(bytes);
            shared
                .pcm_sent
                .fetch_add(frames_out * 8, Ordering::Relaxed);
            // every listener has a ring that holds 40 ms at most and drops the
            // oldest first, so this thread never waits and no page can be handed
            // a backlog, not after a reload and not after a stalled socket
            let mut clients = shared.pcm_clients.lock().unwrap();
            clients.retain(|(_, sink)| !sink.is_closed());
            for (_, sink) in clients.iter() {
                let lost = sink.push(chunk.clone(), frames_out as u32);
                if lost > 0 {
                    shared.pcm_dropped.fetch_add(lost, Ordering::Relaxed);
                }
            }
        }
        pcm_pos += frames_out;

        let Some(current) = peer.as_ref() else {
            pcm.clear();
            continue;
        };
        let Some(encoder) = encoder.as_mut() else {
            // no encoder: keep nothing, or the buffer grows for ever
            pcm.clear();
            continue;
        };

        while pcm.len() >= frame_size * 2 {
            frame.copy_from_slice(&pcm[..frame_size * 2]);
            pcm.drain(..frame_size * 2);
            if let Ok(written) = encoder.encode(&frame, frame_size, &mut packet) {
                let sample = rtc::media::Sample {
                    data: Bytes::copy_from_slice(&packet[..written]),
                    timestamp: Instant::now(),
                    duration: Duration::from_millis(frame_ms),
                    packet_timestamp: 0,
                    prev_dropped_packets: 0,
                    prev_padding_packets: 0,
                };
                if current
                    .track
                    .sample_writer(SSRC, OPUS_PT)
                    .write_sample(&sample)
                    .await
                    .is_ok()
                {
                    shared.packets.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    // bounded: a close that hangs must not keep this thread past the deadline
    if let Some(old) = peer.take() {
        let _ = tokio::time::timeout(Duration::from_millis(50), old.pc.close()).await;
    }
}

/// The events webrtc hands us. The candidate buffer is shared with the
/// signalling above so no candidate can overtake the offer.
struct Handler {
    link: Arc<PhoneLink>,
    held: Arc<Mutex<Vec<String>>>,
    offer_sent: Arc<AtomicBool>,
    shared: Arc<Shared>,
}

#[async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let Ok(init) = event.candidate.to_json() else {
            return;
        };
        let msg = serde_json::json!({
            "type": "candidate",
            "c": {
                "candidate": init.candidate,
                "sdpMid": init.sdp_mid,
                "sdpMLineIndex": init.sdp_mline_index
            }
        })
        .to_string();
        self.shared.report.set("candidate", "sending");
        if self.offer_sent.load(Ordering::SeqCst) {
            self.link.push(msg);
        } else {
            self.held.lock().unwrap().push(msg);
        }
    }

    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        eprintln!("saintphonecheck: ice {state:?}");
        self.shared.report.set("ice", format!("{state:?}"));
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        eprintln!("saintphonecheck: peer state {state:?}");
        self.shared.report.set("peer", format!("{state:?}"));
        let live = matches!(state, RTCPeerConnectionState::Connected);
        self.shared.listening.store(live, Ordering::SeqCst);
    }
}

async fn build(
    shared: Arc<Shared>,
    link: Arc<PhoneLink>,
) -> Result<Peer, Box<dyn std::error::Error + Send + Sync>> {
    let mut media = MediaEngine::default();
    // register opus ourselves first: add_codec keeps the first codec for a
    // payload type, so this is the one the offer carries
    media.register_codec(
        RTCRtpCodecParameters {
            rtp_codec: RTCRtpCodec {
                mime_type: "audio/opus".to_owned(),
                clock_rate: 48000,
                channels: 2,
                sdp_fmtp_line: OPUS_FMTP.to_owned(),
                rtcp_feedback: vec![],
            },
            payload_type: OPUS_PT,
        },
        RtpCodecKind::Audio,
    )?;
    media.register_default_codecs()?;

    // local candidates only: no STUN, no TURN
    let config = RTCConfigurationBuilder::default().build();

    let held: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let offer_sent = Arc::new(AtomicBool::new(false));
    let handler = Arc::new(Handler {
        link: link.clone(),
        held: held.clone(),
        offer_sent: offer_sent.clone(),
        shared: shared.clone(),
    });

    let built = PeerConnectionBuilder::new()
        .with_configuration(config)
        .with_media_engine(media)
        .with_handler(handler)
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await?;
    let pc: Arc<dyn PeerConnection> = Arc::new(built);

    shared.report.set("peer", "built");
    shared.report.resolve("offer");

    let track = Arc::new(TrackLocalStaticSample::new(
        Instant::now(),
        MediaStreamTrack::new(
            "saintphonecheck".to_owned(),
            "audio".to_owned(),
            "saintphonecheck".to_owned(),
            RtpCodecKind::Audio,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(SSRC),
                    ..Default::default()
                },
                codec: RTCRtpCodec {
                    mime_type: "audio/opus".to_owned(),
                    clock_rate: 48000,
                    channels: 2,
                    sdp_fmtp_line: OPUS_FMTP.to_owned(),
                    rtcp_feedback: vec![],
                },
                active: true,
                ..Default::default()
            }],
        ),
    )?);

    let sendable: Arc<dyn TrackLocal> = track.clone();
    pc.add_track(sendable).await?;
    shared.report.resolve("track");

    // the page pings on this channel; echo it back so the page can measure the
    // round trip. It is the only thing that crosses the data channel.
    let channel: Arc<dyn DataChannel> = pc.create_data_channel("ping", None).await?;
    let echo = channel.clone();
    let report = shared.clone();
    tokio::spawn(async move {
        while let Some(event) = echo.poll().await {
            match event {
                DataChannelEvent::OnOpen => report.report.resolve("channel"),
                DataChannelEvent::OnMessage(message) => {
                    // the page pings with a json string and parses the reply as
                    // text, so the echo must stay text and not become binary
                    match std::str::from_utf8(&message.data) {
                        Ok(text) => {
                            if let Err(err) = echo.send_text(text).await {
                                report.report.set("echo", format!("{err}"));
                            }
                        }
                        Err(_) => {
                            let data = BytesMut::from(&message.data[..]);
                            let _ = echo.send(data).await;
                        }
                    }
                }
                _ => {}
            }
        }
    });

    let offer = pc.create_offer(None).await?;
    pc.set_local_description(offer).await?;

    // the offer goes out first, then the candidates that were held back
    if let Some(local) = pc.local_description().await {
        let inline = local.sdp.matches("a=candidate").count();
        eprintln!(
            "saintphonecheck: offer {} bytes, {inline} inline candidates",
            local.sdp.len()
        );
        for line in local.sdp.lines() {
            if line.starts_with("a=fmtp:111") || line.starts_with("a=rtpmap:111") {
                eprintln!("saintphonecheck: {line}");
            }
        }
        shared.report.set("offer", format!("{} bytes", local.sdp.len()));
        link.push(
            serde_json::json!({
                "type": "offer",
                "sdp": { "type": "offer", "sdp": local.sdp }
            })
            .to_string(),
        );
        shared.report.resolve("offer-sent");
    }
    offer_sent.store(true, Ordering::SeqCst);
    for msg in held.lock().unwrap().drain(..) {
        link.push(msg);
    }

    Ok(Peer { pc, track })
}

async fn handle_message(peer: &Peer, msg: &serde_json::Value, shared: &Arc<Shared>) {
    match msg.get("type").and_then(|t| t.as_str()) {
        Some("answer") => {
            if let Some(sdp) = msg
                .get("sdp")
                .and_then(|s| s.get("sdp"))
                .and_then(|s| s.as_str())
            {
                match RTCSessionDescription::answer(sdp.to_string()) {
                    Ok(answer) => match peer.pc.set_remote_description(answer).await {
                        Ok(()) => {
                            eprintln!("saintphonecheck: answer accepted");
                            for line in sdp.lines() {
                                if line.starts_with("m=audio")
                                    || line.starts_with("a=fmtp:")
                                    || line.starts_with("a=rtpmap:111")
                                {
                                    eprintln!("saintphonecheck: answer {line}");
                                }
                            }
                            shared.report.resolve("answer");
                        }
                        Err(err) => {
                            eprintln!("saintphonecheck: bad answer: {err}");
                            shared.report.set("answer", format!("rejected: {err}"));
                        }
                    },
                    Err(err) => {
                        eprintln!("saintphonecheck: unreadable answer: {err}");
                        shared.report.set("answer", format!("unreadable: {err}"));
                    }
                }
            }
        }
        Some("candidate") => {
            if let Some(c) = msg.get("c") {
                let init = RTCIceCandidateInit {
                    candidate: c
                        .get("candidate")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    sdp_mid: c.get("sdpMid").and_then(|v| v.as_str()).map(str::to_string),
                    sdp_mline_index: c
                        .get("sdpMLineIndex")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u16),
                    username_fragment: None,
                    url: None,
                };
                if !init.candidate.is_empty() {
                    if let Err(err) = peer.pc.add_ice_candidate(init).await {
                        eprintln!("saintphonecheck: candidate rejected: {err}");
                    }
                }
            }
        }
        Some("ready") => {
            // the page announces itself; the offer is already on its way
        }
        _ => {}
    }
}

/// Make sure a wave that went through the resampler has no seam at a block
/// boundary: no dropped frame, no repeated frame, at every host rate.
#[cfg(test)]
mod tests {
    use super::Resampler;

    /// 60 seconds of a ramp through the resampler at `rate`. Every output step
    /// must be the same size; a dropped or repeated frame changes one step.
    #[test]
    fn resampler_has_no_seam_at_44100_48000_96000() {
        for rate in [44100.0f64, 48000.0, 96000.0] {
            let block = (rate / 93.75).round() as usize; // about 512 frames at 48k
            let mut resampler = Resampler::new(rate);
            let mut out: Vec<f32> = Vec::new();
            let mut input_frames = 0usize;
            let mut step_in = 0.0f64;
            let blocks = (rate * 60.0 / block as f64) as usize;
            let mut worst = 0.0f64;
            let mut seams = 0usize;

            for _ in 0..blocks {
                let mut buf = Vec::with_capacity(block * 2);
                for _ in 0..block {
                    // ramp from -0.5 to 0.5 over one second
                    let v = (-0.5 + (input_frames as f64 / rate)) as f32;
                    step_in = 1.0 / rate;
                    input_frames += 1;
                    buf.push(v);
                    buf.push(v);
                }
                let before = out.len();
                resampler.push(&buf, &mut out);
                // every new frame must step by the resampled ramp slope
                for i in (before + 1).max(1)..out.len() / 2 {
                    let step = (out[2 * i] - out[2 * i - 2]).abs() as f64;
                    let expect = step_in * rate / 48000.0;
                    let error = (step - expect).abs() / expect;
                    if error > worst {
                        worst = error;
                    }
                    if error > 0.5 {
                        seams += 1;
                    }
                }
            }

            let expected = input_frames as f64 * 48000.0 / rate;
            let drift = (out.len() as f64 / 2.0 - expected).abs();
            assert!(drift <= 2.0, "{rate} hz: {} frames out for {expected} expected", out.len() / 2);
            assert_eq!(seams, 0, "{rate} hz: {seams} seams, worst step error {worst:.3}");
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

/// Linear resampling from the host rate to 48 kHz. The host rate is often
/// 44.1 kHz, and Opus only speaks 48 kHz in WebRTC.
struct Resampler {
    step: f64,
    position: f64,
    last: Option<[f32; 2]>,
}

impl Resampler {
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

    /// Resample one block. `position` is fractional and kept across blocks, so
    /// the read pointer of the next block starts exactly where this one stopped.
    /// Index -1 is the last frame of the previous block; without it the seam
    /// repeats one frame and drops another, which is a click every block.
    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames = input.len() / 2;
        if frames == 0 {
            return;
        }
        let prev = self.last;
        let get = |i: i64| -> [f32; 2] {
            if i < 0 {
                prev.unwrap_or([0.0, 0.0])
            } else {
                let i = (i as usize).min(frames - 1);
                [input[2 * i], input[2 * i + 1]]
            }
        };

        while self.position < frames as f64 - 1.0 {
            let floor = self.position.floor();
            let t = (self.position - floor) as f32;
            let a = get(floor as i64);
            let b = get(floor as i64 + 1);
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.position += self.step;
        }

        self.last = Some([input[2 * (frames - 1)], input[2 * (frames - 1) + 1]]);
        // the part of the block we did not read yet, ready for the next block
        self.position -= frames as f64;
    }
}
