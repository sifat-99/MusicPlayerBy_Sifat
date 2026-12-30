use std::collections::HashSet;

use crate::ipc::{PlayerCommand, PlayerState, PlayerStatus, QueueEntry};
use crate::youtube::{FrameCommand, FrameEvent, FrameMessage};
use crate::{Queue, Source, Track};

/// "Previous" starts the song again when it has played for longer than this, as offline.
const RESTART_AFTER_MS: u64 = 3000;
/// Stops trying when this many songs in a row cannot be played.
const MAX_FAILURES: u32 = 5;

/// The queue of online songs. It decides what YouTube's player does, and never touches it.
#[derive(Debug, Default)]
pub struct OnlinePlayer {
    queue: Queue,
    status: PlayerStatus,
    position_ms: u64,
    duration_ms: Option<u64>,
    revision: u64,
    failures: u32,
    /// YouTube's player does not have the current song, so "Play" must load it again.
    is_unloaded: bool,
}

/// What must happen after a message from YouTube's player.
#[derive(Debug, Default, PartialEq)]
pub struct Reaction {
    pub command: Option<FrameCommand>,
    /// For the user, and whether it is a problem.
    pub notice: Option<(String, bool)>,
}

impl OnlinePlayer {
    /// Plays online tracks, beginning with `tracks[start]`.
    pub fn play(&mut self, tracks: Vec<Track>, start: usize, seed: u64) -> Option<FrameCommand> {
        self.queue.play(tracks, start, seed)?;
        self.failures = 0;
        self.revision += 1;
        self.load()
    }

    pub fn control(&mut self, command: PlayerCommand, seed: u64) -> Option<FrameCommand> {
        self.queue.current()?;
        match command {
            PlayerCommand::Pause => {
                self.status = PlayerStatus::Paused;
                Some(FrameCommand::Pause)
            }
            PlayerCommand::Resume if self.is_unloaded => self.load(),
            PlayerCommand::Resume => {
                self.status = PlayerStatus::Playing;
                Some(FrameCommand::Play)
            }
            PlayerCommand::Next => {
                self.queue.advance()?;
                self.load()
            }
            PlayerCommand::Previous => {
                if self.position_ms > RESTART_AFTER_MS || self.queue.go_back().is_none() {
                    return self.seek(0);
                }
                self.load()
            }
            PlayerCommand::JumpTo(index) => {
                self.queue.jump_to(index)?;
                self.load()
            }
            PlayerCommand::Seek(millis) => self.seek(millis),
            PlayerCommand::Shuffle(shuffle) => {
                self.queue.set_shuffle(shuffle, seed);
                self.revision += 1;
                None
            }
            PlayerCommand::Stop => {
                self.queue.clear();
                self.revision += 1;
                self.reset(PlayerStatus::Stopped);
                Some(FrameCommand::Stop)
            }
            // YouTube's player has its own setting for the speed.
            PlayerCommand::Speed(_) | PlayerCommand::Pitch(_) => None,
        }
    }

    pub fn hear(&mut self, message: FrameMessage) -> Reaction {
        let Some(current) = self.video() else {
            return Reaction::default();
        };
        // The previous song may still report something after the next one was chosen.
        let is_late = message.video.is_some_and(|video| video != current);
        match message.event {
            FrameEvent::Ready => Reaction {
                command: self.load(),
                notice: None,
            },
            _ if is_late => Reaction::default(),
            FrameEvent::Unreachable => {
                self.give_up("YouTube cannot be reached. Check your internet connection.".into())
            }
            FrameEvent::Waiting => {
                self.status = PlayerStatus::Paused;
                Reaction {
                    command: None,
                    notice: Some(("Press play on the video to start it.".into(), false)),
                }
            }
            FrameEvent::Playing => {
                self.status = PlayerStatus::Playing;
                self.failures = 0;
                Reaction::default()
            }
            FrameEvent::Paused => {
                self.status = PlayerStatus::Paused;
                Reaction::default()
            }
            FrameEvent::Time { position, duration } => {
                self.position_ms = millis(position).unwrap_or(0);
                self.duration_ms = millis(duration).or(self.duration_ms);
                Reaction::default()
            }
            FrameEvent::Ended => {
                if self.queue.advance().is_some() {
                    return Reaction {
                        command: self.load(),
                        notice: None,
                    };
                }
                self.reset(PlayerStatus::Paused);
                self.is_unloaded = true;
                Reaction::default()
            }
            FrameEvent::Failed { code } => self.skip(code),
        }
    }

    /// The last song, when nothing follows it. Similar songs should then be added.
    pub fn needs_more(&self) -> Option<&str> {
        if self.queue.peek_next().is_some() {
            return None;
        }
        self.video()
    }

