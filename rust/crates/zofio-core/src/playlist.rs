use serde::{Deserialize, Serialize};

use crate::Track;

/// A list of songs that the user has made, or saved from YouTube.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    /// Copies, so that online songs can be shown without asking for them.
    pub tracks: Vec<Track>,
    /// The playlist on YouTube that this one follows. Its songs are then not up to the user.
    #[serde(default)]
    pub online_id: Option<String>,
}
