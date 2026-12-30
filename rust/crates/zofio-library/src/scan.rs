use std::collections::{HashMap, HashSet};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::{Accessor, ItemKey};
use walkdir::{DirEntry, WalkDir};
use zofio_core::{Artwork, Source, Track, TrackKey};

use crate::{FileStamp, IndexedTrack};

/// Every type that the audio engine can play.
const EXTENSIONS: &[&str] = &[
    "aac", "aif", "aiff", "flac", "m4a", "m4b", "mp3", "mp4", "oga", "ogg", "opus", "wav",
];

/// What changed since the last scan. Pass it to [`crate::Store::update_tracks`].
#[derive(Debug, Default)]
pub struct Scan {
    /// New and modified songs.
    pub changed: Vec<IndexedTrack>,
    /// Songs that are gone, or no longer in any scanned folder.
    pub removed: Vec<TrackKey>,
    pub unchanged: usize,
    /// Folders and files that could not be read. Songs already known there are kept, so
    /// that unplugging a drive does not empty the library.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub reason: String,
}

/// Looks for songs in `folders` and everything inside them.
///
/// Only files whose stamp differs from `known` are opened. Pictures are saved in
/// `artwork_folder`. `progress` receives the number of songs found so far.
pub fn scan(
    folders: &[PathBuf],
    known: &HashMap<TrackKey, FileStamp>,
    artwork_folder: &Path,
    progress: impl FnMut(usize),
) -> Scan {
    let mut scanner = Scanner::new(known, artwork_folder, progress);
    for folder in folders {
        // Real paths give each file one identity, however it was reached.
        let root = match fs::canonicalize(folder) {
            Ok(root) => root,
            Err(error) => {
                scanner.result.add_problem(folder, &error);
                continue;
            }
        };
        let entries = WalkDir::new(root)
            .follow_links(true)
            .into_iter()
            .filter_entry(|entry| entry.depth() == 0 || !is_hidden(entry));
        for entry in entries {
            match entry {
                Ok(entry) if entry.file_type().is_file() => scanner.add(entry.path()),
                Ok(_) => {}
                Err(error) => {
                    let path = error.path().unwrap_or(folder).to_owned();
                    scanner.result.add_problem(&path, &error);
                }
            }
        }
    }
    scanner.finish()
}

/// Like [`scan`], for systems that already know where all songs are, such as phones. Their
/// list can be behind, so files that are gone are not a problem.
pub fn scan_files(
    files: &[PathBuf],
    known: &HashMap<TrackKey, FileStamp>,
    artwork_folder: &Path,
    progress: impl FnMut(usize),
) -> Scan {
    let mut scanner = Scanner::new(known, artwork_folder, progress);
    for file in files.iter().filter(|file| file.exists()) {
        scanner.add(file);
    }
    scanner.finish()
}

struct Scanner<'a, F> {
    known: &'a HashMap<TrackKey, FileStamp>,
    artwork_folder: &'a Path,
    progress: F,
    seen: HashSet<TrackKey>,
    result: Scan,
}

impl<'a, F: FnMut(usize)> Scanner<'a, F> {
    fn new(known: &'a HashMap<TrackKey, FileStamp>, artwork_folder: &'a Path, progress: F) -> Self {
        Self {
            known,
            artwork_folder,
            progress,
            seen: HashSet::new(),
            result: Scan::default(),
        }
    }

    /// Ignores files that are not songs.
    fn add(&mut self, file: &Path) {
        if !is_song(file) {
            return;
        }
        let (path, stamp) = match identify(file) {
            Ok(found) => found,
            Err(error) => return self.result.add_problem(file, &error),
        };
        let track = Track::new(Source::File { path: path.clone() }, "");
        let key = track.key();
        if !self.seen.insert(key.clone()) {
            return;
        }
        if self.known.get(&key) == Some(&stamp) {
            self.result.unchanged += 1;
        } else {
            let track = read_tags(track, Path::new(&path), self.artwork_folder);
            self.result.changed.push(IndexedTrack {
                track,
                stamp: Some(stamp),
            });
        }
        (self.progress)(self.seen.len());
    }

