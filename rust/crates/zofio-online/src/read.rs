//! Finds songs and playlists in YouTube Music's answers.
//!
//! The answers describe the website's layout, many levels deep. Only the names of the parts
//! that hold songs are used here, wherever they are, because the levels around them change
//! more often.

use serde_json::Value;
use zofio_core::youtube::{Playlist, Shelf};
use zofio_core::{Artwork, Source, Track};

/// Pictures are shown up to about this wide.
const PICTURE_WIDTH: u64 = 226;

/// The songs of a list or a playlist.
pub fn tracks(answer: &Value) -> Vec<Track> {
    all(answer, "musicResponsiveListItemRenderer")
        .into_iter()
        .filter_map(list_track)
        .collect()
}

/// The songs that would play next.
pub fn queue(answer: &Value) -> Vec<Track> {
    all(answer, "playlistPanelVideoRenderer")
        .into_iter()
        .filter_map(|item| {
            let details = runs(&item["longBylineText"]);
            let title = text(&item["title"])?;
            let mut track = track(item["videoId"].as_str()?, title, details);
            track.duration_ms = text(&item["lengthText"]).as_deref().and_then(length);
            track.artwork = picture(&item["thumbnail"]);
            Some(track)
        })
        .collect()
}

/// Rows of playlists. Rows with anything else are left out.
pub fn shelves(answer: &Value) -> Vec<Shelf> {
    all(answer, "musicCarouselShelfRenderer")
        .into_iter()
        .filter_map(|shelf| {
            let playlists: Vec<Playlist> = all(&shelf["contents"], "musicTwoRowItemRenderer")
                .into_iter()
                .filter_map(playlist)
                .collect();
            let title = first(&shelf["header"], "title").and_then(text)?;
            (!playlists.is_empty()).then_some(Shelf { title, playlists })
        })
        .collect()
}

/// What to ask for to get the next part of a page.
pub fn continuation(answer: &Value) -> Option<&str> {
    first(answer, "nextContinuationData")?["continuation"].as_str()
}

fn playlist(item: &Value) -> Option<Playlist> {
    let id = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
    Some(Playlist {
        id: id.strip_prefix("VL")?.to_owned(),
        title: text(&item["title"])?,
        detail: text(&item["subtitle"]),
        artwork: picture(&item["thumbnailRenderer"]),
    })
}

fn list_track(item: &Value) -> Option<Track> {
    // Songs that cannot be played have none.
    let id = item["playlistItemData"]["videoId"].as_str()?;
    let column = |index: usize| {
        &item["flexColumns"][index]["musicResponsiveListItemFlexColumnRenderer"]["text"]
    };
    let mut track = track(id, text(column(0))?, runs(column(1)));
    if track.album.is_none() {
        // Playlists have a column of its own for it.
        track.album = runs(column(2)).iter().find_map(|run| link(run, "ALBUM"));
    }
    if track.duration_ms.is_none() {
        track.duration_ms = first(&item["fixedColumns"], "text")
            .and_then(text)
            .as_deref()
            .and_then(length);
    }
    track.artwork = picture(&item["thumbnail"]);
    Some(track)
}

/// `details` is a line such as `Artist & Artist • Album • 3:05`, in pieces.
fn track(id: &str, title: String, details: &[Value]) -> Track {
    let source = Source::Online {
        video_id: id.to_owned(),
    };
    let mut track = Track::new(source, title);
    let mut parts: Vec<&[Value]> = details
        .split(|run| run["text"].as_str().is_some_and(|text| text.trim() == "•"))
        .collect();
    // The artist usually comes first, but some lines begin with a date.
    let is_artist = |run: &Value| link(run, "ARTIST").or(link(run, "USER_CHANNEL")).is_some();
    let artist = parts.iter().position(|part| part.iter().any(is_artist));
    let artist = parts.get(artist.unwrap_or(0)).copied().unwrap_or_default();
    track.artist = join(artist);
    track.album = details.iter().find_map(|run| link(run, "ALBUM"));
    track.duration_ms = parts.pop().and_then(join).as_deref().and_then(length);
    track
}

/// The text of a piece that leads to a page of this kind.
fn link(run: &Value, kind: &str) -> Option<String> {
    let configs =
        &run["navigationEndpoint"]["browseEndpoint"]["browseEndpointContextSupportedConfigs"];
    let page = configs["browseEndpointContextMusicConfig"]["pageType"].as_str()?;
    let found = page.strip_prefix("MUSIC_PAGE_TYPE_")? == kind;
    found.then(|| run["text"].as_str().map(str::to_owned))?
}

