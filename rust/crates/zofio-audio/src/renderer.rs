use std::collections::VecDeque;

use crate::resampler::Resampler;
use crate::stretcher::Stretcher;
use crate::{CHANNELS, OpenError, Reader};

const BLOCK_FRAMES: usize = 1024;

/// Called when a track ends, with the reason if it broke off early. Returns the following
/// track and how many places further in the queue it is.
pub type NextTrack<'a> = &'a mut dyn FnMut(Option<OpenError>) -> Option<(usize, Reader)>;

/// Says what is heard from a given output frame onwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimePoint {
    /// Output frame, counted from the start of this [`Renderer::render`] call.
    pub frame: usize,
    /// How many tracks to move forward in the queue when this frame is heard.
    pub steps: usize,
    /// Position in that track.
    pub secs: f64,
    /// Seconds of the track per second of output.
    pub speed: f64,
}

/// Turns tracks into one continuous stream at the sound device's rate.
///
/// Tracks with the same sample rate pass through the same resampler, so there is no seam
/// where one ends and the next begins.
pub struct Renderer {
    rate: u32,
    reader: Reader,
    resampler: Option<Resampler>,
    stretcher: Option<Stretcher>,
    speed: f64,
    /// Audio at the output rate, before stretching.
    input: Vec<f32>,
    /// Stream frame (at the output rate) of the first and past-the-last frame in `input`.
    input_start: u64,
    input_end: u64,
    /// Stream frame where the current resampler started.
    resampler_start: u64,
    /// The current track, then any that start later in `input`.
    starts: VecDeque<TrackStart>,
    decoded: Vec<f32>,
    finished: bool,
}

struct TrackStart {
    /// Stream frame where the track begins.
    frame: u64,
    steps: usize,
    secs: f64,
}

impl Renderer {
    /// Starts with `reader`, which has already been moved to `secs`.
    pub fn new(
        rate: u32,
        reader: impl Into<Reader>,
        secs: f64,
        speed: f64,
        pitch: f64,
    ) -> Result<Self, OpenError> {
        let mut renderer = Self {
            rate,
            resampler: None,
            stretcher: Self::needs_stretcher(speed, pitch)
                .then(|| Stretcher::new(rate, speed, pitch)),
            speed,
            input: Vec::new(),
            input_start: 0,
            input_end: 0,
            resampler_start: 0,
            starts: VecDeque::from([TrackStart {
                frame: 0,
                steps: 0,
                secs,
            }]),
            decoded: Vec::new(),
            finished: false,
            reader: reader.into(),
        };
        renderer.start_resampler()?;
        Ok(renderer)
    }

    pub fn needs_stretcher(speed: f64, pitch: f64) -> bool {
        speed != 1.0 || pitch != 1.0
    }

    /// Changes speed and pitch without a break. Returns `false` if this renderer was not
    /// made for that, in which case a new one is needed.
    pub fn set_effects(&mut self, speed: f64, pitch: f64) -> bool {
        match &mut self.stretcher {
            Some(stretcher) if Self::needs_stretcher(speed, pitch) => {
                stretcher.set(speed, pitch);
                self.speed = speed;
                true
            }
            None => !Self::needs_stretcher(speed, pitch),
            Some(_) => false,
        }
    }

    /// Appends the next block to `out`, or nothing once everything has been played.
    pub fn render(&mut self, out: &mut Vec<f32>, next: NextTrack) -> Vec<TimePoint> {
        if self.stretcher.is_some() {
            self.render_stretched(out, next)
        } else {
            self.render_plain(out, next)
        }
    }

    fn render_plain(&mut self, out: &mut Vec<f32>, next: NextTrack) -> Vec<TimePoint> {
        self.fill_input(BLOCK_FRAMES, next);
        let frames = BLOCK_FRAMES.min((self.input_end - self.input_start) as usize);
        if frames == 0 {
            return Vec::new();
        }
        let from = self.input_start as f64;
        out.extend(self.input.drain(..frames * CHANNELS));
        self.input_start += frames as u64;
        self.time_points(from, frames, 1.0)
    }

