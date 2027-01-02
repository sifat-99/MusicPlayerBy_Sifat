//! Finds songs and playlists on YouTube Music, without an account.
//!
//! It asks what the YouTube Music website asks. There is no official way to do this, so an
//! answer may change its form at any time. Everything that reads answers is in [`read`], and
//! leaves out what it does not understand.
//!
//! Nothing here plays or downloads music.

mod read;

use std::time::Duration;

use serde_json::{Value, json};
use thiserror::Error;
use ureq::Agent;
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
/// Asks for songs in a new order.
const MIXED: &str = "wAEB";

#[derive(Debug, Error)]
pub enum OnlineError {
    #[error("YouTube Music cannot be reached. Check your internet connection.")]
    Unreachable(#[source] ureq::Error),
    #[error("YouTube Music did not answer as expected ({0}). Try again later.")]
    Refused(u16),
    #[error("YouTube Music answered in a form that ZOFIO does not know. Look for an update.")]
    Unreadable,
}

type Answer<T> = Result<T, OnlineError>;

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
            Err(ureq::Error::StatusCode(code)) => Err(OnlineError::Refused(code)),
            Err(error) => Err(OnlineError::Unreachable(error)),
        }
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
