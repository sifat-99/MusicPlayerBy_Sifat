//! Finds radio stations in a public directory, and connects to them.
//!
//! The directory is radio-browser.info, which everybody may use without an account.

use std::io::{self, Read};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use ureq::Agent;
use zofio_core::radio::StationChoice;
use zofio_core::{Artwork, Source, Track};

/// The directory is kept on several computers. If one rests, another answers.
const DIRECTORIES: [&str; 3] = [
    "https://de1.api.radio-browser.info",
    "https://at1.api.radio-browser.info",
    "https://fi1.api.radio-browser.info",
];
const MOST_STATIONS: &str = "300";
/// What the player can decode. Others, such as `AAC,H.264`, contain a picture.
const CODECS: [&str; 5] = ["MP3", "AAC", "AAC+", "OGG", "FLAC"];
/// Some stations turn down programs that they do not know, so this names no app.
const USER_AGENT: &str = "MusicPlayer/3.0";
const TIMEOUT: Duration = Duration::from_secs(10);
/// A station sends all the time. After this silence the connection is lost.
const SILENCE: Duration = Duration::from_secs(12);

/// What the directory says about a station.
#[derive(Deserialize)]
struct Entry {
    name: String,
    url_resolved: String,
    favicon: String,
    country: String,
    codec: String,
    /// Sent in many small files, which the player cannot put together.
    hls: u8,
}

pub struct Radio {
    agent: Agent,
}

impl Default for Radio {
    fn default() -> Self {
        let config = Agent::config_builder()
            .timeout_connect(Some(TIMEOUT))
            .timeout_recv_response(Some(TIMEOUT))
            .timeout_per_read(Some(SILENCE))
            .user_agent(USER_AGENT)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

/// A connection to a station.
pub struct Connection {
    pub sound: Box<dyn Read + Send + Sync>,
    pub mime: Option<String>,
    /// What plays. Changes while `sound` is read.
    pub title: Arc<Mutex<Option<String>>>,
}

impl Radio {
    /// The stations that fit, those with the most listeners first.
    pub fn stations(&self, choice: &StationChoice) -> Result<Vec<Track>, String> {
        let mut problem = String::new();
        for directory in DIRECTORIES {
            let address = format!("{directory}/json/stations/search");
            let mut request = self
                .agent
                .get(address)
                .query("hidebroken", "true")
                .query("order", "clickcount")
                .query("reverse", "true")
                .query("limit", MOST_STATIONS);
            request = match choice {
                StationChoice::Everything => request,
                StationChoice::Language(language) => request.query("language", language),
                StationChoice::Tag(tag) => request.query("tag", tag),
                StationChoice::Name(name) => request.query("name", name),
            };
            let entries = request
                .call()
                .and_then(|mut answer| answer.body_mut().read_json::<Vec<Entry>>());
            match entries {
                Ok(entries) => return Ok(playable(entries)),
                Err(error) => problem = error.to_string(),
            }
        }
        Err(format!(
            "The list of radio stations cannot be reached ({problem})."
        ))
    }

    pub fn connect(&self, url: &str) -> Result<Connection, String> {
        let answer = self
            .agent
            .get(url)
            .header("icy-metadata", "1")
            .call()
            .map_err(|error| error.to_string())?;
        let interval = answer
            .headers()
            .get("icy-metaint")
            .and_then(|value| value.to_str().ok()?.trim().parse().ok())
            .filter(|&interval| interval > 0);
        let body = answer.into_body();
        let mime = body.mime_type().map(str::to_owned);
        let sound = body.into_reader();
        let title = Arc::default();
        let sound: Box<dyn Read + Send + Sync> = match interval {
            Some(interval) => Box::new(WithTitles {
                inner: sound,
                interval,
                left: interval,
                title: Arc::clone(&title),
            }),
            None => Box::new(sound),
        };
        Ok(Connection { sound, mime, title })
    }
}

fn playable(entries: Vec<Entry>) -> Vec<Track> {
    let mut stations: Vec<Track> = Vec::new();
    for entry in entries {
        let name = entry.name.trim();
        let is_known = CODECS.contains(&entry.codec.as_str()) && entry.hls == 0;
        let is_listed = stations
            .iter()
            .any(|station| station.title.eq_ignore_ascii_case(name));
        if name.is_empty() || !is_known || is_listed || !entry.url_resolved.starts_with("http") {
            continue;
        }
        let mut station = Track::new(
            Source::Station {
                url: entry.url_resolved,
            },
            name,
        );
        let country = entry.country.trim().trim_start_matches("The ");
        station.artist = Some(match country {
            "" => "Radio".to_owned(),
            country => format!("Radio, {country}"),
        });
        // Small old icons look worse than none.
        let icon = entry.favicon;
        if icon.starts_with("https://") && !icon.to_ascii_lowercase().contains(".ico") {
            station.artwork = Some(Artwork::Url { url: icon });
        }
        stations.push(station);
    }
    stations
}

/// Takes out what a station puts between the sound: after every `interval` bytes there is a
/// short note, usually empty, such as `StreamTitle='Artist - Song';`.
struct WithTitles<R> {
    inner: R,
    interval: usize,
    /// Bytes of sound before the next note.
    left: usize,
    title: Arc<Mutex<Option<String>>>,
}

impl<R: Read> Read for WithTitles<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut length = [0];
            self.inner.read_exact(&mut length)?;
            let mut note = vec![0; usize::from(length[0]) * 16];
            self.inner.read_exact(&mut note)?;
            if let Some(title) = title_in(&note) {
                *self.title.lock().unwrap_or_else(PoisonError::into_inner) = title;
            }
            self.left = self.interval;
        }
        let most = out.len().min(self.left);
        let count = self.inner.read(&mut out[..most])?;
        self.left -= count;
        Ok(count)
    }
}

