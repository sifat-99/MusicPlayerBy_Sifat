use serde::{Deserialize, Serialize};

use crate::ipc::{PlayerState, PlayerStatus};
use crate::{Queue, Track, TrackKey};

/// A song counts as played after this time, or after half of it if it is shorter.
const PLAYED_AFTER_MS: u64 = 10_000;

/// What was playing, kept so that the app can go on from there after it was closed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub queue: Queue,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub speed: f64,
    pub pitch: f64,
}

impl Session {
    /// Whether the songs come from the internet. A queue never mixes both kinds.
    pub fn is_online(&self) -> bool {
        self.queue.current().is_some_and(|track| track.is_online())
    }
}

/// Notices when a song has been played long enough to be remembered.
#[derive(Debug, Default)]
pub struct Listening {
    counted: Option<TrackKey>,
}

impl Listening {
    /// Call this again and again during playback. Returns each song once.
    pub fn hear(&mut self, now: &PlayerState) -> Option<Track> {
        let track = now.track.as_ref()?;
        let half = now.duration_ms.map_or(u64::MAX, |length| length / 2);
        let is_played = now.position_ms >= PLAYED_AFTER_MS.min(half);
        let key = track.key();
        if now.status != PlayerStatus::Playing || !is_played || self.counted.as_ref() == Some(&key)
        {
            return None;
        }
        self.counted = Some(key);
        Some(track.clone())
    }
}

#[cfg(test)]
mod tests {
    use crate::Source;

    use super::*;

    #[test]
    fn a_song_counts_once_and_only_after_a_while() {
        let song = |path: &str| Track::new(Source::File { path: path.into() }, path);
        let state = |path: &str, position_ms, length| PlayerState {
            status: PlayerStatus::Playing,
            track: Some(song(path)),
            position_ms,
            duration_ms: length,
            ..PlayerState::default()
        };
        let mut listening = Listening::default();
        assert_eq!(listening.hear(&PlayerState::default()), None);
        assert_eq!(listening.hear(&state("a", 9_000, Some(200_000))), None);
        let paused = PlayerState {
            status: PlayerStatus::Paused,
            ..state("a", 90_000, None)
        };
        assert_eq!(listening.hear(&paused), None);
        assert_eq!(listening.hear(&state("a", 10_000, None)), Some(song("a")));
        assert_eq!(listening.hear(&state("a", 11_000, None)), None);
        assert_eq!(
            listening.hear(&state("short", 4_000, Some(8_000))),
            Some(song("short"))
        );
        assert!(listening.hear(&state("a", 10_000, None)).is_some(), "again");
    }
}
