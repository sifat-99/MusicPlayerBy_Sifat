use signalsmith_stretch::Stretch;

use crate::CHANNELS;

/// Changes speed and pitch independently of each other.
pub(crate) struct Stretcher {
    stretch: Stretch,
    speed: f64,
    /// Fraction of an input frame carried over between blocks.
    remainder: f64,
}

impl Stretcher {
    pub fn new(sample_rate: u32, speed: f64, pitch: f64) -> Self {
        let mut stretcher = Self {
            stretch: Stretch::preset_default(CHANNELS as u32, sample_rate),
            speed,
            remainder: 0.0,
        };
        stretcher.set(speed, pitch);
        stretcher
    }

    pub fn set(&mut self, speed: f64, pitch: f64) {
        self.speed = speed;
        self.stretch.set_transpose_factor(pitch as f32, None);
    }

    /// Input frames to pass to [`Self::process`] for the next `frames` output frames.
    pub fn input_frames(&self, frames: usize) -> usize {
        (frames as f64 * self.speed + self.remainder) as usize
    }

    /// How far the output lags behind the input, in input frames.
    pub fn delay(&self) -> f64 {
        self.stretch.input_latency() as f64 + self.stretch.output_latency() as f64 * self.speed
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let wanted = (output.len() / CHANNELS) as f64 * self.speed + self.remainder;
        self.remainder = wanted - (input.len() / CHANNELS) as f64;
        self.stretch.process(input, output);
    }
}
