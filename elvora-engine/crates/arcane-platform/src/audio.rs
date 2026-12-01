//! A bounded audio sample queue and mixer boundary.
//!
//! The real CoreAudio callback will call [`AudioMixer::render`] without allocating or locking.
//! For now the queue is a deterministic reference; a lock-free ring can replace it behind the
//! same small interface.

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    EmptyOutput,
    Full,
    Io(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOutput => f.write_str("audio output buffer is empty"),
            Self::Full => f.write_str("audio queue is full"),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for AudioError {}

pub trait AudioSink {
    fn submit(&mut self, samples: &[f32]) -> Result<(), AudioError>;
}

#[derive(Debug)]
pub struct AudioMixer {
    channels: u16,
    capacity: usize,
    queued: VecDeque<f32>,
    dropped: u64,
}

impl AudioMixer {
    pub fn new(channels: u16, capacity: usize) -> Self {
        Self {
            channels,
            capacity: capacity.max(1),
            queued: VecDeque::with_capacity(capacity.max(1)),
            dropped: 0,
        }
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn queued_samples(&self) -> usize {
        self.queued.len()
    }

    pub fn dropped_samples(&self) -> u64 {
        self.dropped
    }

    /// Pushes interleaved samples. If the bounded queue is full, the oldest samples are
    /// discarded and counted rather than allowing the producer to grow without limit.
    pub fn push(&mut self, samples: &[f32]) {
        for sample in samples {
            if self.queued.len() == self.capacity {
                self.queued.pop_front();
                self.dropped += 1;
            }
            self.queued.push_back(*sample);
        }
    }

    /// Fills `output` with queued samples, silence when the queue is short.
    pub fn render(&mut self, output: &mut [f32]) {
        for sample in output {
            *sample = self.queued.pop_front().unwrap_or(0.0);
        }
    }
}

#[derive(Default)]
pub struct NullSink;

impl AudioSink for NullSink {
    fn submit(&mut self, _samples: &[f32]) -> Result<(), AudioError> {
        Ok(())
    }
}

/// A file-backed audio backend: 16-bit PCM in a canonical RIFF/WAVE container.
///
/// This is a real sink, not a placeholder: a title's mixed output can be captured and inspected
/// without a sound device, which is what makes the audio path testable on a headless machine.
/// Sample conversion is clipped to the signed 16-bit range.
pub struct WavSink {
    file: File,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
}

impl WavSink {
    pub fn create(
        path: impl AsRef<Path>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Self, AudioError> {
        let mut file = File::create(path).map_err(io_error)?;
        let header = wav_header(sample_rate, channels, 0);
        file.write_all(&header).map_err(io_error)?;
        Ok(Self {
            file,
            sample_rate,
            channels,
            data_bytes: 0,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Bytes of sample data written so far.
    pub fn data_bytes(&self) -> u32 {
        self.data_bytes
    }

    /// Patches the RIFF and data sizes and closes the file.
    pub fn finish(mut self) -> Result<(), AudioError> {
        let riff = 36_u32.saturating_add(self.data_bytes);
        self.file
            .seek(SeekFrom::Start(4))
            .and_then(|_| self.file.write_all(&riff.to_le_bytes()))
            .and_then(|_| self.file.seek(SeekFrom::Start(40)))
            .and_then(|_| self.file.write_all(&self.data_bytes.to_le_bytes()))
            .and_then(|_| self.file.flush())
            .map_err(io_error)
    }
}

impl AudioSink for WavSink {
    fn submit(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.file.write_all(&bytes).map_err(io_error)?;
        self.data_bytes = self
            .data_bytes
            .saturating_add(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        Ok(())
    }
}

fn wav_header(sample_rate: u32, channels: u16, data_bytes: u32) -> Vec<u8> {
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate.saturating_mul(u32::from(block_align));
    let mut header = Vec::with_capacity(44);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&36_u32.saturating_add(data_bytes).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16_u32.to_le_bytes());
    header.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    header.extend_from_slice(&channels.to_le_bytes());
    header.extend_from_slice(&sample_rate.to_le_bytes());
    header.extend_from_slice(&byte_rate.to_le_bytes());
    header.extend_from_slice(&block_align.to_le_bytes());
    header.extend_from_slice(&16_u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_bytes.to_le_bytes());
    header
}

fn io_error(error: std::io::Error) -> AudioError {
    AudioError::Io(error.to_string())
}

/// A linear-interpolation sample-rate converter.
///
/// Console audio is 48 kHz; the host may run at 44.1 kHz. Linear interpolation is not
/// audiophile quality, but it is deterministic, allocation-bounded per call and testable.
pub struct Resampler {
    step: f64,
    position: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = if to == 0 {
            1.0
        } else {
            f64::from(from) / f64::from(to)
        };
        Self {
            step,
            position: 0.0,
            last: 0.0,
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if (self.step - 1.0).abs() < 1e-9 {
            return input.to_vec();
        }
        let last_index = input.len() - 1;
        let mut output = Vec::with_capacity(((input.len() as f64) / self.step) as usize + 1);
        let mut cursor = self.position;
        while cursor < input.len() as f64 {
            let index = cursor.floor() as isize;
            let fraction = cursor - index as f64;
            let a = if index < 0 {
                self.last
            } else {
                input[index as usize]
            };
            let b = if index + 1 < 0 {
                self.last
            } else if (index + 1) as usize > last_index {
                input[last_index]
            } else {
                input[(index + 1) as usize]
            };
            output.push(a + (b - a) * fraction as f32);
            cursor += self.step;
        }
        self.position = cursor - input.len() as f64;
        self.last = input[last_index];
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_queued_samples_then_silence() {
        let mut mixer = AudioMixer::new(2, 8);
        mixer.push(&[0.25, -0.25]);
        let mut output = [1.0; 4];
        mixer.render(&mut output);
        assert_eq!(output, [0.25, -0.25, 0.0, 0.0]);
    }

    #[test]
    fn bounds_the_queue_and_counts_drops() {
        let mut mixer = AudioMixer::new(1, 2);
        mixer.push(&[1.0, 2.0, 3.0]);
        assert_eq!(mixer.queued_samples(), 2);
        assert_eq!(mixer.dropped_samples(), 1);
        let mut output = [0.0; 2];
        mixer.render(&mut output);
        assert_eq!(output, [2.0, 3.0]);
    }

    #[test]
    fn writes_a_playable_wav_container() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "elvora-audio-{}-{stamp}.wav",
            std::process::id()
        ));
        let mut sink = WavSink::create(&path, 48_000, 2).expect("create");
        sink.submit(&[0.0, 0.5, -0.5, 2.0]).expect("submit");
        assert_eq!(sink.data_bytes(), 8);
        assert_eq!(sink.sample_rate(), 48_000);
        assert_eq!(sink.channels(), 2);
        sink.finish().expect("finish");

        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().unwrap()),
            8
        );
        // The last sample is clipped rather than wrapped.
        assert_eq!(i16::from_le_bytes([bytes[50], bytes[51]]), i16::MAX);
        std::fs::remove_file(path).expect("cleanup");
    }

    #[test]
    fn resamples_by_half_and_keeps_identity() {
        let mut same = Resampler::new(48_000, 48_000);
        assert_eq!(same.process(&[0.5, -0.5]), vec![0.5, -0.5]);

        let mut half = Resampler::new(48_000, 24_000);
        let output = half.process(&[0.0, 1.0, 0.0, 1.0]);
        assert_eq!(output.len(), 2);
        assert!(output[0].abs() < 1e-6);

        let mut double = Resampler::new(24_000, 48_000);
        assert!(double.process(&[0.0, 1.0]).len() >= 3);
    }
}
