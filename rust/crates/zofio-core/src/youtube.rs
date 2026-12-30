//! What is shown from YouTube Music, and the messages to and from YouTube's player.

use serde::{Deserialize, Serialize};

use crate::{Artwork, Track};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    #[default]
    Songs,
    Videos,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    /// Usually some of the artists.
    pub detail: Option<String>,
    pub artwork: Option<Artwork>,
}

/// A row of playlists with something in common.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub playlists: Vec<Playlist>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineHome {
    /// Today's most played.
    pub hits: Vec<Track>,
    pub shelves: Vec<Shelf>,
}

/// What `player.js` can be asked to do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum FrameCommand {
    Load { video: String },
    Play,
    Pause,
    Seek { seconds: f64 },
    Stop,
}

/// What `player.js` reports, and about which video.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FrameMessage {
    pub video: Option<String>,
    #[serde(flatten)]
    pub event: FrameEvent,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum FrameEvent {
    /// The page has loaded and listens.
    Ready,
    /// YouTube cannot be reached.
    Unreachable,
    /// The video does not begin by itself, so the user must press play on it.
    Waiting,
    Playing,
    Paused,
    Ended,
    /// In seconds.
    Time {
        position: f64,
        duration: f64,
    },
    /// One of YouTube's error codes.
    Failed {
        code: u32,
    },
}
