//! Turning captured audio into the stream ffmpeg reads (the NAudio pipeline of C#
//! `AudioCapture`): each source is decoded to float, reduced or expanded to stereo, resampled
//! to 48 kHz and buffered; the sources are then summed into steady 20 ms chunks of `f32le`.
//!
//! A source that runs dry contributes silence rather than a gap. A source that runs ahead of
//! the pump (the pump was held up by a full pipe, or the device clock runs fast) keeps only
//! its newest [`MAX_BACKLOG_MS`], so audio never falls permanently behind the video. (The C#
//! app buffered two seconds and dropped the newest samples instead.)

use std::collections::VecDeque;
use std::time::Duration;

/// The mixed stream: 48 kHz stereo 32-bit float.
pub const MIX_SAMPLE_RATE: u32 = 48_000;
pub const MIX_CHANNELS: u16 = 2;
/// One pump tick: 20 ms of audio.
pub const CHUNK_INTERVAL: Duration = Duration::from_millis(20);
pub const CHUNK_FRAMES: usize = (MIX_SAMPLE_RATE / 50) as usize;
/// Interleaved samples in one chunk.
pub const CHUNK_SAMPLES: usize = CHUNK_FRAMES * MIX_CHANNELS as usize;
/// How far a source may run ahead of the pump, in milliseconds: well above the device's
/// 10 ms packets and the pump's 20 ms chunks, small enough to stay in sync.
pub const MAX_BACKLOG_MS: usize = 200;

/// `WAVEFORMATEX.wFormatTag` values (an EXTENSIBLE format's sub-format resolves to one).
pub const WAVE_FORMAT_PCM: u16 = 1;
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// How one sample is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Float32,
    Int16,
    Int24,
    Int32,
}

impl SampleKind {
    pub fn bytes(self) -> usize {
        match self {
            SampleKind::Int16 => 2,
            SampleKind::Int24 => 3,
            SampleKind::Float32 | SampleKind::Int32 => 4,
        }
    }

    /// The sample at the start of `b` (at least [`SampleKind::bytes`] long) as a float in
    /// about `[-1, 1]`.
    fn decode(self, b: &[u8]) -> f32 {
        match self {
            SampleKind::Float32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            SampleKind::Int16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
            // Shift into the top of an i32 so the sign extends, then scale down.
            SampleKind::Int24 => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0,
            SampleKind::Int32 => {
                i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0
            }
        }
    }
}

/// A capture device's stream format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub kind: SampleKind,
}

impl StreamFormat {
    /// From `WAVEFORMATEX` fields: the format tag (an EXTENSIBLE format's sub-format already
    /// resolved to PCM or IEEE float) and the container bits per sample. `None` for anything
    /// that cannot be decoded.
    pub fn from_wave(tag: u16, channels: u16, sample_rate: u32, bits: u16) -> Option<Self> {
        let kind = match (tag, bits) {
            (WAVE_FORMAT_IEEE_FLOAT, 32) => SampleKind::Float32,
            (WAVE_FORMAT_PCM, 16) => SampleKind::Int16,
            (WAVE_FORMAT_PCM, 24) => SampleKind::Int24,
            (WAVE_FORMAT_PCM, 32) => SampleKind::Int32,
            _ => return None,
        };
        (channels > 0 && sample_rate > 0).then_some(Self {
            sample_rate,
            channels,
            kind,
        })
    }

    /// The mixed stream's own format.
    pub fn mix() -> Self {
        Self {
            sample_rate: MIX_SAMPLE_RATE,
            channels: MIX_CHANNELS,
            kind: SampleKind::Float32,
        }
    }

    /// Bytes per frame (one sample of every channel).
    pub fn block_align(&self) -> usize {
        self.channels as usize * self.kind.bytes()
    }
}

/// Linear-interpolation resampler for interleaved stereo float, carrying its phase and last
/// frame across calls so consecutive packets join without clicks.
#[derive(Debug, Clone, PartialEq)]
pub struct StereoResampler {
    /// Input frames per output frame.
    step: f64,
    /// Position of the next output frame, in input frames counted from `prev`.
    pos: f64,
    prev: [f32; 2],
}

