use std::fs::File;
use std::io;
use std::path::Path;

use symphonia::core::audio::{AudioSpec, Channels, Position};
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};
use thiserror::Error as ThisError;

use crate::{CHANNELS, LiveReader, live, mp4, opus};

/// Decoders need a run-up after a seek before their output is exact.
const PRE_ROLL_SECS: f64 = 0.3;
/// Give up on a file after this many damaged packets in a row.
const MAX_BAD_PACKETS: u32 = 50;
/// Files with coarse time stamps can be off by up to this many frames.
const MAX_ROUNDING: u64 = 64;

#[derive(Debug, ThisError)]
pub enum OpenError {
    #[error("the file could not be opened: {0}")]
    File(#[from] io::Error),
    #[error("this file is damaged or its format is not supported: {0}")]
    Unsupported(String),
    #[error("the station cannot be heard: {0}")]
    Station(String),
}

impl From<Error> for OpenError {
    fn from(error: Error) -> Self {
        match error {
            Error::IoError(error) if error.kind() != io::ErrorKind::UnexpectedEof => {
                Self::File(error)
            }
            error => Self::Unsupported(error.to_string()),
        }
    }
}

/// Something to listen to.
pub enum Reader {
    File(Box<TrackReader>),
    Station(LiveReader),
}

impl From<TrackReader> for Reader {
    fn from(reader: TrackReader) -> Self {
        Self::File(Box::new(reader))
    }
}

impl From<LiveReader> for Reader {
    fn from(reader: LiveReader) -> Self {
        Self::Station(reader)
    }
}

impl Reader {
    pub fn sample_rate(&self) -> u32 {
        match self {
            Self::File(reader) => reader.sample_rate(),
            Self::Station(_) => live::RATE,
        }
    }

    /// Appends the next piece of audio to `out`. Returns `false` at the end.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, OpenError> {
        match self {
            Self::File(reader) => reader.read(out),
            Self::Station(reader) => reader.read(out),
        }
    }
}

/// Decodes one audio file to interleaved stereo, without encoder padding.
pub struct TrackReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: TimeBase,
    sample_rate: u32,
    /// Audible part of the decoded audio, in decoder frames.
    start: i64,
    end: Option<i64>,
    duration: Option<u64>,
    /// Decoder frame number of the next frame. Unknown until a packet is read.
    next_frame: Option<i64>,
    /// Frames before this one are dropped.
    wanted: i64,
    /// Set by seeking past the end, until the next seek.
    past_end: bool,
    decoded: Vec<f32>,
}

