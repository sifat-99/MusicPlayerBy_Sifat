use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::Track;

/// Repeated tracks are prepared this many times ahead, which is enough for very short ones.
const ROUNDS: usize = 8;

/// What happens after a track, or after the last one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// The tracks being played. Only explicit playback actions change it, so searching,
/// filtering or changing settings can never replace what is playing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SavedQueue")]
pub struct Queue {
    tracks: Vec<Track>,
    /// Indexes into `tracks`, in the order they will play.
    order: Vec<usize>,
    /// Index into `order`. Only meaningful while the queue is not empty.
    position: usize,
    shuffle: bool,
    repeat: Repeat,
}

/// A queue as it was saved, which may have been damaged since.
#[derive(Deserialize)]
struct SavedQueue {
    tracks: Vec<Track>,
    order: Vec<usize>,
    position: usize,
    shuffle: bool,
    #[serde(default)]
    repeat: Repeat,
}

#[derive(Debug, Error)]
#[error("the saved queue is damaged")]
pub struct DamagedQueue;

impl TryFrom<SavedQueue> for Queue {
    type Error = DamagedQueue;

    fn try_from(saved: SavedQueue) -> Result<Self, DamagedQueue> {
        let mut sorted = saved.order.clone();
        sorted.sort_unstable();
        let is_complete = sorted.into_iter().eq(0..saved.tracks.len());
        if !is_complete || saved.position >= saved.order.len().max(1) {
            return Err(DamagedQueue);
        }
        Ok(Self {
            tracks: saved.tracks,
            order: saved.order,
            position: saved.position,
            shuffle: saved.shuffle,
            repeat: saved.repeat,
        })
    }
}

impl Queue {
    /// Replaces the queue and starts at `tracks[start]`.
    ///
    /// Returns `None` and leaves the queue unchanged if `start` is out of range.
    /// `seed` is only used while shuffle is on.
    pub fn play(&mut self, tracks: Vec<Track>, start: usize, seed: u64) -> Option<&Track> {
        if start >= tracks.len() {
            return None;
        }
        self.tracks = tracks;
        self.rebuild_order(start, seed);
        self.current()
    }

    pub fn current(&self) -> Option<&Track> {
        self.track_at(self.position)
    }

    /// Index of the current track in [`Self::tracks`].
    pub fn current_index(&self) -> Option<usize> {
        self.order.get(self.position).copied()
    }

    /// Tracks in their original order, whether or not shuffle is on.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Tracks in the order they play, each with its index in [`Self::tracks`].
    pub fn play_order(&self) -> impl Iterator<Item = (usize, &Track)> {
        self.order.iter().map(|&index| (index, &self.tracks[index]))
    }

    /// Place of the current track in [`Self::play_order`].
    pub fn place(&self) -> usize {
        self.position
    }

    /// The track that plays next by itself.
    pub fn peek_next(&self) -> Option<&Track> {
        self.upcoming().next()
    }

    /// The tracks that play by themselves after the current one. Repeated tracks are listed
    /// several times, but not without end.
    pub fn upcoming(&self) -> impl Iterator<Item = &Track> {
        let length = self.order.len();
        let count = match self.repeat {
            _ if length == 0 => 0,
            Repeat::Off => length - self.position - 1,
            Repeat::All => length.max(ROUNDS),
            Repeat::One => ROUNDS,
        };
        (1..=count).filter_map(move |steps| {
            self.track_at(match self.repeat {
                Repeat::One => self.position,
                _ => (self.position + steps) % length,
            })
        })
    }

    /// Moves to what plays by itself after the current track: [`Self::peek_next`].
    pub fn follow(&mut self) -> Option<&Track> {
        match self.repeat {
            Repeat::One => self.current(),
            _ => self.advance(),
        }
    }

    /// Moves forward. At the end, unless something repeats, returns `None` and stays on the
    /// last track.
    pub fn advance(&mut self) -> Option<&Track> {
        if self.position + 1 < self.order.len() {
            self.position += 1;
        } else if self.repeat == Repeat::Off {
            return None;
        } else {
            self.position = 0;
        }
        self.current()
    }

    /// Moves back. At the start, unless everything repeats, returns `None` and stays on the
    /// first track.
    pub fn go_back(&mut self) -> Option<&Track> {
        self.position = match self.position.checked_sub(1) {
            Some(position) => position,
            None if self.repeat == Repeat::All => self.order.len().checked_sub(1)?,
            None => return None,
        };
        self.current()
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    /// Moves to this place in [`Self::play_order`], if it exists.
    pub fn set_place(&mut self, place: usize) {
        if place < self.order.len() {
            self.position = place;
        }
    }

    /// Jumps to `tracks()[index]`, keeping the play order.
    pub fn jump_to(&mut self, index: usize) -> Option<&Track> {
        self.position = self.order.iter().position(|&i| i == index)?;
        self.current()
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffle
    }

    /// Turns shuffle on or off without changing the current track.
    pub fn set_shuffle(&mut self, shuffle: bool, seed: u64) {
        if self.shuffle == shuffle {
            return;
        }
        self.shuffle = shuffle;
        if let Some(current) = self.current_index() {
            self.rebuild_order(current, seed);
        }
    }

    /// Adds tracks at the end. While shuffle is on, they are mixed among themselves.
    pub fn append(&mut self, tracks: Vec<Track>, seed: u64) {
        let begin = self.tracks.len();
        self.tracks.extend(tracks);
        let mut added: Vec<usize> = (begin..self.tracks.len()).collect();
        if self.shuffle {
            fastrand::Rng::with_seed(seed).shuffle(&mut added);
        }
        self.order.extend(added);
    }

    /// Adds tracks right after the current one.
    pub fn insert_next(&mut self, tracks: Vec<Track>) {
        let count = tracks.len();
        let begin = self.current_index().map_or(0, |index| index + 1);
        for index in &mut self.order {
            if *index >= begin {
                *index += count;
            }
        }
        self.tracks.splice(begin..begin, tracks);
        let place = (self.position + 1).min(self.order.len());
        self.order.splice(place..place, begin..begin + count);
    }

    /// Takes out `tracks()[index]`, unless it is the current track. Returns whether it did.
    pub fn remove(&mut self, index: usize) -> bool {
        let Some(place) = self.order.iter().position(|&i| i == index) else {
            return false;
        };
        if place == self.position {
            return false;
        }
        self.order.remove(place);
        self.tracks.remove(index);
        for other in &mut self.order {
            if *other > index {
                *other -= 1;
            }
        }
        if place < self.position {
            self.position -= 1;
        }
        true
    }

    /// Empties the queue. The choices for shuffle and repeat are kept.
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.order.clear();
        self.position = 0;
    }

    fn track_at(&self, position: usize) -> Option<&Track> {
        self.order.get(position).map(|&index| &self.tracks[index])
    }

    fn rebuild_order(&mut self, current: usize, seed: u64) {
        self.order = (0..self.tracks.len()).collect();
        if self.shuffle {
            // The current track goes first so that every other track is still to come.
            self.order.swap(0, current);
            fastrand::Rng::with_seed(seed).shuffle(&mut self.order[1..]);
            self.position = 0;
        } else {
            self.position = current;
        }
    }
}
