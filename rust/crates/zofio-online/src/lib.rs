//! Finds songs and playlists on YouTube Music, without an account.
//!
//! It asks what the YouTube Music website asks. There is no official way to do this, so an
//! answer may change its form at any time. Everything that reads answers is in [`read`], and
//! leaves out what it does not understand.
//!
//! Nothing here plays or downloads music.

pub mod google;
mod matching;
pub mod radio;
mod read;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use thiserror::Error;
use ureq::Agent;
use zofio_core::ipc::Progress;
use zofio_core::youtube::{Genre, OnlineHome, SearchKind, Shelf};
use zofio_core::{Source, Track, TrackKey};

const ADDRESS: &str = "https://music.youtube.com";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Any version that YouTube still knows. Newer ones may answer in a form not known here.
const WEBSITE_VERSION: &str = "1.20261201.01.00";
/// The start page comes in parts. Each has a few rows.
const HOME_PARTS: usize = 3;
/// What the website sends for its buttons "Songs" and "Videos".
const ONLY_SONGS: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA==";
const ONLY_VIDEOS: &str = "EgWKAQIQAWoKEAkQChAFEAMQBA==";
/// Longer playlists are cut off here.
const LONGEST_PLAYLIST: usize = 1000;
/// How many videos one question can be about.
const VIDEOS_AT_ONCE: usize = 50;
/// How many songs are looked for at the same time. YouTube refuses to answer after too many
/// searches, also those that the user types.
const SEARCHES_AT_ONCE: usize = 2;
/// How many songs are looked for in one go. The next time goes on from there.
const MOST_SEARCHES: usize = 150;
/// Before a question is asked again. Among many, one may fail by accident.
const PAUSES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(6)];
/// How many of the songs found for a video are compared with it.
const CANDIDATES: usize = 5;
/// Asks for songs in a new order.
const MIXED: &str = "wAEB";

