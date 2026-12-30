//! What the app's window and its background part say to each other.

use serde::{Deserialize, Serialize};

use crate::{Settings, Track};

/// Event names, sent from the background part to the window.
pub mod events {
    /// Carries a [`super::PlayerState`].
    pub const PLAYER: &str = "player";
    /// Carries a [`super::LibraryState`].
    pub const LIBRARY: &str = "library";
    /// Carries a [`super::Notice`].
    pub const NOTICE: &str = "notice";
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerStatus {
    /// Nothing is loaded.
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    pub status: PlayerStatus,
    pub track: Option<Track>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub shuffle: bool,
    pub speed: f64,
    pub pitch: f64,
    /// Changes whenever the queue does, so that the window knows to fetch it again.
    pub queue_revision: u64,
    /// Place of the current track in the order of play, and the number of tracks.
    pub place: usize,
    pub queue_length: usize,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            status: PlayerStatus::Stopped,
            track: None,
            position_ms: 0,
            duration_ms: None,
            shuffle: false,
            speed: 1.0,
            pitch: 1.0,
            queue_revision: 0,
            place: 0,
            queue_length: 0,
        }
    }
}

/// A track in the queue, listed in the order it will play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueEntry {
    /// Pass this to [`PlayerCommand::JumpTo`].
    pub index: usize,
    pub track: Track,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", content = "value", rename_all = "snake_case")]
pub enum PlayerCommand {
    Pause,
    Resume,
    Next,
    Previous,
    Stop,
    /// Index from a [`QueueEntry`].
    JumpTo(usize),
    /// Milliseconds.
    Seek(u64),
    Shuffle(bool),
    Speed(f64),
    Pitch(f64),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LibraryState {
    pub tracks: Vec<Track>,
    /// The folder that is always scanned, if there is one.
    pub main_folder: Option<String>,
    pub scanning: bool,
    /// The phone's songs cannot be seen until the user allows it.
    pub needs_permission: bool,
}

/// Everything the window needs when it opens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartState {
    pub library: LibraryState,
    /// Oldest first.
    pub favorites: Vec<Track>,
    pub settings: Settings,
    pub player: PlayerState,
    pub version: String,
    /// Phones list their songs themselves, so there are no folders to choose.
    pub is_phone: bool,
    /// Address of the page that holds YouTube's player.
    pub player_page: Option<String>,
}

/// Pages that the app can open in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutsidePage {
    Project,
    YoutubeTerms,
    GooglePrivacy,
}

/// A short message for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
}
