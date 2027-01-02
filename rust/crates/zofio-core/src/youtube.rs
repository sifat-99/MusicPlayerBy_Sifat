//! What is shown from YouTube Music, and the messages to and from YouTube's player.

use serde::{Deserialize, Serialize};

use crate::{Artwork, Track};

/// What to search for. Podcasts, films and what users have uploaded are never shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    /// As sound, with nothing but the cover to see.
    #[default]
    Songs,
    MusicVideos,
}

/// Songs that go together, chosen by YouTube Music. Opening it again brings other songs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mix {
    /// The playlist that the songs are chosen from.
    pub id: String,
    pub title: String,
    /// Usually some of the artists.
    pub detail: Option<String>,
    pub artwork: Option<Artwork>,
}

/// A row of mixes with something in common.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub mixes: Vec<Mix>,
}

/// A language, a style or a mood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genre {
    pub title: String,
    /// What to ask YouTube Music for.
    pub page: String,
    pub choice: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineHome {
    /// Songs like the most played ones of today.
    pub popular: Vec<Track>,
    pub shelves: Vec<Shelf>,
    pub genres: Vec<Genre>,
}

/// What `player.js` can be asked to do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum FrameCommand {
    /// `start` is in seconds.
    Load {
        video: String,
        start: f64,
    },
    Play,
    Pause,
    Seek {
        seconds: f64,
    },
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