    /// Adds similar songs after `video`, unless something else plays by now.
    pub fn extend(&mut self, video: &str, tracks: Vec<Track>, seed: u64) {
        if self.needs_more() != Some(video) {
            return;
        }
        let mut known: HashSet<_> = self.queue.tracks().iter().map(Track::key).collect();
        let new: Vec<Track> = tracks
            .into_iter()
            .filter(|track| track.is_online() && known.insert(track.key()))
            .collect();
        if !new.is_empty() {
            self.queue.append(new, seed);
            self.revision += 1;
        }
    }

    pub fn state(&self) -> PlayerState {
        PlayerState {
            status: self.status,
            track: self.queue.current().cloned(),
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            shuffle: self.queue.is_shuffled(),
            queue_revision: self.revision,
            place: self.queue.place(),
            queue_length: self.queue.tracks().len(),
            ..PlayerState::default()
        }
    }

    /// In the order it plays.
    pub fn entries(&self) -> Vec<QueueEntry> {
        self.queue
            .play_order()
            .map(|(index, track)| QueueEntry {
                index,
                track: track.clone(),
            })
            .collect()
    }

    fn video(&self) -> Option<&str> {
        match &self.queue.current()?.source {
            Source::Online { video_id } => Some(video_id),
            _ => None,
        }
    }

    fn load(&mut self) -> Option<FrameCommand> {
        let video = self.video()?.to_owned();
        self.reset(PlayerStatus::Playing);
        Some(FrameCommand::Load { video })
    }

    fn seek(&mut self, millis: u64) -> Option<FrameCommand> {
        self.position_ms = millis.min(self.duration_ms.unwrap_or(u64::MAX));
        Some(FrameCommand::Seek {
            seconds: self.position_ms as f64 / 1000.0,
        })
    }

    fn reset(&mut self, status: PlayerStatus) {
        self.status = status;
        self.position_ms = 0;
        self.duration_ms = self.queue.current().and_then(|track| track.duration_ms);
        self.is_unloaded = false;
    }

    fn give_up(&mut self, text: String) -> Reaction {
        self.reset(PlayerStatus::Paused);
        self.is_unloaded = true;
        self.failures = 0;
        Reaction {
            command: None,
            notice: Some((text, true)),
        }
    }

    fn skip(&mut self, code: u32) -> Reaction {
        let title = self
            .queue
            .current()
            .map(|track| track.title.clone())
            .unwrap_or_default();
        let reason = match code {
            2 | 100 => "it is no longer on YouTube",
            // Also for some videos that no longer exist.
            101 | 150 => "YouTube does not let other apps play it",
            // Every other song would fail in the same way.
            153 => return self.give_up("YouTube did not recognise this app.".into()),
            _ => "YouTube could not play it",
        };
        self.failures += 1;
        if self.failures >= MAX_FAILURES || self.queue.advance().is_none() {
            return self.give_up(format!("Cannot play {title}: {reason}"));
        }
        let failures = self.failures;
        let command = self.load();
        self.failures = failures;
        Reaction {
            command,
            notice: Some((format!("Skipped {title}: {reason}"), true)),
        }
    }
}

