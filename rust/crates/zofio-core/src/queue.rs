use crate::Track;

/// The tracks being played. Only explicit playback actions change it, so searching,
/// filtering or changing settings can never replace what is playing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    tracks: Vec<Track>,
    /// Indexes into `tracks`, in the order they will play.
    order: Vec<usize>,
    /// Index into `order`. Only meaningful while the queue is not empty.
    position: usize,
    shuffle: bool,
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

    /// The track that plays next, for preloading.
    pub fn peek_next(&self) -> Option<&Track> {
        self.track_at(self.position + 1)
    }

    /// Tracks after the current one, in play order.
    pub fn upcoming(&self) -> impl Iterator<Item = &Track> {
        self.order
            .iter()
            .skip(self.position + 1)
            .map(|&index| &self.tracks[index])
    }

    /// Moves forward. At the end, returns `None` and stays on the last track.
    pub fn advance(&mut self) -> Option<&Track> {
        if self.position + 1 >= self.order.len() {
            return None;
        }
        self.position += 1;
        self.current()
    }

    /// Moves back. At the start, returns `None` and stays on the first track.
    pub fn go_back(&mut self) -> Option<&Track> {
        self.position = self.position.checked_sub(1)?;
        self.current()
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

    /// Empties the queue. The shuffle choice is kept.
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
