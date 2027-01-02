//! Tests named `bug_N` cover the numbered bugs in RUST_MIGRATION_PLAN.md.

use zofio_core::filename::download_name;
use zofio_core::library::{
    by_album, by_artist, by_folder, letter_positions, quick_picks, search, sort_by_title, visible,
};
use zofio_core::{AppVersion, Favorites, Queue, Repeat, Settings, Source, Track, folder};

fn file(path: &str, title: &str) -> Track {
    Track::new(Source::File { path: path.into() }, title)
}

fn online(id: &str) -> Track {
    Track::new(
        Source::Online {
            video_id: id.into(),
        },
        id,
    )
}

fn numbered(count: usize) -> Vec<Track> {
    (0..count)
        .map(|i| file(&format!("/m/{i}.mp3"), &i.to_string()))
        .collect()
}

fn titles<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> Vec<&'a str> {
    tracks.into_iter().map(|t| t.title.as_str()).collect()
}

fn version(text: &str) -> AppVersion {
    text.parse().expect("a valid version")
}

// --- Queue ---

#[test]
fn queue_moves_and_stops_at_both_ends() {
    let mut queue = Queue::default();
    assert_eq!(queue.advance(), None);
    assert_eq!(queue.go_back(), None);

    queue.play(numbered(3), 1, 0);
    assert_eq!(queue.current().unwrap().title, "1");
    assert_eq!(queue.peek_next().unwrap().title, "2");
    assert_eq!(queue.advance().unwrap().title, "2");
    assert_eq!(queue.advance(), None);
    assert_eq!(queue.current().unwrap().title, "2", "stays on the last");
    queue.jump_to(0);
    assert_eq!(queue.go_back(), None);
    assert_eq!(queue.current().unwrap().title, "0", "stays on the first");
}

#[test]
fn out_of_range_requests_change_nothing() {
    let mut queue = Queue::default();
    queue.play(numbered(3), 1, 0);
    let before = queue.clone();
    assert_eq!(queue.play(numbered(2), 2, 0), None);
    assert_eq!(queue.play(vec![], 0, 0), None);
    assert_eq!(queue.jump_to(3), None);
    assert_eq!(queue, before);
}

#[test]
fn shuffle_keeps_the_current_track_and_plays_each_track_once() {
    for seed in 0..50 {
        for start in 0..10 {
            let mut queue = Queue::default();
            queue.play(numbered(10), start, 0);
            queue.set_shuffle(true, seed);
            assert_eq!(queue.current_index(), Some(start));

            let mut played = vec![start];
            while queue.advance().is_some() {
                played.push(queue.current_index().unwrap());
            }
            played.sort_unstable();
            assert_eq!(played, (0..10).collect::<Vec<_>>());
        }
    }
}

#[test]
fn shuffle_really_changes_the_order_and_can_be_undone() {
    let mut queue = Queue::default();
    queue.play(numbered(20), 5, 0);
    queue.set_shuffle(true, 7);
    let shuffled = titles(queue.upcoming()).join(",");
    assert_ne!(shuffled, titles(&numbered(20)[6..]).join(","));

    queue.set_shuffle(true, 8);
    assert_eq!(titles(queue.upcoming()).join(","), shuffled, "no reshuffle");

    queue.advance();
    let current = queue.current_index().unwrap();
    queue.set_shuffle(false, 0);
    assert_eq!(queue.current_index(), Some(current));
    assert_eq!(
        titles(queue.upcoming()),
        titles(&numbered(20)[current + 1..])
    );
}

#[test]
fn repeating_goes_on_after_the_end() {
    let mut queue = Queue::default();
    queue.set_repeat(Repeat::All);
    assert_eq!(queue.upcoming().count(), 0);
    assert_eq!(queue.advance(), None);
    assert_eq!(queue.go_back(), None);
    queue.play(numbered(3), 2, 1);
    assert_eq!(titles(queue.upcoming().take(4)), ["0", "1", "2", "0"]);
    assert_eq!(queue.follow().unwrap().title, "0");
    assert_eq!(queue.go_back().unwrap().title, "2");

    queue.set_repeat(Repeat::One);
    assert_eq!(titles(queue.upcoming().take(2)), ["2", "2"]);
    assert_eq!(queue.follow().unwrap().title, "2");
    assert_eq!(queue.advance().unwrap().title, "0", "the user can move on");
}