impl TrackReader {
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        Self::decode(Box::new(File::open(path)?), &hint, Some(path))
    }

    /// `file` is where the sound comes from, if it is a file.
    pub(crate) fn decode(
        source: Box<dyn MediaSource>,
        hint: &Hint,
        file: Option<&Path>,
    ) -> Result<Self, OpenError> {
        let stream = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
        let format = symphonia::default::get_probe().probe(
            hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )?;
        let unsupported = |what: &str| OpenError::Unsupported(what.to_owned());
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| unsupported("it has no audio"))?;
        let parameters = track
            .codec_params
            .as_ref()
            .and_then(|parameters| parameters.audio())
            .ok_or_else(|| unsupported("unknown audio format"))?;
        let decoder =
            opus::codecs().make_audio_decoder(parameters, &AudioDecoderOptions::default())?;
        let sample_rate = parameters
            .sample_rate
            .filter(|&rate| rate > 0)
            .ok_or_else(|| unsupported("unknown sample rate"))?;
        let time_base = track
            .time_base
            .or_else(|| TimeBase::try_new(1, sample_rate))
            .ok_or_else(|| unsupported("unknown time base"))?;

        let range = match file {
            Some(path) => mp4::audible_range(&mut File::open(path)?, sample_rate).unwrap_or(None),
            None => None,
        };
        // Ogg's time stamps count the start-up sound of Opus, but not that of Vorbis.
        let start_up = track
            .delay
            .filter(|_| parameters.codec == CODEC_ID_OPUS)
            .unwrap_or(0);
        let start = range.map_or(i64::from(start_up), |range| range.start as i64);
        let length = range.and_then(|range| range.length);
        let duration = length.or_else(|| {
            let frames = track.num_frames?;
            Some(frames.saturating_sub(start as u64))
        });
        Ok(Self {
            track_id: track.id,
            time_base,
            sample_rate,
            start,
            end: length.map(|length| start.saturating_add(length as i64)),
            duration,
            next_frame: None,
            wanted: start,
            past_end: false,
            decoded: Vec::new(),
            format,
            decoder,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Length in seconds, if the file says.
    pub fn duration_secs(&self) -> Option<f64> {
        self.duration
            .map(|frames| frames as f64 / f64::from(self.sample_rate))
    }

    /// Continues from exactly `secs`. Seeking past the end leaves nothing to read.
    pub fn seek(&mut self, secs: f64) -> Result<(), OpenError> {
        let frame = (secs.max(0.0) * f64::from(self.sample_rate)).round() as i64;
        self.wanted = self.start.saturating_add(frame);
        self.past_end = self.duration.is_some_and(|length| frame as u64 >= length);
        if self.past_end {
            return Ok(());
        }
        let from = self.wanted as f64 / f64::from(self.sample_rate) - PRE_ROLL_SECS;
        let time = Time::try_from_secs_f64(from.max(0.0)).unwrap_or_default();
        self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(self.track_id),
            },
        )?;
        self.decoder.reset();
        self.next_frame = None;
        Ok(())
    }

    /// Appends the next piece of audio to `out`. Returns `false` at the end of the track.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, OpenError> {
        if self.past_end {
            return Ok(false);
        }
        let mut bad_packets = 0;
        loop {
            if let (Some(next), Some(end)) = (self.next_frame, self.end)
                && next >= end
            {
                return Ok(false);
            }
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) if packet.track_id == self.track_id => packet,
                Ok(Some(_)) => continue,
                Ok(None) | Err(Error::ResetRequired) => return Ok(false),
                // Files that were cut short still play up to that point.
                Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(error) => return Err(error.into()),
            };
            let audio = match self.decoder.decode(&packet) {
                Ok(audio) => audio,
                Err(Error::DecodeError(_) | Error::IoError(_)) if bad_packets < MAX_BAD_PACKETS => {
                    bad_packets += 1;
                    // The next packet carries its own time, so the position stays right.
                    self.next_frame = None;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let time = self.time_base.calc_time_saturating(packet.pts);
            let stated = ((time.as_secs_f64() * f64::from(self.sample_rate)).round() as i64)
                .saturating_add(packet.trim_start.get() as i64);
            // Decoders output less than a full packet after a seek, so trust the packet's
            // time. Small differences are only rounding in the file.
            let first = self
                .next_frame
                .filter(|next| next.abs_diff(stated) <= MAX_ROUNDING)
                .unwrap_or(stated);
            let frames = audio.frames() as i64;
            let last = first.saturating_add(frames);
            self.next_frame = Some(last);

            let from = (self.wanted - first).clamp(0, frames) as usize;
            let to = (self.end.unwrap_or(i64::MAX).min(last) - first).clamp(0, frames) as usize;
            if from >= to {
                continue;
            }
            audio.copy_to_vec_interleaved(&mut self.decoded);
            append_stereo(&self.decoded, audio.spec(), from..to, out);
            return Ok(true);
        }
    }
}

fn append_stereo(
    samples: &[f32],
    spec: &AudioSpec,
    frames: std::ops::Range<usize>,
    out: &mut Vec<f32>,
) {
    let channels = spec.channels().count().max(1);
    let samples = &samples[frames.start * channels..frames.end * channels];
    match channels {
        1 => out.extend(samples.iter().flat_map(|&sample| [sample; CHANNELS])),
        2 => out.extend_from_slice(samples),
        _ => {
            let gains = downmix_gains(spec.channels(), channels);
            out.extend(samples.chunks_exact(channels).flat_map(|frame| {
                let mut mixed = [0.0; CHANNELS];
                for (sample, gain) in frame.iter().zip(&gains) {
                    mixed[0] += sample * gain[0];
                    mixed[1] += sample * gain[1];
                }
                mixed
            }));
        }
    }
}

/// How much of each surround channel goes to the left and right, scaled to avoid clipping.
fn downmix_gains(channels: &Channels, count: usize) -> Vec<[f32; CHANNELS]> {
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let left = Position::FRONT_LEFT | Position::FRONT_LEFT_CENTER;
    let right = Position::FRONT_RIGHT | Position::FRONT_RIGHT_CENTER;
    let mut gains: Vec<[f32; CHANNELS]> = match channels {
        Channels::Positioned(positions) => positions
            .iter()
            .map(|position| {
                if left.contains(position) {
                    [1.0, 0.0]
                } else if right.contains(position) {
                    [0.0, 1.0]
                } else if (Position::REAR_LEFT | Position::SIDE_LEFT).contains(position) {
                    [SIDE, 0.0]
                } else if (Position::REAR_RIGHT | Position::SIDE_RIGHT).contains(position) {
                    [0.0, SIDE]
                } else if position == Position::LFE1 {
                    [0.0, 0.0]
                } else {
                    [SIDE, SIDE]
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    gains.resize(count, [SIDE, SIDE]);
    for side in 0..CHANNELS {
        let total: f32 = gains.iter().map(|gain| gain[side]).sum();
        if total > 1.0 {
            gains.iter_mut().for_each(|gain| gain[side] /= total);
        }
    }
    gains
}
