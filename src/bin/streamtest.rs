//! Headless check of the exact code the plug-in runs: the same ring, resampler,
//! opus encoder, webrtc peer and http server. Instead of the DAW it makes a
//! 440 Hz test tone. Use it to measure the audio path without a DAW.
//!
//!   cargo run --release --bin streamtest
//!   then open the printed address on the phone, or run tools/measure.mjs

use std::f64::consts::TAU;
use std::sync::atomic::Ordering;
use std::time::Duration;

use saintphonecheck::ring::Ring;
use saintphonecheck::state::Shared;

fn main() {
    let shared = Shared::new();
    shared.sample_rate.store(48000, Ordering::Relaxed);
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
    println!("ctrl+c to stop");

    let block = 64usize;
    let mut left = vec![0f32; block];
    let mut right = vec![0f32; block];
    let mut phase = 0.0f64;
    let mut written = 0u64;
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

        std::thread::sleep(Duration::from_millis(2));
    }
}
