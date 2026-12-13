//! Headless check of the exact code the plug-in runs: the same ring, resampler,
//! opus encoder, webrtc peer and http server. Instead of the DAW it makes a
//! 440 Hz test tone, or pushes a wav file when SPC_WAV is set.
//!
//!   cargo run --release --bin streamtest
//!   SPC_WAV=docs/quality/source.wav cargo run --release --bin streamtest
//!   SPC_RATE=44100 cargo run --release --bin streamtest   (44.1 / 48 / 88.2 / 96 khz)

use std::f64::consts::TAU;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use saintphonecheck::ring::Ring;
use saintphonecheck::state::Shared;

fn main() {
    // the host rate the resampler has to deal with; 48 khz unless asked
    let host_rate: u32 = std::env::var("SPC_RATE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| [44100u32, 48000, 88200, 96000].contains(v))
        .unwrap_or(48000);
    let shared = Shared::new();
    shared.sample_rate.store(host_rate, Ordering::Relaxed);
    let (producer, consumer) = Ring::new(1 << 19);
    let _stream = saintphonecheck::stream::spawn(shared.clone(), consumer);

    let mut address = String::new();
    for _ in 0..200 {
        let current = shared.address.lock().unwrap().clone();
        if !current.is_empty() {
            address = current;
            break;
        }
        if shared.port_busy.load(Ordering::SeqCst) {
            eprintln!("port 8765 is already in use");
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    if address.is_empty() {
        eprintln!("the server did not start");
        return;
    }
    println!("phone page: {address}");

    let wav = std::env::var("SPC_WAV").ok().and_then(|path| match load_wav(&path) {
        Ok(samples) => {
            println!("source: {path}, {} frames at 48 khz stereo", samples.len() / 2);
            Some(samples)
        }
        Err(err) => {
            eprintln!("cannot read {path}: {err}");
            None
        }
    });
    if std::env::var("SPC_SELFTEST").is_ok() {
        if let Some(samples) = wav.as_ref() {
            selftest(samples);
        }
    }
    println!("ctrl+c to stop");

    // how fast the source runs against the wall clock. 1.0 is a host in real
    // time; SPC_TEMPO=0.98 is a phone whose own clock is two percent fast, and
    // then the page has to hold its buffer against a real drift
    let tempo: f64 = std::env::var("SPC_TEMPO")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &f64| (0.5..=1.5).contains(v))
        .unwrap_or(1.0);

    // 2 ms of host audio per tick: real time, like a host does
    let block = (host_rate / 500).max(16) as usize;
    println!("host rate: {host_rate} hz, {block} frames per 2 ms tick, source tempo {tempo}");
    let mut left = vec![0f32; block];
    let mut right = vec![0f32; block];
    let mut phase = 0.0f64;
    let mut written = 0u64;
    let mut ticked = 0u64;
    let mut cursor = 0usize;
    let mut was_listening = false;
    let mut printed = 0usize;
    let started = std::time::Instant::now();

    loop {
        // print each handshake stage once, so a stall names its place
        let stages = shared.report.lines();
        while printed < stages.len() {
            println!("{:>6.1}s  {}", started.elapsed().as_secs_f32(), stages[printed]);
            printed += 1;
        }

        match wav.as_ref() {
            Some(samples) => {
                let frames = samples.len() / 2;
                for i in 0..block {
                    let at = (cursor + i) % frames;
                    left[i] = samples[2 * at];
                    right[i] = samples[2 * at + 1];
                }
                cursor = (cursor + block) % frames;
            }
            None => {
                // 440 Hz, left and right a little different so stereo is audible
                for i in 0..block {
                    let pulse = 0.55 + 0.45 * (written as f64 * TAU * 0.7 / 48000.0).sin();
                    let value = (phase.sin() * 0.08 * pulse) as f32;
                    left[i] = value;
                    right[i] = (value * 0.85) as f32;
                    phase += TAU * 440.0 / 48000.0;
                    if phase > TAU {
                        phase -= TAU;
                    }
                }
            }
        }
        producer.push(&left, &right);
        written += block as u64;

        let listening = shared.listening.load(Ordering::SeqCst);
        if listening != was_listening {
            println!(
                "{} after {:.1}s",
                if listening { "listening" } else { "not connected" },
                started.elapsed().as_secs_f32()
            );
            was_listening = listening;
        }
        if shared.port_busy.load(Ordering::SeqCst) {
            eprintln!("port 8765 is already in use");
            return;
        }

        // pace against a fixed clock, not a fixed sleep: a 2 ms sleep that
        // really takes 2.1 ms feeds 5 % too little audio and every buffer in
        // the chain drains, which looks exactly like a stutter
        ticked += 1;
        let due = started + Duration::from_micros((ticked as f64 * 2000.0 / tempo) as u64);
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
    }
}

/// Encode a few frames from the source and decode them again, so a broken
/// payload shows up here instead of as silence in the browser.
fn selftest(samples: &[f32]) {
    use opus_pure::{Application, OpusDecoder, OpusEncoder, MAX_PACKET_BYTES};

    let frame_size = 960usize;
    let mut enc = match OpusEncoder::new(48000, 2, Application::Audio) {
        Ok(enc) => enc,
        Err(err) => {
            eprintln!("selftest: encoder: {err}");
            return;
        }
    };
    enc.bitrate_bps = std::env::var("SPC_BITRATE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(320_000);
    enc.complexity = std::env::var("SPC_COMPLEXITY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    if std::env::var("SPC_PLAIN").is_err() {
        enc.use_inband_fec = false;
        enc.use_dtx = false;
        enc.packet_loss_perc = 0;
        enc.force_channels = Some(2);
        enc.signal_type = Some(opus_pure::Signal::Music);
    }

    let mut dec = match OpusDecoder::new(48000, 2) {
        Ok(dec) => dec,
        Err(err) => {
            eprintln!("selftest: decoder: {err}");
            return;
        }
    };

    let mut packet = vec![0u8; MAX_PACKET_BYTES];
    let mut out = vec![0f32; frame_size * 2];
    let mut sizes = Vec::new();
    let mut input = Vec::<f32>::new();
    let mut decoded = Vec::<f32>::new();

    for start in (0..samples.len().saturating_sub(frame_size * 2)).step_by(frame_size * 2).take(20) {
        let frame = &samples[start..start + frame_size * 2];
        let Ok(written) = enc.encode(frame, frame_size, &mut packet) else {
            eprintln!("selftest: encode failed at frame {start}");
            return;
        };
        sizes.push(written);
        match dec.decode(&packet[..written], frame_size, &mut out) {
            Ok(n) => {
                input.extend_from_slice(frame);
                decoded.extend_from_slice(&out[..n * 2]);
            }
            Err(err) => {
                eprintln!("selftest: decode failed: {err}");
                return;
            }
        }
    }

    // the decoder has a lookahead, so line the two up before comparing; the
    // score is normalized, or a loud part wins over the right part
    let window = 24000usize.min(decoded.len().saturating_sub(2400));
    let mut best = (0usize, f64::MIN);
    let mut sig_in = 0f64;
    for i in 0..window {
        sig_in += (input[i] as f64) * (input[i] as f64);
    }
    if window > 0 && sig_in > 0.0 {
        for lag in 0..2400usize {
            if decoded.len() <= lag + window {
                break;
            }
            let mut dot = 0f64;
            let mut sig_dec = 0f64;
            for i in 0..window {
                let d = decoded[lag + i] as f64;
                dot += (input[i] as f64) * d;
                sig_dec += d * d;
            }
            let score = dot / (sig_in * sig_dec).sqrt().max(1e-12);
            if score > best.1 {
                best = (lag, score);
            }
        }
    }
    let lag = best.0;
    let corr = best.1;
    let mut err = 0f64;
    let mut sig = 0f64;
    let mut count = 0usize;
    for i in lag..decoded.len() {
        let d = (decoded[i] - input[i - lag]) as f64;
        err += d * d;
        sig += (input[i - lag] as f64) * (input[i - lag] as f64);
        count += 1;
    }

    let snr = 10.0 * (sig / err.max(1e-12)).log10();
    let bytes: usize = sizes.iter().sum();
    let kbps = bytes as f64 * 8.0 / (sizes.len() as f64 * 0.02) / 1000.0;
    println!(
        "selftest: {} frames, {:.0}..{:.0} bytes each, {:.0} kbps, lag {} samples, corr {:.4}, {} compared, round trip snr {:.1} db",
        sizes.len(),
        sizes.iter().copied().min().unwrap_or(0) as f64,
        sizes.iter().copied().max().unwrap_or(0) as f64,
        kbps,
        lag,
        corr,
        count,
        snr
    );
}

/// Read a 16 bit stereo 48 kHz pcm wav. Enough for the quality source file.
fn load_wav(path: &str) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a wav file".into());
    }
    let mut at = 12usize;
    let mut channels = 2u16;
    let mut width = 2u16;
    let mut rate = 48000u32;
    let mut data: Option<&[u8]> = None;

    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = bytes.get(at + 8..at + 8 + len).unwrap_or(&[]);
        match id {
            b"fmt " => {
                if body.len() >= 16 {
                    channels = u16::from_le_bytes([body[2], body[3]]);
                    rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                    width = u16::from_le_bytes([body[14], body[15]]) / 8;
                }
            }
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + len + (len & 1);
    }

    let data = data.ok_or("no data chunk")?;
    if channels != 2 || width != 2 || rate != 48000 {
        return Err(format!(
            "need stereo 16 bit 48 khz, got {channels} ch, {width} bytes, {rate} hz"
        ));
    }
    Ok(data
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.0)
        .collect())
}