#[derive(Debug, Error)]
pub enum OnlineError {
    #[error("YouTube Music cannot be reached. Check your internet connection.")]
    Unreachable(#[source] ureq::Error),
    #[error("YouTube Music does not answer more questions for now. Try again later.")]
    TooManyQuestions,
    #[error("YouTube Music did not answer as expected ({0}). Try again later.")]
    Refused(u16),
    #[error("YouTube Music answered in a form that ZOFIO does not know. Look for an update.")]
    Unreadable,
    #[error("This playlist is private, or it does not exist any more.")]
    NoPlaylist,
}

pub use read::Entry;

type Answer<T> = Result<T, OnlineError>;

/// The songs that videos show, by the videos' ids. `None` where there is no such song.
pub type Versions = HashMap<String, Option<Track>>;

/// The songs in a playlist.
#[derive(Debug, Default)]
pub struct Found {
    pub songs: Vec<Track>,
    /// How many videos have no song that belongs to them.
    pub left_out: usize,
    /// Some videos have not been looked up yet.
    pub is_unfinished: bool,
    /// Why YouTube Music stopped answering, if it did.
    pub problem: Option<OnlineError>,
    /// What was learned, for the next time.
    pub versions: Versions,
}

/// Waits for every answer, so do not use it on a thread that has to stay responsive.
pub struct YouTubeMusic {
    agent: Agent,
}

impl Default for YouTubeMusic {
    fn default() -> Self {
        let config = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(true)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl YouTubeMusic {
    /// Up to about 20 songs or music videos.
    pub fn search(&self, text: &str, kind: SearchKind) -> Answer<Vec<Track>> {
        let params = match kind {
            SearchKind::Songs => ONLY_SONGS,
            SearchKind::MusicVideos => ONLY_VIDEOS,
        };
        let answer = self.ask("search", json!({ "query": text, "params": params }))?;
        // An empty answer is fine here: nothing was found.
        Ok(read::tracks(&answer, kind))
    }

    /// Popular songs, mixes and genres.
    pub fn home(&self) -> Answer<OnlineHome> {
        let (popular, shelves, genres) = std::thread::scope(|scope| {
            let popular = scope.spawn(|| self.popular());
            let genres = scope.spawn(|| self.genres());
            let shelves = self.shelves();
            let popular = popular.join().unwrap_or(Err(OnlineError::Unreadable));
            let genres = genres.join().unwrap_or(Err(OnlineError::Unreadable));
            (popular, shelves, genres)
        });
        // Half a page is better than none.
        match (popular, shelves) {
            (Err(error), Err(_)) => Err(error),
            (popular, shelves) => Ok(OnlineHome {
                popular: popular.unwrap_or_default(),
                shelves: shelves.unwrap_or_default(),
                genres: genres.unwrap_or_default(),
            }),
        }
    }

    /// About 50 songs that fit a playlist, in a new choice and order every time.
    ///
    /// The playlists themselves are full of music videos and podcasts. What YouTube Music
    /// mixes from them is not.
    pub fn mix(&self, id: &str) -> Answer<Vec<Track>> {
        let request = json!({
            "playlistId": format!("RDAMPL{id}"),
            "params": MIXED,
            "isAudioOnly": true,
        });
        some(read::queue(&self.ask("next", request)?))
    }

    /// The mixes of a language, a style or a mood.
    pub fn genre(&self, genre: &Genre) -> Answer<Vec<Shelf>> {
        let request = json!({ "browseId": genre.page, "params": genre.choice });
        some(read::shelves(&self.ask("browse", request)?))
    }

    /// Songs similar to this one, without the song itself.
    pub fn similar(&self, track: &Track) -> Answer<Vec<Track>> {
        let Source::Online { video_id } = &track.source else {
            return Ok(Vec::new());
        };
        let songs = self.similar_to(video_id)?;
        if !songs.is_empty() {
            return Ok(songs);
        }
        // A music video is followed by more music videos. It usually exists as a song too.
        let artist = track.artist.as_deref().unwrap_or_default();
        let found = self.search(&format!("{} {artist}", track.title), SearchKind::Songs)?;
        match found.first().map(|song| &song.source) {
            Some(Source::Online { video_id }) => some(self.similar_to(video_id)?),
            _ => Err(OnlineError::Unreadable),
        }
    }

    /// A public or unlisted playlist: its title, and what may be music in it.
    pub fn playlist(&self, id: &str) -> Answer<(String, Vec<Entry>)> {
        let page = json!({ "browseId": format!("VL{id}") });
        let mut answer = self.ask("browse", page).map_err(|error| match error {
            OnlineError::Refused(400 | 403 | 404) => OnlineError::NoPlaylist,
            error => error,
        })?;
        let title = read::playlist_title(&answer).ok_or(OnlineError::NoPlaylist)?;
        let mut entries = Vec::new();
        loop {
            let (more, next) = read::playlist(&answer);
            entries.extend(more);
            let Some(next) = next.filter(|_| entries.len() < LONGEST_PLAYLIST) else {
                break;
            };
            answer = self.ask("browse", json!({ "continuation": next }))?;
        }
        Ok((title, entries))
    }

    /// What is known about these videos, in the same order. Those without music are left out.
    pub fn videos(&self, ids: &[String]) -> Answer<Vec<Entry>> {
        let mut entries = Vec::new();
        for ids in ids.chunks(VIDEOS_AT_ONCE) {
            let answer = self.ask("music/get_queue", json!({ "videoIds": ids }))?;
            entries.extend(read::videos(&answer));
        }
        Ok(entries)
    }

    /// The song that a video shows, if YouTube Music has it.
    pub fn song_of(&self, video: &Track) -> Answer<Option<Track>> {
        let channel = video.artist.as_deref().unwrap_or_default();
        let title = matching::without_brackets(&video.title);
        let found = self.search(&format!("{title} {channel}"), SearchKind::Songs)?;
        let is_same = |song: &Track| {
            let artist = song.artist.as_deref().unwrap_or_default();
            matching::is_same(&video.title, channel, &song.title, artist)
        };
        Ok(found.into_iter().take(CANDIDATES).find(is_same))
    }

    /// Puts the songs in the place of videos. Official music videos may stay if they are wanted.
    ///
    /// This asks about videos that are not in `known`, and tells `progress` how many of them are
    /// done. Long lists are not finished in one go.
    pub fn songs(
        &self,
        entries: Vec<Entry>,
        wants_videos: bool,
        known: &Versions,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Found {
        let id_of = |track: &Track| match &track.source {
            Source::Online { video_id } => video_id.clone(),
            _ => String::new(),
        };
        let unknown: Vec<&Track> = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::MusicVideo(video) if !wants_videos => Some(video),
                Entry::Upload(video) => Some(video),
                _ => None,
            })
            .filter(|video| !known.contains_key(&id_of(video)))
            .take(MOST_SEARCHES)
            .collect();
        let total = unknown.len();
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let has_failed = AtomicBool::new(false);
        let problem = Mutex::new(None);
        let versions = Mutex::new(Versions::new());
        std::thread::scope(|scope| {
            for _ in 0..SEARCHES_AT_ONCE.min(unknown.len()) {
                scope.spawn(|| {
                    while !has_failed.load(Ordering::Relaxed)
                        && let Some(video) = unknown.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        let song = match patiently(&PAUSES, &has_failed, || self.song_of(video)) {
                            Ok(song) => song,
                            Err(error) => {
                                has_failed.store(true, Ordering::Relaxed);
                                *problem.lock().unwrap_or_else(PoisonError::into_inner) =
                                    Some(error);
                                return;
                            }
                        };
                        let done = done.fetch_add(1, Ordering::Relaxed) + 1;
                        progress(Progress { done, total });
                        let mut versions = versions.lock().unwrap_or_else(PoisonError::into_inner);
                        versions.insert(id_of(video), song);
                    }
                });
            }
        });
        let versions = versions
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        Found {
            problem: problem.into_inner().unwrap_or_else(PoisonError::into_inner),
            ..Found::new(entries, wants_videos, known, versions)
        }
    }