fn runs(text: &Value) -> &[Value] {
    text["runs"].as_array().map_or(&[], Vec::as_slice)
}

fn text(text: &Value) -> Option<String> {
    join(runs(text))
}

fn join(runs: &[Value]) -> Option<String> {
    let text: String = runs.iter().filter_map(|run| run["text"].as_str()).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// `3:05` or `1:02:03`, in milliseconds.
fn length(text: &str) -> Option<u64> {
    let mut parts = text.split(':');
    let first: u64 = parts.next()?.parse().ok()?;
    let mut count = 0;
    let seconds = parts.try_fold(first, |sum, part| {
        count += 1;
        let value: u64 = part.parse().ok()?;
        (part.len() == 2 && value < 60).then_some(sum * 60 + value)
    })?;
    (1..=2).contains(&count).then_some(seconds * 1000)
}

/// The smallest picture that is large enough, or the largest one.
fn picture(item: &Value) -> Option<Artwork> {
    let pictures = first(item, "thumbnails")?.as_array()?;
    let width = |picture: &&Value| picture["width"].as_u64().unwrap_or(0);
    let best = pictures
        .iter()
        .filter(|picture| width(picture) >= PICTURE_WIDTH)
        .min_by_key(width)
        .or(pictures.iter().max_by_key(width))?;
    let url = best["url"].as_str()?;
    if !url.starts_with("https://") {
        return None;
    }
    // Lists come with very small covers, but the address says which size is wanted.
    let url = match url.rsplit_once("=w") {
        Some((start, _)) if width(&best) < PICTURE_WIDTH && start.contains("googleusercontent") => {
            format!("{start}=w{PICTURE_WIDTH}-h{PICTURE_WIDTH}-l90-rj")
        }
        _ => url.to_owned(),
    };
    Some(Artwork::Url { url })
}

/// Everything with this name, in order, but nothing inside of what was found.
fn all<'a>(value: &'a Value, name: &str) -> Vec<&'a Value> {
    fn collect<'a>(value: &'a Value, name: &str, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if key == name {
                        found.push(value);
                    } else {
                        collect(value, name, found);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    collect(item, name, found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    collect(value, name, &mut found);
    found
}

fn first<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    all(value, name).into_iter().next()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn linked(text: &str, page: &str) -> Value {
        let page = format!("MUSIC_PAGE_TYPE_{page}");
        let config = json!({ "browseEndpointContextMusicConfig": { "pageType": page } });
        let browse = json!({ "browseId": "X", "browseEndpointContextSupportedConfigs": config });
        json!({ "text": text, "navigationEndpoint": { "browseEndpoint": browse } })
    }

    fn plain(text: &str) -> Value {
        json!({ "text": text })
    }

    fn item(id: Value, columns: &[Vec<Value>], fixed: Value, thumbnails: Value) -> Value {
        let columns: Vec<Value> = columns
            .iter()
            .map(|runs| {
                let text = json!({ "runs": runs });
                json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": text } })
            })
            .collect();
        json!({ "contents": [{ "musicResponsiveListItemRenderer": {
            "playlistItemData": id,
            "flexColumns": columns,
            "fixedColumns": fixed,
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": thumbnails } } },
        } }] })
    }

    #[test]
    fn a_found_song_has_all_its_details() {
        let details = vec![
            linked("Rain", "ARTIST"),
            plain(" & "),
            linked("Sun", "ARTIST"),
            plain(" • "),
            linked("Weather", "ALBUM"),
            plain(" • "),
            plain("1:02:03"),
        ];
        let small = "https://yt3.googleusercontent.com/abc=w60-h60-l90-rj";
        let answer = item(
            json!({ "videoId": "id1" }),
            &[vec![plain("Clouds")], details, vec![plain("5 plays")]],
            Value::Null,
            json!([{ "url": small, "width": 60 }]),
        );
        let tracks = tracks(&answer);
        assert_eq!(tracks.len(), 1);
        let track = &tracks[0];
        assert_eq!(track.key().as_str(), "yt:id1");
        assert_eq!(track.title, "Clouds");
        assert_eq!(track.artist.as_deref(), Some("Rain & Sun"));
        assert_eq!(track.album.as_deref(), Some("Weather"));
        assert_eq!(track.duration_ms, Some(3_723_000));
        let url = "https://yt3.googleusercontent.com/abc=w226-h226-l90-rj".to_owned();
        assert_eq!(track.artwork, Some(Artwork::Url { url }));
    }

    #[test]
    fn a_playlist_keeps_length_and_album_elsewhere() {
        let fixed = json!([{ "x": { "text": { "runs": [plain("2:44")] } } }]);
        let answer = item(
            json!({ "videoId": "id2" }),
            &[
                vec![plain("Wind")],
                vec![linked("Storm", "ARTIST")],
                vec![linked("Air", "ALBUM")],
            ],
            fixed,
            json!([]),
        );
        let track = tracks(&answer).remove(0);
        assert_eq!(track.album.as_deref(), Some("Air"));
        assert_eq!(track.duration_ms, Some(164_000));
        assert_eq!(track.artwork, None);
    }

    #[test]
    fn dates_and_views_are_not_artists_or_lengths() {
        let details = |runs| {
            let id = json!({ "videoId": "id" });
            let answer = item(id, &[vec![plain("T")], runs], Value::Null, Value::Null);
            let track = tracks(&answer).remove(0);
            (track.artist, track.duration_ms)
        };
        let dated = vec![
            plain("Mar 23, 2013"),
            plain(" • "),
            linked("Mist", "USER_CHANNEL"),
        ];
        assert_eq!(details(dated), (Some("Mist".into()), None));
        let without_links = vec![plain("Fog"), plain(" • "), plain("1.3B views")];
        assert_eq!(details(without_links), (Some("Fog".into()), None));
        assert_eq!(details(vec![]), (None, None));
    }

    #[test]
    fn songs_that_cannot_be_played_are_left_out() {
        let answer = item(
            Value::Null,
            &[vec![plain("Gone")]],
            Value::Null,
            Value::Null,
        );
        assert_eq!(tracks(&answer), []);
        assert_eq!(tracks(&json!({ "error": "something new" })), []);
    }

    #[test]
    fn rows_without_playlists_are_left_out() {
        let card = |id: &str| {
            json!({ "musicTwoRowItemRenderer": {
                "title": { "runs": [plain("Rainy days")] },
                "subtitle": { "runs": [plain("Rain, "), plain("Sun")] },
                "navigationEndpoint": { "browseEndpoint": { "browseId": id } },
            } })
        };
        let shelf = |title: &str, cards: Value| {
            let header = json!({ "a": { "title": { "runs": [plain(title)] } } });
            json!({ "musicCarouselShelfRenderer": { "header": header, "contents": cards } })
        };
        let answer = json!([
            shelf("Artists", json!([card("UCsomeone")])),
            shelf("Moods", json!([card("VLlist1"), card("MPREb_album")])),
            { "nextContinuationData": { "continuation": "more" } },
        ]);
        let shelves = shelves(&answer);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title, "Moods");
        assert_eq!(shelves[0].playlists.len(), 1);
        assert_eq!(shelves[0].playlists[0].id, "list1");
        assert_eq!(shelves[0].playlists[0].detail.as_deref(), Some("Rain, Sun"));
        assert_eq!(continuation(&answer), Some("more"));
    }

    #[test]
    fn what_plays_next_is_read_too() {
        let answer = json!({ "playlistPanelVideoRenderer": {
            "videoId": "id3",
            "title": { "runs": [plain("Snow")] },
            "longBylineText": { "runs": [linked("Ice", "ARTIST"), plain(" • "), plain("9 views")] },
            "lengthText": { "runs": [plain("4:28")] },
            "thumbnail": { "thumbnails": [
                { "url": "https://i.ytimg.com/large", "width": 853 },
                { "url": "https://i.ytimg.com/medium", "width": 400 },
                { "url": "https://i.ytimg.com/small", "width": 100 },
            ] },
        } });
        let track = queue(&answer).remove(0);
        assert_eq!(track.artist.as_deref(), Some("Ice"));
        assert_eq!(track.duration_ms, Some(268_000));
        let url = "https://i.ytimg.com/medium".to_owned();
        assert_eq!(track.artwork, Some(Artwork::Url { url }));
    }

    #[test]
    fn only_times_are_lengths() {
        assert_eq!(length("0:07"), Some(7000));
        for text in ["", "7", "1:2", "1:99", "1:00:00:00", "3:05 min", "2013"] {
            assert_eq!(length(text), None, "{text}");
        }
    }
}