#[test]
fn songs_can_be_added_and_taken_out() {
    for shuffle in [false, true] {
        let mut queue = Queue::default();
        queue.set_shuffle(shuffle, 1);
        queue.play(numbered(5), 2, 1);
        queue.insert_next(vec![file("/x.mp3", "x"), file("/y.mp3", "y")]);
        queue.append(vec![file("/z.mp3", "z")], 1);
        assert_eq!(queue.current().unwrap().title, "2");
        assert_eq!(titles(queue.upcoming().take(2)), ["x", "y"]);
        assert_eq!(titles(queue.upcoming()).last(), Some(&"z"));

        let find = |queue: &Queue, title: &str| {
            let found = queue.play_order().find(|(_, track)| track.title == title);
            found.map(|(index, _)| index)
        };
        assert!(!queue.remove(find(&queue, "2").unwrap()), "it plays");
        assert!(!queue.remove(99));
        for title in ["x", "0", "4"] {
            assert!(queue.remove(find(&queue, title).unwrap()));
            assert_eq!(queue.current().unwrap().title, "2");
            assert_eq!(find(&queue, title), None);
        }
        assert_eq!(queue.peek_next().unwrap().title, "y");
        assert_eq!(queue.tracks().len(), 5);
        queue.set_shuffle(false, 1);
        assert_eq!(titles(queue.tracks()), ["1", "2", "y", "3", "z"]);
        assert_eq!(titles(queue.upcoming()), ["y", "3", "z"]);
    }
    let mut queue = Queue::default();
    queue.insert_next(numbered(2));
    assert_eq!(queue.current().unwrap().title, "0");
}

#[test]
fn a_saved_queue_is_the_same_and_a_damaged_one_is_refused() {
    let mut queue = Queue::default();
    queue.set_shuffle(true, 7);
    queue.play(numbered(6), 3, 7);
    queue.advance();
    queue.set_repeat(Repeat::All);
    let saved = serde_json::to_value(&queue).unwrap();
    assert_eq!(
        serde_json::from_value::<Queue>(saved.clone()).unwrap(),
        queue
    );
    let empty = serde_json::to_value(Queue::default()).unwrap();
    assert!(serde_json::from_value::<Queue>(empty).is_ok());
    for (part, value) in [
        ("order", serde_json::json!([0, 1, 2, 3, 4, 4])),
        ("order", serde_json::json!([0, 1])),
        ("position", serde_json::json!(6)),
    ] {
        let mut damaged = saved.clone();
        damaged[part] = value;
        assert!(serde_json::from_value::<Queue>(damaged).is_err(), "{part}");
    }
}

#[test]
fn clearing_keeps_the_shuffle_choice() {
    let mut queue = Queue::default();
    queue.set_shuffle(true, 1);
    queue.play(numbered(5), 3, 1);
    assert_eq!(queue.current_index(), Some(3));
    queue.clear();
    assert_eq!(queue.current(), None);
    assert_eq!(queue.upcoming().count(), 0);
    assert!(queue.is_shuffled());
}

#[test]
fn bug_2_and_6_search_and_settings_leave_playback_alone() {
    let library = numbered(5);
    let mut queue = Queue::default();
    queue.play(vec![online("stream")], 0, 0);
    let before = queue.clone();

    let settings = Settings {
        min_duration_secs: 60,
        ignored_paths: vec!["/m".into()],
        ..Settings::default()
    };
    assert!(visible(&library, &settings).is_empty());
    let all = visible(&library, &Settings::default());
    assert_eq!(titles(search(&all, "3")), ["3"]);

    assert_eq!(queue, before);
    assert_eq!(all.len(), 5, "a search does not narrow other views");
}

// --- Library views ---

#[test]
fn bug_5_minimum_duration_keeps_tracks_of_unknown_length() {
    let mut tracks = numbered(4);
    tracks[0].duration_ms = Some(29_999);
    tracks[1].duration_ms = Some(30_000);
    tracks[2].duration_ms = Some(90_000);
    let settings = Settings {
        min_duration_secs: 30,
        ..Settings::default()
    };
    assert_eq!(titles(visible(&tracks, &settings)), ["1", "2", "3"]);
}

