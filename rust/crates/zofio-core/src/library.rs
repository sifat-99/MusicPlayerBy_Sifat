//! Read-only views of the library. Nothing here can change the play queue.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{Settings, Track, folder};

/// Tracks allowed by the user's ignored folders and minimum duration.
pub fn visible<'a>(tracks: &'a [Track], settings: &Settings) -> Vec<&'a Track> {
    let min_ms = u64::from(settings.min_duration_secs) * 1000;
    tracks
        .iter()
        // An unknown length is not a short length, so those tracks stay visible.
        .filter(|track| track.duration_ms.is_none_or(|ms| ms >= min_ms))
        .filter(|track| !is_ignored(track, &settings.ignored_paths))
        .collect()
}

fn is_ignored(track: &Track, ignored: &[String]) -> bool {
    track.folder().is_some_and(|inside| {
        ignored
            .iter()
            .any(|ignored| folder::contains(ignored, inside))
    })
}

/// Case-insensitive search over title, artist and album. A blank query matches everything.
pub fn search<'a>(tracks: &[&'a Track], query: &str) -> Vec<&'a Track> {
    let query = query.trim().to_lowercase();
    let matches = |text: &str| text.to_lowercase().contains(&query);
    tracks
        .iter()
        .copied()
        .filter(|track| {
            matches(&track.title)
                || track.artist.as_deref().is_some_and(matches)
                || track.album.as_deref().is_some_and(matches)
        })
        .collect()
}

/// Sorts by title: A to Z, then everything else, matching the A-Z bar.
pub fn sort_by_title(tracks: &mut [&Track]) {
    tracks.sort_by_cached_key(|track| {
        let letter = index_letter(&track.title);
        (
            letter == '#',
            letter,
            track.title.trim_start().to_lowercase(),
            track.key(),
        )
    });
}

/// The A-Z bar entry for a title: its first letter, or `#`.
pub fn index_letter(title: &str) -> char {
    match title.trim_start().chars().next() {
        Some(first) if first.is_ascii_alphabetic() => first.to_ascii_uppercase(),
        _ => '#',
    }
}

/// Position of the first track for each A-Z bar entry. Expects [`sort_by_title`] order.
pub fn letter_positions(sorted: &[&Track]) -> Vec<(char, usize)> {
    let mut positions: Vec<(char, usize)> = Vec::new();
    for (index, track) in sorted.iter().enumerate() {
        let letter = index_letter(&track.title);
        if positions.last().is_none_or(|&(last, _)| last != letter) {
            positions.push((letter, index));
        }
    }
    positions
}

/// Groups tracks by the folder that contains them. Tracks without a path are left out.
pub fn by_folder<'a>(tracks: &[&'a Track]) -> BTreeMap<&'a str, Vec<&'a Track>> {
    let mut folders: BTreeMap<&str, Vec<&Track>> = BTreeMap::new();
    for &track in tracks {
        if let Some(folder) = track.folder() {
            folders.entry(folder).or_default().push(track);
        }
    }
    for tracks in folders.values_mut() {
        tracks.sort_by(|a, b| compare_paths(a, b));
    }
    folders
}

/// Groups tracks by artist, ignoring capitals. Tracks without an artist come under `None`.
pub fn by_artist<'a>(tracks: &[&'a Track]) -> Vec<(Option<&'a str>, Vec<&'a Track>)> {
    let mut artists: BTreeMap<(bool, String), Vec<&Track>> = BTreeMap::new();
    for &track in tracks {
        let name = track.artist.as_deref().unwrap_or_default().to_lowercase();
        artists
            .entry((track.artist.is_none(), name))
            .or_default()
            .push(track);
    }
    artists
        .into_values()
        .map(|mut tracks| {
            sort_by_title(&mut tracks);
            (tracks[0].artist.as_deref(), tracks)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album<'a> {
    pub title: &'a str,
    /// `None` when the songs have different artists and no album artist is given.
    pub artist: Option<&'a str>,
    /// In disc and track order.
    pub tracks: Vec<&'a Track>,
}

/// Groups tracks by album, sorted by title. Tracks without an album are left out.
///
/// Albums with the same title are told apart by album artist or, without one, by folder.
pub fn by_album<'a>(tracks: &[&'a Track]) -> Vec<Album<'a>> {
    let mut albums: BTreeMap<(String, String), Vec<&Track>> = BTreeMap::new();
    for &track in tracks {
        let Some(title) = &track.album else { continue };
        let owner = match &track.album_artist {
            Some(artist) => format!("artist:{}", artist.to_lowercase()),
            None => format!("folder:{}", track.folder().unwrap_or_default()),
        };
        albums
            .entry((title.to_lowercase(), owner))
            .or_default()
            .push(track);
    }
    albums
        .into_values()
        .map(|mut tracks| {
            tracks.sort_by(|a, b| {
                let order = |track: &Track| {
                    (
                        track.disc_number.unwrap_or(1),
                        track.track_number.unwrap_or(u32::MAX),
                    )
                };
                order(a).cmp(&order(b)).then_with(|| compare_paths(a, b))
            });
            let first = tracks[0];
            let artist = first.album_artist.as_deref().or_else(|| {
                let artist = first.artist.as_deref()?;
                tracks
                    .iter()
                    .all(|track| track.artist.as_deref() == Some(artist))
                    .then_some(artist)
            });
            Album {
                title: first.album.as_deref().unwrap_or_default(),
                artist,
                tracks,
            }
        })
        .collect()
}

/// Up to `count` different tracks in random order.
///
/// Each track draws its own place, so the same seed gives the same picks when other tracks
/// come and go.
pub fn quick_picks<'a>(tracks: &[&'a Track], count: usize, seed: u64) -> Vec<&'a Track> {
    let mut picks = tracks.to_vec();
    picks.sort_by_cached_key(|track| {
        let mut hasher = DefaultHasher::new();
        (seed, track.key()).hash(&mut hasher);
        hasher.finish()
    });
    picks.truncate(count);
    picks
}

fn compare_paths(a: &Track, b: &Track) -> Ordering {
    a.path().cmp(&b.path())
}