    fn finish(self) -> Scan {
        let Self {
            known,
            seen,
            mut result,
            ..
        } = self;
        result.removed = known
            .keys()
            .filter(|key| !seen.contains(*key))
            .filter(|key| {
                let path = key.as_str().strip_prefix("file:").map(Path::new);
                // Only files are found by scanning, so leave everything else alone.
                path.is_some_and(|path| {
                    !result
                        .problems
                        .iter()
                        .any(|problem| path.starts_with(&problem.path))
                })
            })
            .cloned()
            .collect();
        result.removed.sort_unstable();
        result
    }
}

impl Scan {
    fn add_problem(&mut self, path: &Path, error: &dyn std::fmt::Display) {
        self.problems.push(Problem {
            path: path.to_owned(),
            reason: error.to_string(),
        });
    }
}

/// Also covers the `._` files that macOS leaves on other systems' drives.
fn is_hidden(entry: &DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().starts_with(b".")
}

fn is_song(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(extension)))
}

/// The file's one true path, and its stamp.
fn identify(file: &Path) -> io::Result<(String, FileStamp)> {
    let path = fs::canonicalize(file)?;
    let stamp = stamp(&fs::metadata(&path)?)?;
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|_| io::Error::other("the file name is not valid text"))?;
    Ok((path, stamp))
}

fn stamp(metadata: &Metadata) -> io::Result<FileStamp> {
    let modified = metadata.modified()?;
    let millis = |duration: std::time::Duration| duration.as_millis() as i64;
    Ok(FileStamp {
        size_bytes: metadata.len() as i64,
        modified_ms: match modified.duration_since(UNIX_EPOCH) {
            Ok(after) => millis(after),
            Err(before) => -millis(before.duration()),
        },
    })
}

/// Fills in what the file says about itself. A song with damaged tags may still play, so
/// it is listed under its file name.
fn read_tags(mut track: Track, path: &Path, artwork_folder: &Path) -> Track {
    if let Ok(file) = lofty::read_from_path(path) {
        // The format's usual tag first, then any others it has.
        let tags = || file.primary_tag().into_iter().chain(file.tags());
        let text = |value: Option<std::borrow::Cow<'_, str>>| {
            value
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        track.title = tags().find_map(|tag| text(tag.title())).unwrap_or_default();
        track.artist = tags().find_map(|tag| text(tag.artist()));
        track.album = tags().find_map(|tag| text(tag.album()));
        track.album_artist =
            tags().find_map(|tag| text(tag.get_string(ItemKey::AlbumArtist).map(Into::into)));
        track.disc_number = tags().find_map(|tag| tag.disk()).filter(|&disc| disc > 0);
        track.track_number = tags()
            .find_map(|tag| tag.track())
            .filter(|&place| place > 0);
        let millis = file.properties().duration().as_millis() as u64;
        track.duration_ms = (millis > 0).then_some(millis);

        let pictures = || tags().flat_map(|tag| tag.pictures());
        let picture = pictures()
            .find(|picture| picture.pic_type() == PictureType::CoverFront)
            .or_else(|| pictures().next());
        track.artwork = picture
            // The song matters more than its picture, so a failure here is not a problem.
            .and_then(|picture| save_picture(picture.data(), artwork_folder).ok()?)
            .map(|file| Artwork::Cached { file });
    }
    if track.title.is_empty() {
        track.title = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    track
}

/// Saves a picture under a name made from its content, so that an album's songs share one
/// file. Returns `None` for unknown picture formats.
fn save_picture(data: &[u8], folder: &Path) -> io::Result<Option<String>> {
    let extension = match data {
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "webp",
        _ => return Ok(None),
    };
    let name = format!("{:032x}.{extension}", content_hash(data));
    let path = folder.join(&name);
    if !path.exists() {
        fs::create_dir_all(folder)?;
        // Written under another name first, so that a crash cannot leave half a picture.
        let partial = folder.join(format!("{name}.{}.partial", std::process::id()));
        fs::write(&partial, data)?;
        fs::rename(&partial, &path)?;
    }
    Ok(Some(name))
}

/// 128-bit FNV-1a. The standard library's hash may change between Rust versions.
fn content_hash(data: &[u8]) -> u128 {
    data.iter()
        .fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d, |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        })
}