#[test]
fn ignored_folders_match_whole_names_only() {
    let tracks = [
        file("/Music/Pop/a.mp3", "in"),
        file("/Music/Pop/sub/b.mp3", "nested"),
        file("/Music/Popular/c.mp3", "similar"),
        online("stream"),
    ];
    for folder in ["/Music/Pop", "/Music/Pop/"] {
        let settings = Settings {
            ignored_paths: vec![folder.into()],
            ..Settings::default()
        };
        assert_eq!(titles(visible(&tracks, &settings)), ["similar", "stream"]);
    }
}

#[test]
fn search_covers_title_artist_and_album_in_any_script() {
    let mut tracks = [
        file("/1", "Shada Kalo"),
        file("/2", "আমার সোনার বাংলা"),
        file("/3", "x"),
    ];
    tracks[0].artist = Some("Björk".into());
    tracks[2].album = Some("Best OF".into());
    let all: Vec<&Track> = tracks.iter().collect();
    assert_eq!(titles(search(&all, " KALO ")), ["Shada Kalo"]);
    assert_eq!(titles(search(&all, "BJÖRK")), ["Shada Kalo"]);
    assert_eq!(titles(search(&all, "সোনার")), ["আমার সোনার বাংলা"]);
    assert_eq!(titles(search(&all, "best of")), ["x"]);
    assert_eq!(search(&all, "  ").len(), 3);
    assert!(search(&all, "zzz").is_empty());
}

#[test]
fn a_to_z_order_matches_the_letter_bar() {
    let tracks = [
        file("/1", "banana"),
        file("/2", "99 Problems"),
        file("/3", "Apple"),
        file("/4", "বাংলা"),
        file("/5", "  avocado"),
        file("/6", ""),
    ];
    let mut sorted: Vec<&Track> = tracks.iter().collect();
    sort_by_title(&mut sorted);
    assert_eq!(
        titles(sorted.iter().copied()),
        ["Apple", "  avocado", "banana", "", "99 Problems", "বাংলা"]
    );
    assert_eq!(letter_positions(&sorted), [('A', 0), ('B', 2), ('#', 3)]);
}

#[test]
fn folders_with_the_same_name_stay_separate() {
    let tracks = [
        file("/a/Rock/2.mp3", "2"),
        file("/b/Rock/3.mp3", "3"),
        file("/a/Rock/1.mp3", "1"),
        online("stream"),
    ];
    let folders = by_folder(&tracks.iter().collect::<Vec<_>>());
    assert_eq!(folders.len(), 2);
    assert_eq!(titles(folders["/a/Rock"].iter().copied()), ["1", "2"]);
}

#[test]
fn windows_paths_work_on_every_system() {
    // The second form is the one that Windows gives for a full path.
    for drive in [r"C:", r"\\?\C:"] {
        let path = |rest: &str| format!(r"{drive}\{rest}");
        let tracks = [
            file(&path(r"Music\Pop\a.mp3"), "a"),
            file(&path(r"Music\Popular\b.mp3"), "b"),
            file(&path("c.mp3"), "c"),
        ];
        let all: Vec<&Track> = tracks.iter().collect();
        assert_eq!(
            by_folder(&all).into_keys().collect::<Vec<_>>(),
            [path(""), path(r"Music\Pop"), path(r"Music\Popular")]
        );
        let settings = Settings {
            ignored_paths: vec![path(r"Music\Pop")],
            ..Settings::default()
        };
        assert_eq!(titles(visible(&tracks, &settings)), ["b", "c"]);
        assert_eq!(folder::name(&path(r"Music\Pop")), "Pop");
        assert_eq!(folder::readable(&path("Music")), r"C:\Music");
    }
    assert_eq!(folder::readable(r"\\?\UNC\nas\Songs"), r"\\nas\Songs");
    // Elsewhere, a name can contain a backslash.
    assert_eq!(folder::parent(r"/Music/AC\DC.mp3"), Some("/Music"));
    assert_eq!(folder::parent("/a.mp3"), Some("/"));
    assert_eq!(folder::name("/"), "/");
}

// --- Favorites ---

