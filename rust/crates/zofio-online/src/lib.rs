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
use zofio_core::youtube::{OnlineHome, SearchKind};
use zofio_core::{Track, TrackKey};

const ADDRESS: &str = "https://music.youtube.com";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Any version that YouTube still knows. Newer ones may answer in a form not known here.
const WEBSITE_VERSION: &str = "1.20261201.01.00";
/// The start page comes in parts. Each has a few rows.
const HOME_PARTS: usize = 3;
const HITS: usize = 30;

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
    /// Up to about 20 songs or videos.
    pub fn search(&self, text: &str, kind: SearchKind) -> Answer<Vec<Track>> {
        // What the website sends when only songs, or only videos, are wanted.
        let only = match kind {
            SearchKind::Songs => "EgWKAQIIAWoKEAkQBRAKEAMQBA==",
            SearchKind::Videos => "EgWKAQIQAWoKEAkQChAFEAMQBA==",
        };
        let answer = self.ask("search", json!({ "query": text, "params": only }))?;
        // An empty answer is fine here: nothing was found.
        Ok(read::tracks(&answer))
    }

    /// Today's hits and some playlists.
    pub fn home(&self) -> Answer<OnlineHome> {
        let (hits, shelves) = std::thread::scope(|scope| {
            let hits = scope.spawn(|| self.hits());
            let shelves = self.shelves();
            (hits.join().unwrap_or(Err(OnlineError::Unreadable)), shelves)
        });
        // Half a page is better than none.
        match (hits, shelves) {
            (Err(error), Err(_)) => Err(error),
            (hits, shelves) => Ok(OnlineHome {
                hits: hits.unwrap_or_default(),
                shelves: shelves.unwrap_or_default(),
            }),
        }
    }

    /// The songs of a playlist, at most the first 100.
    pub fn playlist(&self, id: &str) -> Answer<Vec<Track>> {
        let answer = self.ask("browse", json!({ "browseId": format!("VL{id}") }))?;
        some(read::tracks(&answer))
    }

    /// Songs similar to this one, without the song itself.
    pub fn similar(&self, video_id: &str) -> Answer<Vec<Track>> {
        let request = json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true,
        });
        let answer = self.ask("next", request)?;
        let own = TrackKey::from(format!("yt:{video_id}"));
        let mut tracks = read::queue(&answer);
        tracks.retain(|track| track.key() != own);
        some(tracks)
    }

    fn hits(&self) -> Answer<Vec<Track>> {
        let charts = self.ask("browse", json!({ "browseId": "FEmusic_charts" }))?;
        let charts = read::shelves(&charts);
        let first = charts.iter().flat_map(|shelf| &shelf.playlists).next();
        let mut tracks = self.playlist(&first.ok_or(OnlineError::Unreadable)?.id)?;
        tracks.truncate(HITS);
        Ok(tracks)
    }

    fn shelves(&self) -> Answer<Vec<zofio_core::youtube::Shelf>> {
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
