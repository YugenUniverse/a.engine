//! GPU pass times for the profiler: timestamps written between the passes
//! of an encoder, read back frames later without waiting, and handed to
//! `ae_profile` for the frame they were drawn in.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Timestamps an encoder can hold (sections + 1).
const CAP: u32 = 32;
/// Readbacks in flight (frames the results may trail by).
const RING: usize = 8;

const IDLE: u8 = 0;
const WAITING: u8 = 1;
const MAPPED: u8 = 2;

/// One encoder's timestamps on their way back.
struct Read {
    buf: wgpu::Buffer,
    state: Arc<AtomicU8>,
    frame: u64,
    names: Vec<&'static str>,
}

/// Times the sections of an encoder: [`GpuTimer::begin`], a
/// [`GpuTimer::mark`] after each section (named for what came before it),
/// [`GpuTimer::finish`] before submitting, [`GpuTimer::submitted`] after.
pub(crate) struct GpuTimer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    reads: Vec<Read>,
    /// Ticks to milliseconds.
    period: f64,
    /// The sections marked in the open encoder (None: not timing it).
    open: Option<Vec<&'static str>>,
    /// The readback the last finished encoder copied into, to map.
    copied: Option<usize>,
}

impl GpuTimer {
    /// A timer, if the device can write timestamps inside encoders.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let need = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !device.features().contains(need) {
            return None;
        }
        let bytes = CAP as u64 * 8;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("ae timer"),
            ty: wgpu::QueryType::Timestamp,
            count: CAP,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae timer resolve"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let reads = (0..RING)
            .map(|_| Read {
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ae timer readback"),
                    size: bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(IDLE)),
                frame: 0,
                names: Vec::new(),
            })
            .collect();
        let period = queue.get_timestamp_period() as f64 / 1e6;
        Some(Self { set, resolve, reads, period, open: None, copied: None })
    }

    /// Starts timing `encoder` (only while the profiler is on, and a
    /// readback is free).
    pub fn begin(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.open = None;
        if !ae_profile::enabled() || !self.reads.iter().any(|r| r.state.load(Ordering::Acquire) == IDLE) {
            return;
        }
        encoder.write_timestamp(&self.set, 0);
        self.open = Some(Vec::new());
    }

    /// The section since the last mark (or the start) was `name`.
    pub fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, name: &'static str) {
        let Some(names) = &mut self.open else { return };
        if names.len() as u32 + 1 >= CAP {
            return;
        }
        names.push(name);
        encoder.write_timestamp(&self.set, names.len() as u32);
    }

    /// Copies the encoder's timestamps out (record before submitting).
    pub fn finish(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some(names) = self.open.take() else { return };
        let Some(i) = self.reads.iter().position(|r| r.state.load(Ordering::Acquire) == IDLE) else { return };
        if names.is_empty() {
            return;
        }
        let n = names.len() as u32 + 1;
        encoder.resolve_query_set(&self.set, 0..n, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.reads[i].buf, 0, n as u64 * 8);
        let r = &mut self.reads[i];
        r.frame = ae_profile::frame_index();
        r.names = names;
        r.state.store(WAITING, Ordering::Release);
        self.copied = Some(i);
    }

    /// After the encoder was submitted: its readback starts on its way.
    pub fn submitted(&mut self) {
        let Some(i) = self.copied.take() else { return };
        let r = &self.reads[i];
        let state = r.state.clone();
        let bytes = (r.names.len() as u64 + 1) * 8;
        r.buf.map_async(wgpu::MapMode::Read, ..bytes, move |ok| {
            // (Failed: the buffer comes free again, the frame untimed.)
            state.store(if ok.is_ok() { MAPPED } else { IDLE }, Ordering::Release);
        });
    }

    /// Hands the times that have come back to the profiler (doesn't wait).
    pub fn collect(&mut self, device: &wgpu::Device) {
        if self.reads.iter().all(|r| r.state.load(Ordering::Acquire) == IDLE) {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        for r in &mut self.reads {
            if r.state.load(Ordering::Acquire) != MAPPED {
                continue;
            }
            let bytes = (r.names.len() as u64 + 1) * 8;
            if let Ok(view) = r.buf.get_mapped_range(..bytes) {
                let ticks: &[u64] = bytemuck::cast_slice(&view);
                for (name, ms) in r.names.iter().zip(sections(ticks, self.period)) {
                    if let Some(ms) = ms {
                        ae_profile::gpu(r.frame, name, ms);
                    }
                }
            }
            r.buf.unmap();
            r.state.store(IDLE, Ordering::Release);
        }
    }

    /// Waits for every readback in flight and hands its times on (tests,
    /// benchmarks).
    pub fn flush(&mut self, device: &wgpu::Device) {
        if self.reads.iter().any(|r| r.state.load(Ordering::Acquire) == WAITING) {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.collect(device);
    }
}

/// The times between timestamps (ms), None for a section that can't be
/// right. The last timestamp comes after all the work, so it is trusted;
/// another counts if it is no later and less than a second before it.
/// (GL on Mesa stamps the first timestamps of a submission, those before
/// its first real work, with another clock over an hour off: the sections
/// they end go untimed rather than timed wrong.)
fn sections(ticks: &[u64], period: f64) -> Vec<Option<f32>> {
    let Some(&last) = ticks.last() else { return Vec::new() };
    let before = |t: u64| (last as f64 - t as f64) * period;
    // (A hair after the last: none, when nothing ran between.)
    let good = |t: u64| (-0.01..1000.0).contains(&before(t));
    ticks
        .windows(2)
        .map(|w| (good(w[0]) && good(w[1])).then(|| (before(w[0]) - before(w[1])).max(0.0) as f32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::sections;

    #[test]
    fn only_sane_timestamps_count() {
        // Ticks of 1 µs.
        let ms = 0.001;
        let near = |v: Vec<Option<f32>>, want: &[Option<f32>]| {
            v.len() == want.len()
                && v.iter().zip(want).all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-3,
                    (a, b) => a == b,
                })
        };
        assert!(near(sections(&[1000, 3000, 3000, 7000], ms), &[Some(2.0), Some(0.0), Some(4.0)]));
        assert!(near(sections(&[1000, 999, 1000], ms), &[Some(0.0), Some(0.001)]), "a hair backwards");
        // The first stamps on another clock (as Mesa's GL does): the
        // sections they end go untimed, the rest count.
        let mixed = [4_394_857_082, 4_394_858_000, 47_951_554, 47_952_306, 47_961_245];
        assert!(near(sections(&mixed, ms), &[None, None, Some(0.752), Some(8.939)]));
        assert!(near(sections(&[0, 4_017_260_207], ms), &[None]));
        assert!(sections(&[5], ms).is_empty() && sections(&[], ms).is_empty());
    }
}
