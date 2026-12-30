#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
use zofio_core::{Artwork, Track};
use zofio_library::{Scan, Store, scan, scan_files};

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 9];

/// A music folder and a library that scans it.
struct Rig {
    _folder: tempfile::TempDir,
    music: PathBuf,
    artwork: PathBuf,
    store: Store,
}

impl Rig {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(folder.path()).unwrap();
        let music = base.join("Music");
        fs::create_dir(&music).unwrap();
        Self {
            _folder: folder,
            music,
            artwork: base.join("artwork"),
            store: Store::open_in_memory().unwrap(),
        }
    }

    fn add(&self, source: &str, name: &str) -> PathBuf {
        let path = self.music.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../zofio-audio/tests/fixtures");
        fs::copy(fixtures.join(source), &path).unwrap();
        path
    }

    fn scan(&mut self) -> Scan {
        self.scan_folders(&[self.music.join("")])
    }

    fn scan_folders(&mut self, folders: &[PathBuf]) -> Scan {
        let known = self.store.file_stamps().unwrap();
        self.save(scan(folders, &known, &self.artwork, |_| {}))
    }

    fn scan_files(&mut self, files: &[PathBuf]) -> Scan {
        let known = self.store.file_stamps().unwrap();
        self.save(scan_files(files, &known, &self.artwork, |_| {}))
    }

    fn save(&mut self, result: Scan) -> Scan {
        self.store
            .update_tracks(&result.changed, &result.removed)
            .unwrap();
        result
    }

    fn titles(&self) -> Vec<String> {
        let tracks = self.store.tracks().unwrap();
        let mut titles: Vec<String> = tracks.into_iter().map(|track| track.title).collect();
        titles.sort();
        titles
    }

    fn track(&self, path: &Path) -> Track {
        let tracks = self.store.tracks().unwrap();
        tracks
            .into_iter()
            .find(|track| track.path() == Some(path))
            .unwrap()
    }
}

