//! A lock free single producer single consumer ring buffer for interleaved
//! stereo f32. The audio thread is the only writer, the streaming thread is the
//! only reader. Samples are stored as atomic bits so no `unsafe` is needed.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

pub struct Ring {
    data: Box<[AtomicU32]>,
    mask: usize,
    write: AtomicUsize,
    read: AtomicUsize,
}

pub struct Producer {
    ring: Arc<Ring>,
}

pub struct Consumer {
    ring: Arc<Ring>,
}

impl Ring {
    pub fn new(capacity_samples: usize) -> (Producer, Consumer) {
        let size = capacity_samples.next_power_of_two();
        let mut data = Vec::with_capacity(size);
        for _ in 0..size {
            data.push(AtomicU32::new(0));
        }
        let ring = Arc::new(Self {
            data: data.into_boxed_slice(),
            mask: size - 1,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        });
        (
            Producer { ring: ring.clone() },
            Consumer { ring },
        )
    }
}

impl Producer {
    /// Called on the audio thread. Never blocks, never allocates.
    pub fn push(&self, left: &[f32], right: &[f32]) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return;
        }
        let r = &self.ring;
        let write = r.write.load(Ordering::Relaxed);
        let read = r.read.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let space = (r.data.len() - used) / 2;
        let n = frames.min(space);
        for i in 0..n {
            let a = write.wrapping_add(2 * i) & r.mask;
            let b = write.wrapping_add(2 * i + 1) & r.mask;
            r.data[a].store(left[i].to_bits(), Ordering::Relaxed);
            r.data[b].store(right[i].to_bits(), Ordering::Relaxed);
        }
        r.write.store(write.wrapping_add(2 * n), Ordering::Release);
    }
}

impl Consumer {
    /// Called on the streaming thread. Appends every available sample.
    pub fn pop_into(&self, out: &mut Vec<f32>) {
        let r = &self.ring;
        let read = r.read.load(Ordering::Relaxed);
        let write = r.write.load(Ordering::Acquire);
        let n = write.wrapping_sub(read);
        for i in 0..n {
            let a = read.wrapping_add(i) & r.mask;
            out.push(f32::from_bits(r.data[a].load(Ordering::Relaxed)));
        }
        r.read.store(write, Ordering::Release);
    }
}
