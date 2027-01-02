use rusqlite::Connection;
use std::collections::HashMap;
use zofio_core::{AppMode, Artwork, Favorites, Queue, Session, Settings, Source, Track};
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
        music_videos: true,
        cover_colors: false,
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
fn what_was_playing_is_saved_in_small_steps() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("zofio.db");
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.session().unwrap(), None);
    store.save_progress(1, 5).unwrap();
    assert_eq!(store.session().unwrap(), None);

    let mut queue = Queue::default();
    queue.play(vec![file("/a.mp3"), file("/b.mp3")], 0, 1);
    let session = Session {
        queue,
        position_ms: 1000,
        duration_ms: Some(9000),
        speed: 1.25,
        pitch: 1.0,
    };
    store.save_session(Some(&session)).unwrap();
    store.save_progress(1, 2000).unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let saved = store.session().unwrap().unwrap();
    assert_eq!(saved.queue.current(), Some(&file("/b.mp3")));
    assert_eq!((saved.position_ms, saved.speed), (2000, 1.25));
    store.save_session(None).unwrap();
    assert_eq!(store.session().unwrap(), None);
}

#[test]
fn played_songs_are_listed_once_and_newest_first() {
    let mut store = Store::open_in_memory().unwrap();
    for path in ["/a.mp3", "/b.mp3", "/c.mp3", "/a.mp3"] {
        store.add_to_history(&file(path)).unwrap();
    }
    let recent = store.recent(2).unwrap();
    assert_eq!(recent, [file("/a.mp3"), file("/c.mp3")]);
    for number in 0..520 {
        store
            .add_to_history(&file(&format!("/{number}.mp3")))
            .unwrap();
    }
    assert_eq!(store.recent(9999).unwrap().len(), 500);
}

#[test]
fn playlists_can_be_made_changed_and_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    store.add_playlist("Rain", &[file("/a.mp3")], None).unwrap();
    store.add_playlist("Road", &[], Some("PLroad")).unwrap();
    let mut rain = store.playlists().unwrap().remove(0);
    rain.name = "Storm".to_owned();
    rain.tracks.push(file("/b.mp3"));
    store.save_playlist(&rain).unwrap();
    let all = store.playlists().unwrap();
    assert_eq!((&all[0], all[1].name.as_str()), (&rain, "Road"));
    assert_eq!(all[1].online_id.as_deref(), Some("PLroad"));
    store.delete_playlist(rain.id).unwrap();
    store.save_playlist(&rain).unwrap();
    assert_eq!(store.playlists().unwrap().len(), 1, "deleted for good");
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

#[test]
fn a_database_from_the_first_version_keeps_its_data() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("zofio.db");
    let mut favorites = Favorites::default();
    favorites.toggle(&file("/a.mp3"));
    let settings = Settings {
        font_scale: 1.2,
        ..Settings::default()
    };
    let mut store = Store::open(&path).unwrap();
    store.save_settings(&settings).unwrap();
    store.save_favorites(&favorites).unwrap();
    drop(store);
    // What later versions of the database added.
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE session; DROP TABLE history; DROP TABLE playlists;
             DROP TABLE song_versions;
             DELETE FROM settings WHERE name IN ('music_videos', 'cover_colors');
             PRAGMA user_version = 1;",
        )
        .unwrap();

    let store = Store::open(&path).unwrap();
    assert_eq!(store.settings().unwrap(), settings);
    assert_eq!(store.favorites().unwrap(), favorites);
    assert_eq!(store.session().unwrap(), None);
    assert!(store.playlists().unwrap().is_empty());
    assert!(store.recent(5).unwrap().is_empty());
}

#[test]
fn a_database_from_the_previous_version_keeps_its_playlists() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("zofio.db");
    let mut store = Store::open(&path).unwrap();
    store.add_playlist("Rain", &[file("/a.mp3")], None).unwrap();
    let playlists = store.playlists().unwrap();
    drop(store);
    // What version 3 of the database added.
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "ALTER TABLE playlists DROP COLUMN online_id;
             DROP TABLE song_versions;
             PRAGMA user_version = 2;",
        )
        .unwrap();

    let store = Store::open(&path).unwrap();
    assert_eq!(store.playlists().unwrap(), playlists);
}

#[test]
fn the_songs_played_most_come_first() {
    let mut store = Store::open_in_memory().unwrap();
    for path in ["/a.mp3", "/b.mp3", "/a.mp3", "/c.mp3"] {
        store.add_to_history(&file(path)).unwrap();
    }
    let most = store.most_played(2).unwrap();
    assert_eq!(most, [file("/a.mp3"), file("/c.mp3")]);
}

#[test]
fn songs_of_videos_are_remembered() {
    let mut store = Store::open_in_memory().unwrap();
    let first = HashMap::from([
        ("one".to_owned(), None),
        ("two".to_owned(), Some(file("/b.mp3"))),
    ]);
    store.add_song_versions(&first).unwrap();
    let second = HashMap::from([("one".to_owned(), Some(file("/a.mp3")))]);
    store.add_song_versions(&second).unwrap();
    let all = store.song_versions().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all["one"], Some(file("/a.mp3")));
    assert_eq!(all["two"], Some(file("/b.mp3")));
}