impl StereoResampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        Self {
            step: from_rate.max(1) as f64 / to_rate.max(1) as f64,
            pos: 0.0,
            prev: [0.0; 2],
        }
    }

    pub fn is_passthrough(&self) -> bool {
        self.step == 1.0
    }

    /// Resample `input` (interleaved stereo) and append the result to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let n = input.len() / 2;
        if n == 0 {
            return;
        }
        if self.is_passthrough() {
            out.extend_from_slice(&input[..n * 2]);
            return;
        }
        // Frame k of the sequence `prev, input[0], input[1], ...`.
        let frame = |k: usize| -> [f32; 2] {
            if k == 0 {
                self.prev
            } else {
                [input[2 * (k - 1)], input[2 * (k - 1) + 1]]
            }
        };
        let mut pos = self.pos;
        while pos < n as f64 {
            let i = pos as usize;
            let frac = (pos - i as f64) as f32;
            let (a, b) = (frame(i), frame(i + 1));
            out.push(a[0] + (b[0] - a[0]) * frac);
            out.push(a[1] + (b[1] - a[1]) * frac);
            pos += self.step;
        }
        self.pos = pos - n as f64;
        self.prev = [input[2 * (n - 1)], input[2 * (n - 1) + 1]];
    }
}

/// A source's buffered, mix-ready samples (interleaved stereo at 48 kHz).
#[derive(Debug, Clone, PartialEq)]
pub struct Fifo {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl Fifo {
    /// A buffer of `capacity` samples (rounded down to whole stereo frames).
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: VecDeque::new(),
            capacity: capacity & !1,
        }
    }

    /// A buffer holding [`MAX_BACKLOG_MS`] of the mixed stream.
    pub fn for_mix() -> Self {
        Self::new(MIX_SAMPLE_RATE as usize * MIX_CHANNELS as usize * MAX_BACKLOG_MS / 1000)
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Append `samples` (whole frames only); when over capacity, the oldest samples go.
    pub fn push(&mut self, samples: &[f32]) {
        let samples = &samples[..samples.len() & !1];
        let newest = &samples[samples.len().saturating_sub(self.capacity)..];
        let overflow = (self.samples.len() + newest.len()).saturating_sub(self.capacity);
        self.samples.drain(..overflow);
        self.samples.extend(newest);
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// Add up to `out.len()` buffered samples onto `out`, consuming them.
    pub fn add_into(&mut self, out: &mut [f32]) {
        let n = out.len().min(self.samples.len());
        for (o, s) in out.iter_mut().zip(self.samples.drain(..n)) {
            *o += s;
        }
    }
}

/// Decodes one device's packets into a [`Fifo`]: float, stereo (mono doubled, extra
/// channels dropped), 48 kHz.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceConverter {
    format: StreamFormat,
    resampler: StereoResampler,
    stereo: Vec<f32>,
    resampled: Vec<f32>,
}

impl SourceConverter {
    pub fn new(format: StreamFormat) -> Self {
        Self {
            format,
            resampler: StereoResampler::new(format.sample_rate, MIX_SAMPLE_RATE),
            stereo: Vec::new(),
            resampled: Vec::new(),
        }
    }

    pub fn format(&self) -> StreamFormat {
        self.format
    }

    /// Convert a packet of whole frames in the source format (a trailing partial frame is
    /// ignored) and buffer it.
    pub fn push(&mut self, bytes: &[u8], fifo: &mut Fifo) {
        let kind = self.format.kind;
        let size = kind.bytes();
        let stereo_source = self.format.channels >= 2;
        self.stereo.clear();
        for frame in bytes.chunks_exact(self.format.block_align()) {
            let left = kind.decode(frame);
            let right = if stereo_source {
                kind.decode(&frame[size..])
            } else {
                left
            };
            self.stereo.push(left);
            self.stereo.push(right);
        }
        self.flush(fifo);
    }

    /// Buffer `frames` frames of silence (a packet the device flagged silent).
    pub fn push_silence(&mut self, frames: usize, fifo: &mut Fifo) {
        self.stereo.clear();
        self.stereo.resize(frames * 2, 0.0);
        self.flush(fifo);
    }