/// YouTube reports 0 for a length it does not know yet.
fn millis(seconds: f64) -> Option<u64> {
    (seconds.is_finite() && seconds > 0.0).then_some((seconds * 1000.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> Track {
        let video_id = id.to_owned();
        Track::new(Source::Online { video_id }, format!("Song {id}"))
    }

    fn load(id: &str) -> Option<FrameCommand> {
        Some(FrameCommand::Load { video: id.into() })
    }

    fn playing(ids: &[&str], start: usize) -> OnlinePlayer {
        let mut player = OnlinePlayer::default();
        let tracks = ids.iter().map(|id| song(id)).collect();
        assert_eq!(player.play(tracks, start, 1), load(ids[start]));
        player
    }

    fn hear(player: &mut OnlinePlayer, video: &str, event: FrameEvent) -> Reaction {
        player.hear(FrameMessage {
            video: Some(video.into()),
            event,
        })
    }

    #[test]
    fn songs_follow_each_other_until_the_end() {
        let mut player = playing(&["a", "b"], 0);
        hear(&mut player, "a", FrameEvent::Playing);
        assert_eq!(hear(&mut player, "a", FrameEvent::Ended).command, load("b"));
        assert_eq!(player.state().status, PlayerStatus::Playing);
        assert_eq!(hear(&mut player, "b", FrameEvent::Ended).command, None);
        assert_eq!(player.state().status, PlayerStatus::Paused);
        // "Play" then starts the last song again.
        assert_eq!(player.control(PlayerCommand::Resume, 1), load("b"));
    }

    #[test]
    fn late_reports_about_the_previous_song_change_nothing() {
        let mut player = playing(&["a", "b", "c"], 0);
        assert_eq!(player.control(PlayerCommand::Next, 1), load("b"));
        let late = hear(&mut player, "a", FrameEvent::Ended);
        assert_eq!(late, Reaction::default());
        hear(&mut player, "a", FrameEvent::Paused);
        let state = player.state();
        assert_eq!((state.place, state.status), (1, PlayerStatus::Playing));
    }

    #[test]
    fn previous_starts_the_song_again_after_a_few_seconds() {
        let mut player = playing(&["a", "b"], 1);
        let time = |position| FrameEvent::Time {
            position,
            duration: 200.0,
        };
        hear(&mut player, "b", time(10.0));
        let again = Some(FrameCommand::Seek { seconds: 0.0 });
        assert_eq!(player.control(PlayerCommand::Previous, 1), again);
        assert_eq!(player.control(PlayerCommand::Previous, 1), load("a"));
        assert_eq!(player.control(PlayerCommand::Previous, 1), again);
    }

    #[test]
    fn blocked_songs_are_skipped_but_not_forever() {
        let ids = ["a", "b", "c", "d", "e", "f", "g"];
        let mut player = playing(&ids, 0);
        let first = hear(&mut player, "a", FrameEvent::Failed { code: 150 });
        assert_eq!(first.command, load("b"));
        assert!(first.notice.expect("a reason").0.contains("Skipped Song a"));
        for id in ["b", "c", "d"] {
            assert!(
                hear(&mut player, id, FrameEvent::Failed { code: 100 })
                    .command
                    .is_some()
            );
        }
        let last = hear(&mut player, "e", FrameEvent::Failed { code: 100 });
        assert_eq!(last.command, None);
        assert_eq!(player.state().status, PlayerStatus::Paused);
        // Trying again is still possible.
        assert_eq!(player.control(PlayerCommand::Resume, 1), load("e"));
    }

    #[test]
    fn without_internet_play_tries_again() {
        let mut player = playing(&["a"], 0);
        let lost = hear(&mut player, "a", FrameEvent::Unreachable);
        assert!(lost.notice.expect("a reason").1);
        assert_eq!(player.state().status, PlayerStatus::Paused);
        assert_eq!(player.control(PlayerCommand::Resume, 1), load("a"));
    }

    #[test]
    fn a_song_chosen_before_the_page_is_ready_is_not_lost() {
        let mut player = playing(&["a"], 0);
        let video = None;
        let event = FrameEvent::Ready;
        assert_eq!(
            player.hear(FrameMessage { video, event }).command,
            load("a")
        );
        assert_eq!(
            player.control(PlayerCommand::Stop, 1),
            Some(FrameCommand::Stop)
        );
        let event = FrameEvent::Ready;
        let video = None;
        assert_eq!(
            player.hear(FrameMessage { video, event }),
            Reaction::default()
        );
        assert_eq!(player.state().track, None);
    }

    #[test]
    fn similar_songs_follow_only_the_song_they_were_found_for() {
        let mut player = playing(&["a"], 0);
        assert_eq!(player.needs_more(), Some("a"));
        player.extend("x", vec![song("b")], 1);
        assert_eq!(player.entries().len(), 1);
        player.extend("a", vec![song("a"), song("b"), song("b"), song("c")], 1);
        let queue: Vec<String> = player
            .entries()
            .into_iter()
            .map(|e| e.track.title)
            .collect();
        assert_eq!(queue, ["Song a", "Song b", "Song c"]);
        assert_eq!(player.needs_more(), None);
        assert_eq!(player.control(PlayerCommand::Next, 1), load("b"));
    }

    #[test]
    fn messages_look_as_the_page_writes_them() {
        let read = |text| serde_json::from_str::<FrameMessage>(text).expect("understood");
        let time = read(r#"{"event":"time","video":"a","position":1.5,"duration":200}"#);
        assert_eq!(time.video.as_deref(), Some("a"));
        assert!(matches!(time.event, FrameEvent::Time { position, .. } if position == 1.5));
        assert_eq!(
            read(r#"{"event":"ready","video":null}"#).event,
            FrameEvent::Ready
        );
        let failed = read(r#"{"event":"failed","video":"a","code":150}"#).event;
        assert_eq!(failed, FrameEvent::Failed { code: 150 });
        let sent = serde_json::to_string(&load("a")).expect("written");
        assert_eq!(sent, r#"{"do":"load","video":"a"}"#);
    }
}