    /// Songs like each of these. Those without an answer are left out, unless it is all of them.
    pub fn similar_to_each(&self, tracks: &[Track]) -> Answer<Vec<Vec<Track>>> {
        let answers: Vec<Answer<Vec<Track>>> = std::thread::scope(|scope| {
            let questions: Vec<_> = tracks
                .iter()
                .map(|track| scope.spawn(|| self.similar(track)))
                .collect();
            let wait = |question: std::thread::ScopedJoinHandle<'_, _>| {
                question.join().unwrap_or(Err(OnlineError::Unreadable))
            };
            questions.into_iter().map(wait).collect()
        });
        let mut lists = Vec::new();
        let mut problem = None;
        for answer in answers {
            match answer {
                Ok(list) => lists.push(list),
                Err(error) => problem = Some(error),
            }
        }
        match problem {
            Some(error) if lists.is_empty() => Err(error),
            _ => Ok(lists),
        }
    }

    fn similar_to(&self, video_id: &str) -> Answer<Vec<Track>> {
        let request = json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true,
        });
        let own = TrackKey::from(format!("yt:{video_id}"));
        let mut tracks = read::queue(&self.ask("next", request)?);
        tracks.retain(|track| track.key() != own);
        Ok(tracks)
    }

    fn popular(&self) -> Answer<Vec<Track>> {
        let charts = self.ask("browse", json!({ "browseId": "FEmusic_charts" }))?;
        let charts = read::shelves(&charts);
        let first = charts.iter().flat_map(|shelf| &shelf.mixes).next();
        self.mix(&first.ok_or(OnlineError::Unreadable)?.id)
    }

    fn genres(&self) -> Answer<Vec<Genre>> {
        let page = json!({ "browseId": "FEmusic_moods_and_genres" });
        some(read::genres(&self.ask("browse", page)?))
    }

    fn shelves(&self) -> Answer<Vec<Shelf>> {
        let mut answer = self.ask("browse", json!({ "browseId": "FEmusic_home" }))?;
        let mut shelves = read::shelves(&answer);
        for _ in 1..HOME_PARTS {
            let Some(next) = read::continuation(&answer) else {
                break;
            };
            match self.ask("browse", json!({ "continuation": next })) {
                Ok(more) => answer = more,
                Err(_) => break,
            }
            shelves.extend(read::shelves(&answer));
        }
        some(shelves)
    }

    fn ask(&self, what: &str, mut request: Value) -> Answer<Value> {
        request["context"] = json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": WEBSITE_VERSION,
                "hl": "en",
            },
        });
        let answer = self
            .agent
            .post(format!("{ADDRESS}/youtubei/v1/{what}?prettyPrint=false"))
            .header("origin", ADDRESS)
            .send_json(request);
        match answer {
            Ok(mut answer) => answer
                .body_mut()
                .read_json()
                .map_err(OnlineError::Unreachable),
            Err(ureq::Error::StatusCode(403 | 429)) => Err(OnlineError::TooManyQuestions),
            Err(ureq::Error::StatusCode(code)) => Err(OnlineError::Refused(code)),
            Err(error) => Err(OnlineError::Unreachable(error)),
        }
    }
}

