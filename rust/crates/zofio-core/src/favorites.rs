use std::collections::HashMap;

use crate::{Track, TrackKey};

/// Favorite tracks, oldest first. A copy of each track is kept so that online
/// favorites can be shown even though they are not in the local library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Favorites {
    tracks: Vec<Track>,
}

impl Favorites {
    /// Later duplicates are dropped.
    pub fn new(tracks: impl IntoIterator<Item = Track>) -> Self {
        let mut favorites = Self::default();
        for track in tracks {
            if !favorites.contains(&track.key()) {
                favorites.tracks.push(track);
            }
        }
        favorites
    }

    pub fn contains(&self, key: &TrackKey) -> bool {
        self.tracks.iter().any(|track| track.key() == *key)
    }

    /// Adds or removes a track. Returns whether it is a favorite afterwards.
    pub fn toggle(&mut self, track: &Track) -> bool {
        let key = track.key();
        let before = self.tracks.len();
        self.tracks.retain(|favorite| favorite.key() != key);
        if self.tracks.len() < before {
            return false;
        }
        self.tracks.push(track.clone());
        true
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Favorites that can be played now: every one from the internet, plus local ones still in
    /// `library`, using the library's up-to-date details.
    pub fn available<'a>(&'a self, library: &'a [Track]) -> Vec<&'a Track> {
        let library: HashMap<TrackKey, &Track> =
            library.iter().map(|track| (track.key(), track)).collect();
        self.tracks
            .iter()
            .filter_map(|favorite| {
                if favorite.is_online() || favorite.is_station() {
                    Some(favorite)
                } else {
                    library.get(&favorite.key()).copied()
                }
            })
            .collect()
    }
}