#[test]
fn bug_7_online_favorites_are_listed() {
    let library = vec![file("/1.mp3", "new title")];
    let mut favorites = Favorites::default();
    assert!(favorites.toggle(&online("stream")));
    assert!(favorites.toggle(&file("/1.mp3", "old title")));
    assert!(favorites.toggle(&file("/deleted.mp3", "deleted")));
    assert_eq!(
        titles(favorites.available(&library)),
        ["stream", "new title"]
    );
    assert_eq!(
        favorites.tracks().len(),
        3,
        "a missing file is not forgotten"
    );

    assert!(!favorites.toggle(&online("stream")));
    assert!(!favorites.contains(&online("stream").key()));
}

#[test]
fn different_sources_never_share_a_key() {
    let media = Track::new(Source::MediaStore { id: 1, path: None }, "");
    assert_ne!(file("1", "").key(), media.key());
    assert_ne!(online("1").key(), media.key());
}

// --- Download names ---

#[test]
fn bug_3_names_keep_every_script_and_stay_in_the_folder() {
    let name = |title, artist| download_name(title, artist, "m4a", |_| false);
    assert_eq!(
        name("আমার সোনার বাংলা", "রবীন্দ্রনাথ"),
        "আমার সোনার বাংলা - রবীন্দ্রনাথ.m4a"
    );
    assert_ne!(name("প্রথম গান", "A"), name("দ্বিতীয় গান", "A"));
    assert_eq!(name("Back in Black", "AC/DC"), "Back in Black - AC_DC.m4a");
    assert_eq!(
        name("../../etc/passwd", ".."),
        "_.._etc_passwd - Unknown Artist.m4a"
    );
    assert_eq!(name(" \n ", "a\tb"), "Unknown Title - a b.m4a");
}

#[test]
fn an_existing_download_is_never_overwritten() {
    let taken = ["T - A.mp4", "T - A (2).mp4"];
    assert_eq!(
        download_name("T", "A", "mp4", |name| taken.contains(&name)),
        "T - A (3).mp4"
    );
}

#[test]
fn long_names_are_cut_between_characters() {
    for title in ["x".repeat(400), "ব".repeat(400), "🎵".repeat(400)] {
        let first = download_name(&title, "A", "webm", |_| false);
        let second = download_name(&title, "A", "webm", |name| name == first);
        for name in [&first, &second] {
            assert!(name.len() <= 255 && name.len() > 240, "{}", name.len());
            assert!(name.ends_with(".webm"));
        }
        assert!(second.ends_with(" (2).webm"));
    }
}

// --- Versions ---

#[test]
fn bug_1_release_tags_with_a_build_number_are_understood() {
    let installed = version("2.0.0+36499");
    for newer in ["v2.0.0+36500", "v2.0.1", "2.1.0+1", "v3.0.0", "v10.0.0"] {
        assert!(installed.is_older_than(&version(newer)), "{newer}");
    }
    for not_newer in ["v2.0.0+36499", "v2.0.0", "v2.0.0+1", "v1.9.9+99999"] {
        assert!(!installed.is_older_than(&version(not_newer)), "{not_newer}");
    }
}

#[test]
fn pre_releases_come_before_the_release() {
    assert!(version("3.0.0-beta.1").is_older_than(&version("3.0.0")));
    assert!(!version("3.0.0").is_older_than(&version("3.0.0-beta.1+9")));
    assert!(version("2.0.0").is_older_than(&version("3.0.0-beta.1")));
}

#[test]
fn unclear_tags_are_errors_not_updates() {
    for tag in [
        "v8",
        "v1",
        "",
        "v",
        "1.2",
        "1.2.3.4",
        "1..3",
        "1.2.x",
        "1.2.3+",
        "1.2.3+b",
        "1.2.3-",
        "+1.2.3",
        "1.+2.3",
        "99999999999.0.0",
    ] {
        assert!(tag.parse::<AppVersion>().is_err(), "{tag:?}");
    }
}

// --- Settings ---

