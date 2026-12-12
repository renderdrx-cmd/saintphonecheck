//! The streaming thread: binds the port, runs the http server, feeds webrtc.
//!
//! Audio path: the audio thread writes stereo f32 into the ring; this thread
//! resamples to 48 kHz, cuts 10 ms frames, encodes them with Opus and writes
//! them into a TrackLocalStaticSample. WebRTC does DTLS, SRTP and ICE with
//! local candidates only: no STUN, no TURN, nothing outside the LAN.

use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use rtc::media_stream::MediaStreamTrack;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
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

/// Opus frame: 10 ms at 48 kHz. Small packets keep the jitter buffer small.
const FRAME: usize = 480;
const RATE: f64 = 48000.0;
/// Payload type the media engine gives opus (see register_default_codecs).
const OPUS_PT: u8 = 111;
const SSRC: u32 = 0x5341_4e54; // "SANT"

pub fn spawn(shared: Arc<Shared>, consumer: Consumer) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("spc-stream".into())
        .spawn(move || run(shared, consumer))
        .expect("stream thread")
}

fn run(shared: Arc<Shared>, consumer: Consumer) {
    let listener = match TcpListener::bind(("0.0.0.0", PORT)) {
        Ok(listener) => listener,
        Err(_) => {
            shared.port_busy.store(true, Ordering::SeqCst);
            return;
        }
    };
    let _ = listener.set_nonblocking(true);

    let address = format!("http://{}:{}/", lan_ip(), PORT);
    *shared.address.lock().unwrap() = address;

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    http::serve(listener, tx, shared.clone());

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .enable_io()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return,
    };
    runtime.block_on(pump(shared, rx, consumer));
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

struct Peer {
    pc: Arc<dyn PeerConnection>,
    track: Arc<TrackLocalStaticSample>,
}

async fn pump(shared: Arc<Shared>, mut rx: UnboundedReceiver<Signal>, consumer: Consumer) {
    let mut peer: Option<Peer> = None;
    let mut encoder = OpusEncoder::new(RATE as i32, 2, Application::Audio).ok();
    let mut resampler = Resampler::new(shared.sample_rate.load(Ordering::Relaxed) as f64);
    let mut raw = Vec::<f32>::new();
    let mut pcm = Vec::<f32>::new();
    let mut frame = vec![0f32; FRAME * 2];
    let mut packet = vec![0u8; MAX_PACKET_BYTES];

    let mut ticker = tokio::time::interval(Duration::from_millis(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    while !shared.stopped() {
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

        // audio: ring -> resampler -> 10 ms opus frames -> webrtc
        raw.clear();
        consumer.pop_into(&mut raw);
        if !raw.is_empty() {
            resampler.push(&raw, &mut pcm);
        }

        let Some(current) = peer.as_ref() else {
            pcm.clear();
            continue;
        };
        let Some(encoder) = encoder.as_mut() else {
            continue;
        };

        while pcm.len() >= FRAME * 2 {
            frame.copy_from_slice(&pcm[..FRAME * 2]);
            pcm.drain(..FRAME * 2);
            if let Ok(written) = encoder.encode(&frame, FRAME, &mut packet) {
                let sample = rtc::media::Sample {
                    data: Bytes::copy_from_slice(&packet[..written]),
                    timestamp: Instant::now(),
                    duration: Duration::from_millis(10),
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

    if let Some(old) = peer.take() {
        let _ = old.pc.close().await;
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
                    sdp_fmtp_line: "minptime=10;useinbandfec=0;stereo=1".to_owned(),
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

/// Linear resampling from the host rate to 48 kHz. The host rate is often
/// 44.1 kHz, and Opus only speaks 48 kHz in WebRTC.
struct Resampler {
    step: f64,
    position: f64,
    last: Option<[f32; 2]>,
}

impl Resampler {
    fn new(source_rate: f64) -> Self {
        let rate = if source_rate > 0.0 { source_rate } else { 48000.0 };
        Self {
            step: rate / RATE,
            position: 0.0,
            last: None,
        }
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames = input.len() / 2;
        if frames == 0 {
            return;
        }
        let get = |i: usize| -> [f32; 2] {
            if i < frames {
                [input[2 * i], input[2 * i + 1]]
            } else {
                self.last.unwrap_or([0.0, 0.0])
            }
        };

        // continue from the last frame of the previous block
        let mut index = 0usize;
        if let Some(previous) = self.last {
            while self.position < 1.0 {
                let next = get(index);
                let t = self.position as f32;
                out.push(previous[0] + (next[0] - previous[0]) * t);
                out.push(previous[1] + (next[1] - previous[1]) * t);
                self.position += self.step;
            }
            self.position -= 1.0;
        }

        while self.position + self.step < frames as f64 {
            let a = get(index);
            let b = get(index + 1);
            let t = self.position as f32;
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.position += self.step;
            index = self.position as usize;
            if index >= frames {
                break;
            }
        }

        self.last = Some([input[2 * (frames - 1)], input[2 * (frames - 1) + 1]]);
        self.position -= frames as f64;
        if self.position < 0.0 {
            self.position = 0.0;
        }
    }
}