/// The title in a note, `Some(None)` if the station says that it has none, and `None` if the
/// note is about something else.
fn title_in(note: &[u8]) -> Option<Option<String>> {
    let note = String::from_utf8_lossy(note);
    let (_, rest) = note.split_once("StreamTitle='")?;
    // Titles may contain an apostrophe, so the end is the one with a semicolon.
    let title = rest.split("';").next().unwrap_or(rest);
    let title = title.trim_matches(|sign: char| sign == '\0' || sign.is_whitespace());
    let has_letters = title.chars().any(char::is_alphabetic);
    Some(has_letters.then(|| title.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, codec: &str, hls: u8, favicon: &str) -> Entry {
        Entry {
            name: name.to_owned(),
            url_resolved: format!("https://radio.test/{}", name.trim()),
            favicon: favicon.to_owned(),
            country: "The Netherlands".to_owned(),
            codec: codec.to_owned(),
            hls,
        }
    }

    #[test]
    fn only_stations_that_can_be_played_are_listed() {
        let stations = playable(vec![
            entry(" Rain FM\n", "MP3", 0, "https://radio.test/rain.png"),
            entry("rain fm", "AAC", 0, ""),
            entry("Picture", "AAC,H.264", 0, ""),
            entry("Pieces", "AAC", 1, ""),
            entry("", "MP3", 0, ""),
            entry("Sun", "AAC+", 0, "http://radio.test/sun.png"),
            entry("Snow", "OGG", 0, "https://radio.test/favicon.ico"),
        ]);
        let names: Vec<&str> = stations.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(names, ["Rain FM", "Sun", "Snow"]);
        assert_eq!(stations[0].artist.as_deref(), Some("Radio, Netherlands"));
        let has_icon = stations.iter().map(|station| station.artwork.is_some());
        assert_eq!(has_icon.collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn notes_are_taken_out_of_the_sound() {
        let note = |text: &str| {
            let blocks = text.len().div_ceil(16);
            let mut note = vec![blocks as u8];
            note.extend(text.as_bytes());
            note.resize(1 + blocks * 16, 0);
            note
        };
        let parts = [
            b"abcde".to_vec(),
            note("StreamTitle='Rain - Don't go';StreamUrl='';"),
            b"fghij".to_vec(),
            note(""),
            b"klm".to_vec(),
        ];
        let title = Arc::default();
        let mut reader = WithTitles {
            inner: io::Cursor::new(parts.concat()),
            interval: 5,
            left: 5,
            title: Arc::clone(&title),
        };
        let mut sound = [0; 5];
        reader.read_exact(&mut sound).expect("sound");
        assert_eq!(*title.lock().expect("title"), None);
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).expect("the rest");
        assert_eq!([&sound[..], &rest].concat(), b"abcdefghijklm");
        let title = title.lock().expect("title").clone();
        assert_eq!(title.as_deref(), Some("Rain - Don't go"));
    }

    #[test]
    fn titles_without_words_are_none() {
        assert_eq!(title_in(b"StreamTitle='';"), Some(None));
        assert_eq!(title_in(b"StreamTitle=' - ';"), Some(None));
        assert_eq!(title_in(b"StreamUrl='x';"), None);
        assert_eq!(
            title_in(b"StreamTitle='Cut off"),
            Some(Some("Cut off".to_owned()))
        );
    }
}