#[test]
fn settings_fill_gaps_and_fix_bad_values() {
    let old: Settings = serde_json::from_str(r#"{"font_scale": 9.0, "removed": 1}"#).unwrap();
    assert_eq!(old.clone().normalized().font_scale, 1.5);
    assert_eq!(old.accent_color, 0xEDC25E);
    assert_eq!(old.mode, None);

    let fixed = Settings {
        font_scale: f32::NAN,
        accent_color: 0xFF_12_34_56,
        ignored_paths: vec!["/a".into(), "".into(), "/b".into(), "/a".into()],
        ..Settings::default()
    }
    .normalized();
    assert_eq!(fixed.font_scale, 1.0);
    assert_eq!(fixed.accent_color, 0x12_34_56);
    assert_eq!(fixed.ignored_paths, ["/a", "/b"]);
}

// --- Artists, albums and quick picks ---

#[test]
fn artists_are_grouped_whatever_the_capitals() {
    let song = |title: &str, artist: Option<&str>| Track {
        artist: artist.map(Into::into),
        ..file(&format!("/{title}.mp3"), title)
    };
    let tracks = [
        song("B", Some("Zed")),
        song("C", None),
        song("Z", Some("abba")),
        song("A", Some("ABBA")),
    ];
    let groups = by_artist(&tracks.iter().collect::<Vec<_>>());
    let summary: Vec<_> = groups
        .into_iter()
        .map(|(name, tracks)| (name, titles(tracks)))
        .collect();
    let expected = [
        (Some("ABBA"), vec!["A", "Z"]),
        (Some("Zed"), vec!["B"]),
        (None, vec!["C"]),
    ];
    assert_eq!(summary, expected);
}

#[test]
fn albums_are_told_apart_and_play_in_order() {
    let song =
        |path: &str, artist: &str, album_artist: Option<&str>, place: Option<(u32, u32)>| Track {
            artist: Some(artist.into()),
            album: Some("Hits".into()),
            album_artist: album_artist.map(Into::into),
            disc_number: place.map(|(disc, _)| disc),
            track_number: place.map(|(_, track)| track),
            ..file(path, path)
        };
    let tracks = [
        song("/x/1.mp3", "Guest", Some("Queen"), Some((2, 1))),
        song("/y/2.mp3", "Queen", Some("Queen"), Some((1, 10))),
        song("/y/3.mp3", "Queen", Some("queen"), Some((1, 2))),
        song("/one/b.mp3", "ABBA", None, None),
        song("/one/a.mp3", "ABBA", None, None),
        song("/two/a.mp3", "Mixed 1", None, None),
        song("/two/b.mp3", "Mixed 2", None, None),
        file("/loose.mp3", "loose"),
    ];
    let albums = by_album(&tracks.iter().collect::<Vec<_>>());
    let summary: Vec<_> = albums
        .into_iter()
        .map(|album| (album.artist, titles(album.tracks)))
        .collect();
    let expected = [
        (Some("queen"), vec!["/y/3.mp3", "/y/2.mp3", "/x/1.mp3"]),
        (Some("ABBA"), vec!["/one/a.mp3", "/one/b.mp3"]),
        (None, vec!["/two/a.mp3", "/two/b.mp3"]),
    ];
    assert_eq!(summary, expected);
}

#[test]
fn quick_picks_are_different_songs() {
    let tracks = numbered(30);
    let all: Vec<&Track> = tracks.iter().collect();
    let mut picks = titles(quick_picks(&all, 10, 1));
    assert_ne!(picks, titles(quick_picks(&all, 10, 2)));
    picks.sort_unstable();
    picks.dedup();
    assert_eq!(picks.len(), 10);
    assert_eq!(quick_picks(&all[..3], 10, 1).len(), 3);
}

#[test]
fn quick_picks_stay_when_other_songs_come_and_go() {
    let tracks = numbered(30);
    let all: Vec<&Track> = tracks.iter().collect();
    let picks = titles(quick_picks(&all, 10, 1));
    let is_pick = |track: &&Track| picks.contains(&track.title.as_str());
    let (mut fewer, others): (Vec<&Track>, Vec<&Track>) = all.iter().partition(|t| is_pick(t));
    fewer.extend(&others[5..]);
    assert_eq!(titles(quick_picks(&fewer, 10, 1)), picks);
    // When a pick itself goes, the rest keep their order.
    let without: Vec<&Track> = all
        .iter()
        .copied()
        .filter(|t| t.title != picks[0])
        .collect();
    assert_eq!(titles(quick_picks(&without, 9, 1)), picks[1..]);
}
