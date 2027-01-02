use serde::{Deserialize, Serialize};

use crate::Track;

/// A list of songs that the user has made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    /// Copies, so that online songs can be shown without asking for them.
    pub tracks: Vec<Track>,
}
