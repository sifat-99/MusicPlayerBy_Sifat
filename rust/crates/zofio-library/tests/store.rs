use rusqlite::Connection;
use zofio_core::{AppMode, Artwork, Favorites, Settings, Source, Track};
use zofio_library::{FileStamp, IndexedTrack, Store, StoreError};

fn file(path: &str) -> Track {
    Track::new(Source::File { path: path.into() }, "title")
}

fn indexed(path: &str, modified_ms: i64) -> IndexedTrack {
    IndexedTrack {
        track: file(path),
        stamp: Some(FileStamp {
            size_bytes: 5_000_000_000,
            modified_ms,
        }),
    }
}

#[test]
fn everything_survives_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("zofio.db");
    let settings = Settings {
        mode: Some(AppMode::Offline),
        accent_color: 0x12_34_56,
        font_scale: 1.2,
        min_duration_secs: 30,
        ignored_paths: vec!["/গান".into()],
        music_paths: vec!["/b".into(), "/a".into()],
    };
    let mut online = Track::new(
        Source::Online {
            video_id: "dQw4w9WgXcQ".into(),
        },
        "It's \"quoted\"",
    );
    online.artwork = Some(Artwork::Url {
        url: "https://example.com/a.jpg".into(),
    });
    let media = Track::new(
        Source::MediaStore {
            id: i64::MAX,
            path: None,
        },
        "m",
    );
    let favorites = Favorites::new([online, file("/z.mp3"), media]);
    {
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.settings().unwrap(), Settings::default());
        store.save_settings(&settings).unwrap();
        store.save_favorites(&favorites).unwrap();
        store.update_tracks(&[indexed("/z.mp3", 1)], &[]).unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.settings().unwrap(), settings);
    assert_eq!(store.favorites().unwrap(), favorites);
    assert_eq!(store.tracks().unwrap(), [file("/z.mp3")]);
}

#[test]
fn a_rescan_updates_and_removes_tracks() {
    let mut store = Store::open_in_memory().unwrap();
    let unstamped = IndexedTrack {
        track: file("/c"),
        stamp: None,
    };
    store
        .update_tracks(&[indexed("/a", 1), indexed("/b", 1), unstamped], &[])
        .unwrap();
    store
        .update_tracks(
            &[indexed("/b", 2)],
            &[file("/a").key(), file("/gone").key()],
        )
        .unwrap();

    assert_eq!(store.tracks().unwrap(), [file("/b"), file("/c")]);
    let stamps = store.file_stamps().unwrap();
    assert_eq!(stamps.len(), 1);
    assert_eq!(stamps[&file("/b").key()], indexed("/b", 2).stamp.unwrap());
}

#[test]
fn removing_a_favorite_is_saved() {
    let mut store = Store::open_in_memory().unwrap();
    let mut favorites = Favorites::new([file("/a"), file("/b")]);
    store.save_favorites(&favorites).unwrap();
    favorites.toggle(&file("/a"));
    store.save_favorites(&favorites).unwrap();
    assert_eq!(store.favorites().unwrap().tracks(), [file("/b")]);
}

#[test]
fn a_database_from_a_newer_app_is_left_untouched() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("zofio.db");
    drop(Store::open(&path).unwrap());
    let raw = Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", 99).unwrap();

    assert!(matches!(
        Store::open(&path),
        Err(StoreError::TooNew { found: 99, .. })
    ));
    let version: i64 = raw
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 99);
}