fn write_tags(path: &Path, title: &str, pictures: &[(PictureType, MimeType, &[u8])]) {
    let kind = lofty::read_from_path(path).unwrap().primary_tag_type();
    let mut tag = Tag::new(kind);
    tag.set_title(title.to_owned());
    tag.set_artist("  শিল্পী ".to_owned());
    tag.set_album("Album".to_owned());
    tag.insert_text(ItemKey::AlbumArtist, "Various".to_owned());
    tag.set_disk(2);
    tag.set_track(7);
    for (use_as, format, data) in pictures {
        tag.push_picture(
            Picture::unchecked(data.to_vec())
                .pic_type(*use_as)
                .mime_type(format.clone())
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

/// Counts, in the order: changed, unchanged, removed, problems.
fn counts(scan: &Scan) -> [usize; 4] {
    [
        scan.changed.len(),
        scan.unchanged,
        scan.removed.len(),
        scan.problems.len(),
    ]
}

#[test]
fn tags_and_artwork_are_read_from_every_format() {
    let mut rig = Rig::new();
    let cover = (PictureType::CoverFront, MimeType::Jpeg, JPEG);
    let paths = ["a.mp3", "a.m4a", "a.flac", "a.ogg", "a.opus"].map(|name| {
        let path = rig.add(name, name);
        write_tags(&path, "গান", std::slice::from_ref(&cover));
        path
    });
    assert_eq!(counts(&rig.scan()), [5, 0, 0, 0]);
    for path in &paths {
        let track = rig.track(path);
        assert_eq!(track.title, "গান", "{path:?}");
        assert_eq!(track.artist.as_deref(), Some("শিল্পী"), "{path:?}");
        assert_eq!(track.album.as_deref(), Some("Album"), "{path:?}");
        assert_eq!(track.album_artist.as_deref(), Some("Various"), "{path:?}");
        let place = (track.disc_number, track.track_number);
        assert_eq!(place, (Some(2), Some(7)), "{path:?}");
        let length = track.duration_ms.unwrap();
        assert!((1450..1600).contains(&length), "{path:?}: {length} ms");
        let Some(Artwork::Cached { file }) = track.artwork else {
            panic!("{path:?} has no artwork");
        };
        assert_eq!(fs::read(rig.artwork.join(file)).unwrap(), JPEG);
    }
    // The same picture is stored once, with nothing left over.
    assert_eq!(fs::read_dir(&rig.artwork).unwrap().count(), 1);
}

#[test]
fn the_front_cover_is_preferred() {
    let mut rig = Rig::new();
    let path = rig.add("a.flac", "a.flac");
    let back = (PictureType::CoverBack, MimeType::Jpeg, JPEG);
    let front = (PictureType::CoverFront, MimeType::Png, PNG);
    write_tags(&path, "t", &[back, front]);
    rig.scan();
    assert!(
        matches!(rig.track(&path).artwork, Some(Artwork::Cached { file }) if file.ends_with(".png"))
    );
}

#[test]
fn only_changes_are_read_again() {
    let mut rig = Rig::new();
    let kept = rig.add("a.flac", "one.flac");
    let edited = rig.add("b.flac", "Album/two.FLAC");
    let deleted = rig.add("a.mp3", "three.mp3");
    assert_eq!(counts(&rig.scan()), [3, 0, 0, 0]);
    assert_eq!(rig.titles(), ["one", "three", "two"]);
    assert_eq!(counts(&rig.scan()), [0, 3, 0, 0]);

    write_tags(&edited, "a much longer title than before", &[]);
    fs::remove_file(&deleted).unwrap();
    rig.add("a.ogg", "four.ogg");
    let result = rig.scan();
    assert_eq!(counts(&result), [2, 1, 1, 0]);
    assert_eq!(
        rig.titles(),
        ["a much longer title than before", "four", "one"]
    );
    assert_eq!(rig.track(&kept).title, "one");
}

#[test]
fn other_files_are_left_out() {
    let mut rig = Rig::new();
    rig.add("a.mp3", "song.mp3");
    rig.add("a.mp3", ".hidden.mp3");
    rig.add("a.mp3", "._song.mp3");
    rig.add("a.mp3", ".Trash/old.mp3");
    rig.add("a.mp3", "notes.txt");
    fs::create_dir(rig.music.join("folder.mp3")).unwrap();
    // It may still play, so it is listed by its file name.
    fs::write(rig.music.join("damaged.mp3"), "not music").unwrap();
    rig.scan();
    assert_eq!(rig.titles(), ["damaged", "song"]);
}

#[test]
fn overlapping_folders_do_not_list_a_song_twice() {
    let mut rig = Rig::new();
    let song = rig.add("a.mp3", "Album/song.mp3");
    let folders = [
        rig.music.clone(),
        rig.music.join("Album"),
        rig.music.join("Album/../Album"),
    ];
    assert_eq!(counts(&rig.scan_folders(&folders)), [1, 0, 0, 0]);
    // However it is reached, it stays the same song.
    assert_eq!(counts(&rig.scan_folders(&folders[1..])), [0, 1, 0, 0]);
    assert_eq!(rig.track(&song).title, "song");
    assert_eq!(counts(&rig.scan_folders(&[])), [0, 0, 1, 0]);
}

#[cfg(unix)]
#[test]
fn links_are_followed_without_going_round_in_circles() {
    let mut rig = Rig::new();
    rig.add("a.mp3", "Album/song.mp3");
    let elsewhere = tempfile::tempdir().unwrap();
    fs::write(elsewhere.path().join("other.mp3"), "x").unwrap();
    std::os::unix::fs::symlink(&rig.music, rig.music.join("Album/loop")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), rig.music.join("linked")).unwrap();
    rig.scan();
    assert_eq!(rig.titles(), ["other", "song"]);
}

#[test]
fn a_list_of_files_can_be_scanned_instead_of_folders() {
    let mut rig = Rig::new();
    let one = rig.add("a.mp3", "one.mp3");
    let two = rig.add("b.flac", "two.flac");
    let text = rig.add("a.mp3", "notes.txt");
    rig.add("a.mp3", "not listed.mp3");

    let list = [one.clone(), one.clone(), two.clone(), text];
    assert_eq!(counts(&rig.scan_files(&list)), [2, 0, 0, 0]);
    assert_eq!(counts(&rig.scan_files(&list)), [0, 2, 0, 0]);
    assert_eq!(rig.titles(), ["one", "two"]);

    // No longer listed, or gone although it is still listed.
    assert_eq!(
        counts(&rig.scan_files(std::slice::from_ref(&two))),
        [0, 1, 1, 0]
    );
    fs::remove_file(&two).unwrap();
    assert_eq!(counts(&rig.scan_files(&[one, two])), [1, 0, 1, 0]);
}

#[test]
fn an_unplugged_drive_keeps_its_songs() {
    let mut rig = Rig::new();
    let drive = rig.music.join("Drive");
    rig.add("a.mp3", "Drive/song.mp3");
    rig.add("a.mp3", "Local/here.mp3");
    let folders = [drive.clone(), rig.music.join("Local")];
    assert_eq!(counts(&rig.scan_folders(&folders)), [2, 0, 0, 0]);
    fs::rename(&drive, rig.music.join("Away")).unwrap();
    let result = rig.scan_folders(&folders);
    assert_eq!(counts(&result), [0, 1, 0, 1]);
    assert_eq!(result.problems[0].path, drive);
    assert_eq!(rig.titles(), ["here", "song"]);
}

#[cfg(unix)]
#[test]
fn a_folder_without_permission_keeps_its_songs() {
    use std::os::unix::fs::PermissionsExt;
    let mut rig = Rig::new();
    rig.add("a.mp3", "Private/song.mp3");
    rig.scan();
    let private = rig.music.join("Private");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).unwrap();
    // The system administrator can read everything, so there is nothing to test then.
    let blocked = fs::read_dir(&private).is_err();
    let result = rig.scan();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert_eq!(counts(&result), [0, 0, 0, 1]);
    }
    assert_eq!(rig.titles(), ["song"]);
}
