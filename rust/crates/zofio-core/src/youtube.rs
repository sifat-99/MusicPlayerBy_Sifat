//! What is shown from YouTube Music, and the messages to and from YouTube's player.

use serde::{Deserialize, Serialize};

use crate::{Artwork, Track};

/// What to search for. Podcasts, films and what users have uploaded are never shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    /// As sound, with nothing but the cover to see.
    #[default]
    Songs,
    MusicVideos,
}

/// Songs that go together, chosen by YouTube Music. Opening it again brings other songs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mix {
    /// The playlist that the songs are chosen from.
    pub id: String,
    pub title: String,
    /// Usually some of the artists.
    pub detail: Option<String>,
    pub artwork: Option<Artwork>,
}

/// A row of mixes with something in common.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub mixes: Vec<Mix>,
}

/// A language, a style or a mood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genre {
    pub title: String,
    /// What to ask YouTube Music for.
    pub page: String,
    pub choice: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineHome {
    /// Songs like the most played ones of today.
    pub popular: Vec<Track>,
    pub shelves: Vec<Shelf>,
    pub genres: Vec<Genre>,
}

/// A playlist that somebody has made on YouTube.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlinePlaylist {
    pub id: String,
    pub title: String,
    /// With everything that is not music.
    pub length: Option<usize>,
    pub artwork: Option<Artwork>,
}

/// The id of the playlist that a link leads to. Many apps add more to a link when it is shared.
pub fn playlist_id(link: &str) -> Option<String> {
    let link = link.trim();
    let id = match link.split_once("list=") {
        Some((_, rest)) => rest.split(['&', '#']).next()?,
        None => link,
    };
    let id = id.strip_prefix("VL").unwrap_or(id);
    let is_id = |sign: char| sign.is_ascii_alphanumeric() || "-_".contains(sign);
    // Albums, and playlists made by users and by YouTube Music. Likes and "Watch later" can be
    // seen only by their owner, and mixes are different for everybody.
    let is_known = ["PL", "OLAK5uy_", "RDCLAK5uy_"]
        .iter()
        .any(|start| id.starts_with(start));
    (is_known && id.len() > 12 && id.chars().all(is_id)).then(|| id.to_owned())
}

/// What `player.js` can be asked to do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum FrameCommand {
    /// `start` is in seconds.
    Load {
        video: String,
        start: f64,
    },
    Play,
    Pause,
    Seek {
        seconds: f64,
    },
    Stop,
}

/// What `player.js` reports, and about which video.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FrameMessage {
    pub video: Option<String>,
    #[serde(flatten)]
    pub event: FrameEvent,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum FrameEvent {
    /// The page has loaded and listens.
    Ready,
    /// YouTube cannot be reached.
    Unreachable,
    /// The video does not begin by itself, so the user must press play on it.
    Waiting,
    Playing,
    Paused,
    Ended,
    /// In seconds.
    Time {
        position: f64,
        duration: f64,
    },
    /// One of YouTube's error codes.
    Failed {
        code: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_playlists_are_understood() {
        let id = "PLabcdefghij-_123";
        for link in [
            format!("https://music.youtube.com/playlist?list={id}&si=shared"),
            format!("  https://www.youtube.com/playlist?list={id}#top\n"),
            format!("https://youtu.be/dQw4w9WgXcQ?list={id}"),
            format!("https://music.youtube.com/browse/VL{id}")
                .replace("https://music.youtube.com/browse/", ""),
            id.to_owned(),
        ] {
            assert_eq!(playlist_id(&link).as_deref(), Some(id), "{link}");
        }
        for link in [
            "",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/playlist?list=LL",
            "https://www.youtube.com/watch?v=a&list=RDAMVMdQw4w9WgXcQ",
            "https://www.youtube.com/playlist?list=PLabc/../../x12345",
            "PLease add this playlist",
        ] {
            assert_eq!(playlist_id(link), None, "{link}");
        }
    }
}
