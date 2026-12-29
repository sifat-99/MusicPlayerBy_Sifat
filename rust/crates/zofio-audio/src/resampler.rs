use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler as _};

use crate::CHANNELS;

const CHUNK_FRAMES: usize = 1024;

/// Converts a continuous stream of audio from one sample rate to another.
pub(crate) struct Resampler {
    fft: Fft<f32>,
    ratio: f64,
    pending: Vec<f32>,
    output: Vec<f32>,
    /// Frames at the start that are only filter delay.
    skip: usize,
    frames_in: u64,
    frames_out: u64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Result<Self, String> {
        let fft = Fft::new(
            from as usize,
            to as usize,
            CHUNK_FRAMES,
            CHANNELS,
            FixedSync::Input,
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            ratio: f64::from(to) / f64::from(from),
            pending: Vec::new(),
            output: vec![0.0; fft.output_frames_max() * CHANNELS],
            skip: fft.output_delay(),
            frames_in: 0,
            frames_out: 0,
            fft,
        })
    }

    /// Output frame that lines up with the end of the input so far.
    pub fn output_position(&self) -> u64 {
        (self.frames_in as f64 * self.ratio).round() as u64
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.frames_in += (input.len() / CHANNELS) as u64;
        self.pending.extend_from_slice(input);
        self.convert(out);
    }

    /// Outputs what is still inside the filter, ending exactly at [`Self::output_position`].
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let end = self.output_position();
        while self.frames_out < end {
            let chunk = self.fft.input_frames_next() * CHANNELS;
            self.pending.resize(chunk.max(self.pending.len()), 0.0);
            self.convert(out);
        }
        let extra = (self.frames_out - end) as usize * CHANNELS;
        out.truncate(out.len() - extra);
        self.frames_out = end;
    }

    fn convert(&mut self, out: &mut Vec<f32>) {
        let mut used = 0;
        loop {
            let frames = self.fft.input_frames_next();
            let Some(input) = self.pending.get(used..used + frames * CHANNELS) else {
                break;
            };
            let capacity = self.output.len() / CHANNELS;
            let result = InterleavedSlice::new(input, CHANNELS, frames)
                .ok()
                .zip(InterleavedSlice::new_mut(&mut self.output, CHANNELS, capacity).ok())
                .and_then(|(input, mut output)| {
                    self.fft.process_into_buffer(&input, &mut output, None).ok()
                });
            // Buffer sizes come from the resampler itself, so this cannot fail.
            let (_, written) = result.expect("resampler buffers have the right size");
            used += frames * CHANNELS;
            let skipped = self.skip.min(written);
            self.skip -= skipped;
            out.extend_from_slice(&self.output[skipped * CHANNELS..written * CHANNELS]);
            self.frames_out += (written - skipped) as u64;
        }
        self.pending.drain(..used);
    }
}
