use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::folder;

/// Where a track is played from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A file found by scanning folders.
    File { path: String },
    /// An entry in Android's MediaStore. The path is only used for grouping and ignore rules.
    MediaStore { id: i64, path: Option<String> },
    /// A YouTube video.
    Online { video_id: String },
    /// A radio station.
    Station { url: String },
}

/// Stable identity of a track, safe to store in the database.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TrackKey(String);

impl TrackKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for TrackKey {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for TrackKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a track's picture comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Artwork {
    Url {
        url: String,
    },
    /// The name of a file in the app's artwork folder.
    Cached {
        file: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub source: Source,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Set when an album has a different artist on some of its songs.
    #[serde(default)]
    pub album_artist: Option<String>,
    #[serde(default)]
    pub disc_number: Option<u32>,
    #[serde(default)]
    pub track_number: Option<u32>,
    /// `None` when the length is not known yet. Never use 0 for "unknown".
    pub duration_ms: Option<u64>,
    pub artwork: Option<Artwork>,
}

impl Track {
    pub fn new(source: Source, title: impl Into<String>) -> Self {
        Self {
            source,
            title: title.into(),
            artist: None,
            album: None,
            album_artist: None,
            disc_number: None,
            track_number: None,
            duration_ms: None,
            artwork: None,
        }
    }

    pub fn key(&self) -> TrackKey {
        TrackKey(match &self.source {
            Source::File { path } => format!("file:{path}"),
            Source::MediaStore { id, .. } => format!("media:{id}"),
            Source::Online { video_id } => format!("yt:{video_id}"),
            Source::Station { url } => format!("radio:{url}"),
        })
    }

    /// Whether YouTube's player plays it, and not the app itself.
    pub fn is_online(&self) -> bool {
        matches!(self.source, Source::Online { .. })
    }

    pub fn is_station(&self) -> bool {
        matches!(self.source, Source::Station { .. })
    }

    /// Whether both can be in one queue.
    pub fn goes_with(&self, other: &Self) -> bool {
        (self.is_online(), self.is_station()) == (other.is_online(), other.is_station())
    }

    pub fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::File { path } => Some(Path::new(path)),
            Source::MediaStore { path, .. } => path.as_deref().map(Path::new),
            Source::Online { .. } | Source::Station { .. } => None,
        }
    }

    /// The folder that contains the file.
    pub fn folder(&self) -> Option<&str> {
        folder::parent(self.path()?.to_str()?)
    }
}
