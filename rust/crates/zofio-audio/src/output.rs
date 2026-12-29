//! The link between the engine and a sound device.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::CHANNELS;

/// About a third of a second at 48 kHz.
const BUFFER_FRAMES: usize = 16 * 1024;
/// Change in volume per frame: full scale in 256 frames, or about 5 ms.
const FADE_STEP: f32 = 1.0 / 256.0;

/// An open sound device that is pulling audio from a [`Feed`].
pub trait OutputDevice {
    fn sample_rate(&self) -> u32;
    /// Lets the hardware rest while nothing is playing.
    fn set_active(&mut self, active: bool);
    /// Whether the device has stopped working and must be reopened.
    fn has_failed(&self) -> bool;
}

struct Shared {
    playing: AtomicBool,
    /// Volume as `f32` bits.
    volume: AtomicU32,
    /// Frames taken out of the buffer so far.
    consumed: AtomicU64,
    /// Frames before this one must not be heard any more.
    discard_until: AtomicU64,
}

/// The engine's end of the buffer.
pub(crate) struct Sink {
    producer: Producer<f32>,
    shared: Arc<Shared>,
    written: u64,
}

/// The device's end of the buffer. It never blocks or allocates.
pub struct Feed {
    consumer: Consumer<f32>,
    shared: Arc<Shared>,
    gain: f32,
}

pub(crate) fn channel(volume: f32) -> (Sink, Feed) {
    let (producer, consumer) = RingBuffer::new(BUFFER_FRAMES * CHANNELS);
    let shared = Arc::new(Shared {
        playing: AtomicBool::new(false),
        volume: AtomicU32::new(volume.to_bits()),
        consumed: AtomicU64::new(0),
        discard_until: AtomicU64::new(0),
    });
    let sink = Sink {
        producer,
        shared: Arc::clone(&shared),
        written: 0,
    };
    let feed = Feed {
        consumer,
        shared,
        gain: 0.0,
    };
    (sink, feed)
}

impl Sink {
    pub fn free_frames(&self) -> usize {
        self.producer.slots() / CHANNELS
    }

    /// Total frames written. The next frame written gets this number.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// The caller must have checked [`Self::free_frames`].
    pub fn write(&mut self, samples: &[f32]) {
        let (written, _) = self.producer.push_partial_slice(samples);
        self.written += (written.len() / CHANNELS) as u64;
    }

    /// Number of the frame being heard.
    pub fn heard(&self) -> u64 {
        let discarded = self.shared.discard_until.load(Ordering::Acquire);
        self.shared.consumed.load(Ordering::Acquire).max(discarded)
    }

    /// Throws away everything written but not heard yet.
    pub fn discard(&self) {
        self.shared
            .discard_until
            .store(self.written, Ordering::Release);
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Ordering::Release);
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.to_bits(), Ordering::Release);
    }
}

impl Feed {
    /// Frames ready to be played.
    pub fn available_frames(&self) -> usize {
        self.consumer.slots() / CHANNELS
    }

    /// Fills `out` with interleaved stereo, or silence if there is nothing to play.
    ///
    /// Volume changes, pauses and jumps are faded so that they do not click.
    pub fn fill(&mut self, out: &mut [f32]) {
        let playing = self.shared.playing.load(Ordering::Acquire);
        let volume = f32::from_bits(self.shared.volume.load(Ordering::Acquire));
        let discard_until = self.shared.discard_until.load(Ordering::Acquire);
        let mut consumed = self.shared.consumed.load(Ordering::Relaxed);

        for frame in out.as_chunks_mut::<CHANNELS>().0 {
            if consumed < discard_until && self.gain == 0.0 {
                let count = (discard_until - consumed).min(self.available_frames() as u64);
                if let Ok(chunk) = self.consumer.read_chunk(count as usize * CHANNELS) {
                    chunk.commit_all();
                    consumed += count;
                }
            }
            let discarding = consumed < discard_until;
            let target = if playing && !discarding { volume } else { 0.0 };
            if self.gain == 0.0 && target == 0.0 && (!playing || discarding) {
                frame.fill(0.0);
                continue;
            }
            self.gain = if self.gain < target {
                (self.gain + FADE_STEP).min(target)
            } else {
                (self.gain - FADE_STEP).max(target)
            };
            if self.consumer.pop_entire_slice(frame).is_ok() {
                consumed += 1;
                frame.iter_mut().for_each(|sample| *sample *= self.gain);
            } else {
                // The buffer ran dry: fade in again when audio returns.
                self.gain = 0.0;
                frame.fill(0.0);
            }
        }
        self.shared.consumed.store(consumed, Ordering::Release);
    }
}

struct CpalDevice {
    stream: cpal::Stream,
    sample_rate: u32,
    failed: Arc<AtomicBool>,
}

impl OutputDevice for CpalDevice {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn set_active(&mut self, active: bool) {
        let result = if active {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        // Not every device can pause; it then keeps playing silence, which is harmless.
        if active && result.is_err() {
            self.failed.store(true, Ordering::Release);
        }
    }

    fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

/// Opens the system's default sound device.
pub fn open_default(feed: Feed) -> Result<Box<dyn OutputDevice>, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no sound device was found")?;
    let config = device
        .default_output_config()
        .map_err(|error| error.to_string())?;
    match config.sample_format() {
        SampleFormat::F32 => open::<f32>(&device, &config, feed),
        SampleFormat::I16 => open::<i16>(&device, &config, feed),
        SampleFormat::I32 => open::<i32>(&device, &config, feed),
        SampleFormat::U16 => open::<u16>(&device, &config, feed),
        SampleFormat::U8 => open::<u8>(&device, &config, feed),
        other => Err(format!(
            "the sound device uses an unsupported format ({other})"
        )),
    }
}

fn open<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    mut feed: Feed,
) -> Result<Box<dyn OutputDevice>, String> {
    let channels = usize::from(config.channels()).max(1);
    let failed = Arc::new(AtomicBool::new(false));
    let on_error = Arc::clone(&failed);
    let mut stereo = [0.0f32; 512 * CHANNELS];
    let stream = device
        .build_output_stream(
            config.config(),
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                for data in data.chunks_mut(512 * channels) {
                    let stereo = &mut stereo[..data.len() / channels * CHANNELS];
                    feed.fill(stereo);
                    let frames = data
                        .chunks_mut(channels)
                        .zip(stereo.as_chunks::<CHANNELS>().0);
                    for (out, input) in frames {
                        out.fill(T::from_sample(0.0));
                        if let [mono] = out {
                            *mono = T::from_sample((input[0] + input[1]) * 0.5);
                        } else {
                            for (out, &input) in out.iter_mut().zip(input) {
                                *out = T::from_sample(input);
                            }
                        }
                    }
                }
            },
            move |error: cpal::Error| {
                // These are reports, not failures: the stream carries on.
                if !matches!(
                    error.kind(),
                    ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied
                ) {
                    on_error.store(true, Ordering::Release);
                }
            },
            None,
        )
        .map_err(|error| error.to_string())?;
    Ok(Box::new(CpalDevice {
        stream,
        sample_rate: config.sample_rate(),
        failed,
    }))
}