/// Asks again after each of the pauses, unless that is unwanted or the others have given up.
fn patiently<T>(
    pauses: &[Duration],
    have_others_failed: &AtomicBool,
    question: impl Fn() -> Answer<T>,
) -> Answer<T> {
    for pause in pauses {
        let answer = question();
        let is_final = matches!(answer, Ok(_) | Err(OnlineError::TooManyQuestions));
        if is_final || have_others_failed.load(Ordering::Relaxed) {
            return answer;
        }
        std::thread::sleep(*pause);
    }
    question()
}

impl Found {
    fn new(entries: Vec<Entry>, wants_videos: bool, known: &Versions, versions: Versions) -> Self {
        let mut found = Self::default();
        // A playlist may have both the song and its video.
        let mut keys = HashSet::new();
        for entry in entries {
            let song = match entry {
                Entry::Song(song) => Some(song),
                Entry::MusicVideo(video) if wants_videos => Some(video),
                Entry::MusicVideo(video) | Entry::Upload(video) => {
                    let Source::Online { video_id } = &video.source else {
                        continue;
                    };
                    let song = versions.get(video_id).or(known.get(video_id));
                    match song {
                        Some(None) => found.left_out += 1,
                        None => found.is_unfinished = true,
                        Some(Some(_)) => {}
                    }
                    song.cloned().flatten()
                }
            };
            found
                .songs
                .extend(song.filter(|song| keys.insert(song.key())));
        }
        found.versions = versions;
        found
    }
}

/// Where something must be, nothing means that the answer was not understood.
fn some<T>(found: Vec<T>) -> Answer<Vec<T>> {
    if found.is_empty() {
        Err(OnlineError::Unreadable)
    } else {
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str) -> Track {
        let video_id = id.to_owned();
        Track::new(Source::Online { video_id }, id)
    }

    #[test]
    fn videos_are_replaced_by_their_songs() {
        let entries = || {
            vec![
                Entry::Song(video("song1")),
                Entry::MusicVideo(video("video1")),
                Entry::MusicVideo(video("video2")),
                Entry::Upload(video("upload1")),
                Entry::Upload(video("upload2")),
                Entry::Upload(video("upload3")),
            ]
        };
        let known = Versions::from([
            ("video1".to_owned(), Some(video("song1"))),
            ("upload1".to_owned(), Some(video("song3"))),
        ]);
        let new = Versions::from([
            ("video2".to_owned(), Some(video("song2"))),
            ("upload2".to_owned(), None),
        ]);
        let titles = |found: &Found| -> Vec<String> {
            found.songs.iter().map(|song| song.title.clone()).collect()
        };
        let found = Found::new(entries(), false, &known, new.clone());
        assert_eq!(titles(&found), ["song1", "song2", "song3"]);
        // Nobody knows about the last one yet.
        assert_eq!((found.left_out, found.is_unfinished), (1, true));
        assert_eq!(found.versions, new);

        let found = Found::new(entries(), true, &known, Versions::new());
        assert_eq!(titles(&found), ["song1", "video1", "video2", "song3"]);

        let known = Versions::from([("upload3".to_owned(), None)]);
        let found = Found::new(vec![Entry::Upload(video("upload3"))], false, &known, new);
        assert_eq!((found.left_out, found.is_unfinished), (1, false));
    }

    #[test]
    fn a_question_that_fails_is_asked_again() {
        let pauses = [Duration::ZERO; 2];
        let ask = |fails: usize, have_others_failed: bool, problem: fn() -> OnlineError| {
            let count = AtomicUsize::new(0);
            let answer = patiently(&pauses, &AtomicBool::new(have_others_failed), || {
                let before = count.fetch_add(1, Ordering::Relaxed);
                if before < fails {
                    Err(problem())
                } else {
                    Ok(())
                }
            });
            (answer.is_ok(), count.into_inner())
        };
        let accident = || OnlineError::Refused(500);
        assert_eq!(ask(0, false, accident), (true, 1));
        assert_eq!(ask(2, false, accident), (true, 3));
        assert_eq!(ask(3, false, accident), (false, 3));
        assert_eq!(ask(1, true, accident), (false, 1), "nobody waits for it");
        let refusal = || OnlineError::TooManyQuestions;
        assert_eq!(ask(1, false, refusal), (false, 1), "YouTube said no");
    }
}
