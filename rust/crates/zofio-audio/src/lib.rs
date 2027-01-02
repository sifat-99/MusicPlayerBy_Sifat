//! ZOFIO's audio engine.
//!
//! [`Player`] owns the queue and a background thread. That thread decodes tracks
//! ([`TrackReader`]), joins them without gaps, applies speed and pitch ([`Renderer`]),
//! and fills a buffer that the sound device empties ([`output`]). Radio stations decode on
//! threads of their own ([`LiveReader`]).

mod live;
mod mp4;
mod opus;
pub mod output;
mod player;
mod reader;
mod renderer;
mod resampler;
mod stretcher;

pub use live::{Broadcast, LiveReader, OpenStation};
pub use player::{Event, Player, Snapshot, Status};
pub use reader::{OpenError, Reader, TrackReader};
pub use renderer::{NextTrack, Renderer, TimePoint};

/// All audio inside the engine is interleaved stereo.
pub const CHANNELS: usize = 2;
