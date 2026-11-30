//! A bounded audio sample queue and mixer boundary.
//!
//! The real CoreAudio callback will call [`AudioMixer::render`] without allocating or locking.
//! For now the queue is a deterministic reference; a lock-free ring can replace it behind the
//! same small interface.

use std::collections::VecDeque;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    EmptyOutput,
    Full,
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOutput => f.write_str("audio output buffer is empty"),
            Self::Full => f.write_str("audio queue is full"),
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
}