    fn render_stretched(&mut self, out: &mut Vec<f32>, next: NextTrack) -> Vec<TimePoint> {
        loop {
            let Some(wanted) = self
                .stretcher
                .as_ref()
                .map(|stretcher| stretcher.input_frames(BLOCK_FRAMES))
            else {
                return Vec::new();
            };
            self.fill_input(wanted, next);
            let Some(stretcher) = &mut self.stretcher else {
                return Vec::new();
            };
            let from = self.input_start as f64 - stretcher.delay();
            if self.finished && from >= self.input_end as f64 {
                return Vec::new();
            }
            // Past the end, silence pushes out what is still inside the stretcher.
            let end = self.input_start + wanted as u64;
            let mut input: Vec<f32> = self
                .input
                .drain(..(wanted * CHANNELS).min(self.input.len()))
                .collect();
            input.resize(wanted * CHANNELS, 0.0);
            self.input_start = end;

            let mut block = vec![0.0; BLOCK_FRAMES * CHANNELS];
            stretcher.process(&input, &mut block);

            let to_output = |stream_frame: f64| {
                ((stream_frame - from) / self.speed)
                    .round()
                    .clamp(0.0, BLOCK_FRAMES as f64) as usize
            };
            // Drop the stretcher's delay at the start and its excess at the end.
            let first = to_output(0.0);
            let last = if self.finished {
                to_output(self.input_end as f64)
            } else {
                BLOCK_FRAMES
            };
            if first >= last {
                continue;
            }
            out.extend_from_slice(&block[first * CHANNELS..last * CHANNELS]);
            let from = from + first as f64 * self.speed;
            return self.time_points(from, last - first, self.speed);
        }
    }

    /// Describes `frames` output frames that begin at stream frame `from`.
    fn time_points(&mut self, from: f64, frames: usize, speed: f64) -> Vec<TimePoint> {
        let mut points: Vec<TimePoint> = Vec::new();
        let mut steps = 0;
        loop {
            let Some(start) = self.starts.front_mut() else {
                return points;
            };
            steps += std::mem::take(&mut start.steps);
            let offset = ((start.frame as f64 - from) / speed).ceil().max(0.0);
            let point = TimePoint {
                frame: offset as usize,
                steps,
                secs: start.secs
                    + (from + offset * speed - start.frame as f64) / f64::from(self.rate),
                speed,
            };
            let begins_in_block = self
                .starts
                .get(1)
                .is_some_and(|next| (next.frame as f64) < from + frames as f64 * speed);
            // Skip tracks that end before the block, but still count them.
            let replaced = begins_in_block
                && self
                    .starts
                    .get(1)
                    .is_some_and(|next| next.frame as f64 <= from + offset * speed);
            if !replaced {
                points.push(point);
                steps = 0;
            }
            if !begins_in_block {
                return points;
            }
            self.starts.pop_front();
        }
    }

    /// Decodes until `input` has `frames` frames or there is nothing left.
    fn fill_input(&mut self, frames: usize, next: NextTrack) {
        while !self.finished && ((self.input_end - self.input_start) as usize) < frames {
            self.decoded.clear();
            let (more, error) = match self.reader.read(&mut self.decoded) {
                Ok(more) => (more, None),
                Err(error) => (false, Some(error)),
            };
            if more {
                match &mut self.resampler {
                    Some(resampler) => resampler.push(&self.decoded, &mut self.input),
                    None => self.input.extend_from_slice(&self.decoded),
                }
                self.update_end();
            } else {
                self.finish_track(error, next);
            }
        }
    }

    fn finish_track(&mut self, error: Option<OpenError>, next: NextTrack) {
        let following = next(error);
        let same_rate = following
            .as_ref()
            .is_some_and(|(_, reader)| reader.sample_rate() == self.reader.sample_rate());
        if !same_rate && let Some(resampler) = &mut self.resampler {
            resampler.finish(&mut self.input);
            self.update_end();
        }
        let Some((steps, reader)) = following else {
            self.finished = true;
            return;
        };
        let frame = match &self.resampler {
            Some(resampler) => self.resampler_start + resampler.output_position(),
            None => self.input_end,
        };
        self.reader = reader;
        self.starts.push_back(TrackStart {
            frame,
            steps,
            secs: 0.0,
        });
        if !same_rate && self.start_resampler().is_err() {
            self.finished = true;
        }
    }

    fn start_resampler(&mut self) -> Result<(), OpenError> {
        let from = self.reader.sample_rate();
        self.resampler_start = self.input_end;
        self.resampler = if from == self.rate {
            None
        } else {
            Some(Resampler::new(from, self.rate).map_err(OpenError::Unsupported)?)
        };
        Ok(())
    }

    fn update_end(&mut self) {
        self.input_end = self.input_start + (self.input.len() / CHANNELS) as u64;
    }
}