    fn flush(&mut self, fifo: &mut Fifo) {
        self.resampled.clear();
        self.resampler.process(&self.stereo, &mut self.resampled);
        fifo.push(&self.resampled);
    }
}

/// Sum every source into `out` (silence where a source has run dry), clamped to `[-1, 1]`.
pub fn mix_chunk(fifos: &mut [Fifo], out: &mut [f32]) {
    out.fill(0.0);
    for fifo in fifos.iter_mut() {
        fifo.add_into(out);
    }
    for s in out.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
}

/// `samples` as little-endian bytes (ffmpeg's `f32le`), replacing the contents of `out`.
pub fn to_f32le(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 4);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain_all(fifo: &mut Fifo) -> Vec<f32> {
        let mut out = vec![0.0; fifo.len()];
        fifo.add_into(&mut out);
        out
    }

    #[test]
    fn parses_supported_wave_formats_only() {
        let f = StreamFormat::from_wave(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 32);
        assert_eq!(f.map(|f| f.kind), Some(SampleKind::Float32));
        assert_eq!(
            StreamFormat::from_wave(WAVE_FORMAT_PCM, 1, 44_100, 16).map(|f| f.block_align()),
            Some(2)
        );
        assert_eq!(
            StreamFormat::from_wave(WAVE_FORMAT_PCM, 6, 48_000, 24).map(|f| f.block_align()),
            Some(18)
        );
        assert_eq!(StreamFormat::from_wave(WAVE_FORMAT_PCM, 2, 48_000, 8), None);
        assert_eq!(
            StreamFormat::from_wave(WAVE_FORMAT_IEEE_FLOAT, 2, 48_000, 64),
            None
        );
        assert_eq!(
            StreamFormat::from_wave(WAVE_FORMAT_PCM, 0, 48_000, 16),
            None
        );
        assert_eq!(StreamFormat::from_wave(0xFFFE, 2, 48_000, 32), None);
    }

    #[test]
    fn decodes_each_sample_kind_to_unit_range() {
        assert_eq!(SampleKind::Int16.decode(&i16::MIN.to_le_bytes()), -1.0);
        assert_eq!(SampleKind::Int16.decode(&16_384i16.to_le_bytes()), 0.5);
        assert_eq!(SampleKind::Int24.decode(&[0x00, 0x00, 0x80]), -1.0);
        assert_eq!(SampleKind::Int24.decode(&[0x00, 0x00, 0x40]), 0.5);
        assert_eq!(SampleKind::Int32.decode(&(1i32 << 30).to_le_bytes()), 0.5);
        assert_eq!(SampleKind::Float32.decode(&0.25f32.to_le_bytes()), 0.25);
    }

    #[test]
    fn mono_is_doubled_and_surround_keeps_front_pair() {
        let mut fifo = Fifo::for_mix();
        let mono = StreamFormat::from_wave(WAVE_FORMAT_PCM, 1, 48_000, 16);
        let mut conv = SourceConverter::new(mono.unwrap_or(StreamFormat::mix()));
        let bytes: Vec<u8> = [16_384i16, -16_384]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        conv.push(&bytes, &mut fifo);
        assert_eq!(drain_all(&mut fifo), vec![0.5, 0.5, -0.5, -0.5]);

        let quad = StreamFormat::from_wave(WAVE_FORMAT_IEEE_FLOAT, 4, 48_000, 32);
        let mut conv = SourceConverter::new(quad.unwrap_or(StreamFormat::mix()));
        let bytes: Vec<u8> = [0.1f32, 0.2, 0.3, 0.4]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        conv.push(&bytes, &mut fifo);
        assert_eq!(drain_all(&mut fifo), vec![0.1, 0.2]);
    }

    #[test]
    fn partial_trailing_frame_is_ignored() {
        let mut fifo = Fifo::for_mix();
        let mut conv = SourceConverter::new(StreamFormat::mix());
        let mut bytes: Vec<u8> = [0.5f32, -0.5]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        bytes.extend_from_slice(&[1, 2, 3]);
        conv.push(&bytes, &mut fifo);
        assert_eq!(drain_all(&mut fifo), vec![0.5, -0.5]);
    }

    #[test]
    fn silence_packets_become_zeros() {
        let mut fifo = Fifo::for_mix();
        let mut conv = SourceConverter::new(StreamFormat::mix());
        conv.push_silence(3, &mut fifo);
        assert_eq!(drain_all(&mut fifo), vec![0.0; 6]);
    }

    #[test]
    fn same_rate_resampling_passes_through() {
        let mut r = StereoResampler::new(48_000, 48_000);
        assert!(r.is_passthrough());
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3, 0.4, 0.5], &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn upsampling_interpolates_and_continues_across_calls() {
        let mut r = StereoResampler::new(24_000, 48_000);
        let mut out = Vec::new();
        r.process(&[1.0, -1.0, 3.0, -3.0], &mut out);
        assert_eq!(out, vec![0.0, 0.0, 0.5, -0.5, 1.0, -1.0, 2.0, -2.0]);
        out.clear();
        r.process(&[5.0, -5.0], &mut out);
        assert_eq!(out, vec![3.0, -3.0, 4.0, -4.0]);
    }

    #[test]
    fn resampled_length_tracks_the_rate_ratio_over_many_packets() {
        let mut r = StereoResampler::new(44_100, 48_000);
        let packet = vec![0.0f32; 441 * 2];
        let mut out = Vec::new();
        for _ in 0..100 {
            r.process(&packet, &mut out);
        }
        // 44 100 input frames make one second at 48 kHz, give or take a frame.
        let frames = out.len() / 2;
        assert!((47_999..=48_001).contains(&frames), "{frames}");
    }

    #[test]
    fn fifo_keeps_whole_frames_and_drops_the_oldest_when_full() {
        let mut fifo = Fifo::new(7);
        fifo.push(&[1.0, 2.0, 3.0]);
        assert_eq!(fifo.len(), 2);
        fifo.push(&[4.0, 5.0, 6.0, 7.0]);
        assert_eq!(drain_all(&mut fifo), vec![1.0, 2.0, 4.0, 5.0, 6.0, 7.0]);

        fifo.push(&[1.0, 2.0, 3.0, 4.0]);
        fifo.push(&[5.0, 6.0, 7.0, 8.0]);
        assert_eq!(drain_all(&mut fifo), vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);

        // A push larger than the whole buffer keeps its own newest frames.
        fifo.push(&[0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(drain_all(&mut fifo), vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert!(fifo.is_empty());
    }

    #[test]
    fn mix_fifo_holds_the_maximum_backlog() {
        let mut fifo = Fifo::for_mix();
        fifo.push(&vec![0.5; CHUNK_SAMPLES * 20]);
        assert_eq!(fifo.len(), 48_000 * 2 / 5);
    }

    #[test]
    fn mixing_sums_sources_pads_with_silence_and_clamps() {
        let mut a = Fifo::for_mix();
        a.push(&[0.25, 0.25, 0.75, 0.75]);
        let mut b = Fifo::for_mix();
        b.push(&[0.5, -0.5]);
        let mut fifos = [a, b];
        let mut out = [9.0f32; 6];
        mix_chunk(&mut fifos, &mut out);
        assert_eq!(out, [0.75, -0.25, 0.75, 0.75, 0.0, 0.0]);

        fifos[0].push(&[0.75, -0.75]);
        fifos[1].push(&[0.5, -0.5]);
        let mut out = [0.0f32; 2];
        mix_chunk(&mut fifos, &mut out);
        assert_eq!(out, [1.0, -1.0]);
    }

    #[test]
    fn chunk_is_twenty_milliseconds_of_stereo() {
        assert_eq!(CHUNK_FRAMES, 960);
        assert_eq!(CHUNK_SAMPLES, 1_920);
        assert_eq!(
            CHUNK_INTERVAL.as_secs_f64() * MIX_SAMPLE_RATE as f64,
            CHUNK_FRAMES as f64
        );
    }

    #[test]
    fn pcm_bytes_are_little_endian_floats() {
        let mut bytes = vec![7u8];
        to_f32le(&[1.0, -2.0], &mut bytes);
        assert_eq!(bytes.len(), 8);
        assert_eq!(&bytes[..4], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[4..], &(-2.0f32).to_le_bytes());
    }
}
