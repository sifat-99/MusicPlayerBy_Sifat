//! The user's own playlists and likes, with Google's official interface and only after they
//! have logged in. ZOFIO may read them, but not change them.
//!
//! On computers the login happens in the browser, as Google asks of apps: the browser comes back
//! to an address on this computer with a code, which is exchanged for a key. The password never
//! gets here. Phones have a login of their own and only need the second half of this.

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;
use ureq::Agent;
use ureq::http::Response;
use zofio_core::Artwork;
use zofio_core::ipc::GoogleClient as Client;
use zofio_core::youtube::OnlinePlaylist;

/// Lets ZOFIO see the user's YouTube account, and nothing else.
pub const PERMISSION: &str = "https://www.googleapis.com/auth/youtube.readonly";
/// The playlist with everything that the user likes.
pub const LIKES: &str = "LL";

const TIMEOUT: Duration = Duration::from_secs(20);
/// How long the user can take for the login.
const LOGIN_TIME: Duration = Duration::from_secs(5 * 60);
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// Far more than a browser sends.
const MAX_REQUEST: u64 = 32 * 1024;
/// The most that Google sends at once.
const PAGE: &str = "50";
const MOST_PLAYLISTS: usize = 500;
/// Longer playlists, and older likes, are cut off here.
const MOST_VIDEOS: usize = 1000;
/// What YouTube calls music.
const MUSIC: &str = "10";

#[derive(Debug, Error)]
pub enum GoogleError {
    #[error("Google cannot be reached. Check your internet connection.")]
    Unreachable(#[source] ureq::Error),
    #[error("You are not logged in any more. Please log in again.")]
    LoggedOut,
    #[error("The login was cancelled.")]
    Cancelled,
    #[error("The login took too long. Please try again.")]
    TooLate,
    #[error(
        "YouTube is not turned on in your Google project yet. Turn on \"YouTube Data API v3\" \
         there, wait a minute and try again."
    )]
    NotTurnedOn,
    #[error("Google does not answer any more questions today. Try again tomorrow.")]
    TooManyQuestions,
    #[error("Google refused this: {0}")]
    Refused(String),
    #[error("Google answered in a form that ZOFIO does not know. Look for an update.")]
    Unreadable,
    #[error("The login cannot be received: {0}")]
    Listener(#[from] io::Error),
}

type Answer<T> = Result<T, GoogleError>;

/// Where Google is.
struct Addresses {
    login: String,
    keys: String,
    data: String,
}

pub struct Google {
    agent: Agent,
    at: Addresses,
}

impl Default for Google {
    fn default() -> Self {
        Self::at(Addresses {
            login: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            keys: "https://oauth2.googleapis.com".to_owned(),
            data: "https://www.googleapis.com/youtube/v3".to_owned(),
        })
    }
}

/// A login that waits for the user.
pub struct Login {
    /// To open in the browser.
    pub page: String,
    listener: TcpListener,
    back: String,
    state: String,
    verifier: String,
}

/// What a login brings.
#[derive(Debug, Deserialize)]
struct Keys {
    /// Good for an hour.
    access_token: String,
    /// Good until the user logs out.
    refresh_token: Option<String>,
}

impl Google {
    fn at(at: Addresses) -> Self {
        let config = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            // The reason is in the answer.
            .http_status_as_error(false)
            .build();
        Self {
            agent: config.into(),
            at,
        }
    }

    // --- Login, on computers ---

    pub fn begin_login(&self, client: &Client) -> Answer<Login> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let back = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let (state, verifier) = (secret()?, secret()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let questions = [
            ("client_id", client.id.as_str()),
            ("redirect_uri", &back),
            ("response_type", "code"),
            ("scope", PERMISSION),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ];
        let questions = questions.map(|(name, value)| format!("{name}={}", encode(value)));
        Ok(Login {
            page: format!("{}?{}", self.at.login, questions.join("&")),
            listener,
            back,
            state,
            verifier,
        })
    }

    /// Waits for the user. Returns the key to keep.
    pub fn finish_login(
        &self,
        client: &Client,
        login: Login,
        is_cancelled: &AtomicBool,
    ) -> Answer<String> {
        let code = login.wait(is_cancelled)?;
        let keys: Keys = self.ask_for_keys(&[
            ("client_id", &client.id),
            ("client_secret", &client.secret),
            ("code", &code),
            ("code_verifier", &login.verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", &login.back),
        ])?;
        keys.refresh_token.ok_or(GoogleError::Unreadable)
    }

    /// Exchanges the key from the login for one that opens the user's data for an hour.
    pub fn access(&self, client: &Client, key: &str) -> Answer<String> {
        let keys = self.ask_for_keys(&[
            ("client_id", &client.id),
            ("client_secret", &client.secret),
            ("refresh_token", key),
            ("grant_type", "refresh_token"),
        ])?;
        Ok(keys.access_token)
    }

    /// Tells Google that the app must not see anything any more. Takes either kind of key.
    pub fn log_out(&self, key: &str) -> Answer<()> {
        let answer = self
            .agent
            .post(format!("{}/revoke", self.at.keys))
            .send_form([("token", key)])
            .map_err(GoogleError::Unreachable)?;
        // A key that Google no longer knows is as good as revoked.
        match answer.status().as_u16() {
            200 | 400 => Ok(()),
            code => Err(GoogleError::Refused(code.to_string())),
        }
    }

    fn ask_for_keys(&self, form: &[(&str, &str)]) -> Answer<Keys> {
        let answer = self
            .agent
            .post(format!("{}/token", self.at.keys))
            .send_form(form.iter().copied())
            .map_err(GoogleError::Unreachable)?;
        let answer = read(answer)?;
        serde_json::from_value(answer).map_err(|_| GoogleError::Unreadable)
    }

    // --- The user's data ---

    /// The name of the user's channel, or nothing if they have none.
    pub fn name(&self, access: &str) -> Answer<Option<String>> {
        let questions = [("part", "snippet"), ("mine", "true")];
        let answer = self.ask(access, "channels", &questions)?;
        let name = answer["items"][0]["snippet"]["title"].as_str();
        Ok(name.map(str::to_owned))
    }

    /// The playlists that the user has made. Google does not tell about the ones that they
    /// have saved from others.
    pub fn playlists(&self, access: &str) -> Answer<Vec<OnlinePlaylist>> {
        let questions = [("part", "snippet,contentDetails"), ("mine", "true")];
        let items = match self.ask_for_all(access, "playlists", &questions, MOST_PLAYLISTS) {
            // Somebody who has never made a playlist may have no channel.
            Err(GoogleError::Refused(reason)) if reason == "channelNotFound" => Vec::new(),
            items => items?,
        };
        let playlist = |item: &Value| {
            let snippet = &item["snippet"];
            let length = item["contentDetails"]["itemCount"].as_u64();
            Some(OnlinePlaylist {
                id: item["id"].as_str()?.to_owned(),
                title: snippet["title"].as_str()?.to_owned(),
                length: length.and_then(|length| usize::try_from(length).ok()),
                artwork: picture(&snippet["thumbnails"]),
            })
        };
        Ok(items.iter().filter_map(playlist).collect())
    }

    /// The ids of the music in one of the user's playlists, or in [`LIKES`].
    pub fn music_in(&self, access: &str, playlist: &str) -> Answer<Vec<String>> {
        let questions = [("part", "contentDetails"), ("playlistId", playlist)];
        let items = self.ask_for_all(access, "playlistItems", &questions, MOST_VIDEOS)?;
        let id = |item: &Value| Some(item["contentDetails"]["videoId"].as_str()?.to_owned());
        let videos: Vec<String> = items.iter().filter_map(id).collect();
        let mut music = HashSet::new();
        for videos in videos.chunks(50) {
            let questions = [("part", "snippet"), ("id", &videos.join(","))];
            let answer = self.ask(access, "videos", &questions)?;
            let items = answer["items"].as_array().ok_or(GoogleError::Unreadable)?;
            let items = items
                .iter()
                .filter(|item| item["snippet"]["categoryId"] == MUSIC)
                .filter_map(|item| item["id"].as_str());
            music.extend(items.map(str::to_owned));
        }
        Ok(videos.into_iter().filter(|id| music.contains(id)).collect())
    }

    fn ask_for_all(
        &self,
        access: &str,
        what: &str,
        questions: &[(&str, &str)],
        most: usize,
    ) -> Answer<Vec<Value>> {
        let mut items = Vec::new();
        let mut page = String::new();
        loop {
            let mut questions = questions.to_vec();
            questions.push(("maxResults", PAGE));
            if !page.is_empty() {
                questions.push(("pageToken", &page));
            }
            let mut answer = self.ask(access, what, &questions)?;
            match answer["items"].take() {
                Value::Array(more) => items.extend(more),
                _ => return Err(GoogleError::Unreadable),
            }
            match answer["nextPageToken"].as_str() {
                Some(next) if items.len() < most => page = next.to_owned(),
                _ => return Ok(items),
            }
        }
    }

    fn ask(&self, access: &str, what: &str, questions: &[(&str, &str)]) -> Answer<Value> {
        let answer = self
            .agent
            .get(format!("{}/{what}", self.at.data))
            .query_pairs(questions.iter().copied())
            .header("authorization", format!("Bearer {access}"))
            .call()
            .map_err(GoogleError::Unreachable)?;
        read(answer)
    }
}

impl Login {
    /// Waits for the browser to come back with a code.
    fn wait(&self, is_cancelled: &AtomicBool) -> Answer<String> {
        let start = Instant::now();
        while start.elapsed() < LOGIN_TIME {
            if is_cancelled.load(Ordering::Relaxed) {
                return Err(GoogleError::Cancelled);
            }
            match self.listener.accept() {
                // Anything else than the awaited answer is ignored, such as a question for an
                // icon, or somebody who does not know the secret.
                Ok((stream, _)) => {
                    if let Ok(Some(answer)) = self.receive(stream) {
                        return answer.ok_or(GoogleError::Cancelled);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(LOOK_EVERY);
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(GoogleError::TooLate)
    }

    /// The code, `Some(None)` if the user said no, or `None` if this is about something else.
    fn receive(&self, mut stream: TcpStream) -> io::Result<Option<Option<String>>> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut lines = BufReader::new(stream.try_clone()?.take(MAX_REQUEST)).lines();
        let request = lines.next().transpose()?.unwrap_or_default();
        // The rest has to be read, or closing the connection would cut off the answer.
        while lines
            .next()
            .transpose()?
            .is_some_and(|line| !line.is_empty())
        {}
        let questions = request
            .strip_prefix("GET /?")
            .and_then(|rest| rest.split(' ').next())
            .unwrap_or_default();
        let value = |name: &str| {
            let mut pairs = questions.split('&').filter_map(|pair| pair.split_once('='));
            pairs
                .find(|(key, _)| *key == name)
                .map(|(_, value)| decode(value))
        };
        let code = value("code");
        let is_ours = value("state").as_deref() == Some(self.state.as_str());
        let (status, text) = match (is_ours, &code) {
            (false, _) => ("404 Not Found", "There is nothing here."),
            (true, Some(_)) => ("200 OK", "You can close this page and go back to ZOFIO."),
            (true, None) => ("200 OK", "You did not log in. You can close this page."),
        };
        let page = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>ZOFIO</title>\
             <body style=\"font:18px system-ui;text-align:center;padding-top:20vh\">{text}"
        );
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
            page.len()
        )?;
        Ok(is_ours.then_some(code))
    }
}

/// The answer, or why there is none.
fn read(mut answer: Response<ureq::Body>) -> Answer<Value> {
    let is_good = answer.status().is_success();
    let code = answer.status().as_u16();
    let content = answer.body_mut().read_json::<Value>();
    if is_good {
        return content.map_err(GoogleError::Unreachable);
    }
    let content = content.unwrap_or_default();
    // Google has two forms of saying no: one for keys and one for data.
    let error = &content["error"];
    let reason = error
        .as_str()
        .or(error["errors"][0]["reason"].as_str())
        .unwrap_or_default();
    Err(match (code, reason) {
        (401, "invalid_client") => {
            GoogleError::Refused("it does not know this client ID and secret".to_owned())
        }
        (_, "invalid_grant") | (401, _) => GoogleError::LoggedOut,
        (_, "accessNotConfigured") => GoogleError::NotTurnedOn,
        (_, "quotaExceeded" | "rateLimitExceeded") => GoogleError::TooManyQuestions,
        (_, "channelNotFound") => GoogleError::Refused(reason.to_owned()),
        _ => {
            let text = content["error_description"]
                .as_str()
                .or(error["message"].as_str());
            GoogleError::Refused(text.map_or_else(|| code.to_string(), str::to_owned))
        }
    })
}

fn picture(pictures: &Value) -> Option<Artwork> {
    // Playlists without videos have a grey picture that says nothing.
    let sizes = ["medium", "high", "default"];
    let url = sizes
        .iter()
        .find_map(|size| pictures[size]["url"].as_str())?;
    (url.starts_with("https://") && !url.contains("no_thumbnail")).then(|| Artwork::Url {
        url: url.to_owned(),
    })
}

/// Something that nobody can guess.
fn secret() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

fn decode(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        bytes.push(hex.unwrap_or(if first == b'+' { b' ' } else { first }));
        rest = if hex.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    type Requests = Arc<Mutex<Vec<String>>>;

    /// A Google of our own. `answer` gets the request's first line and its content.
    fn google(answer: impl Fn(&str, &str) -> (u16, Value) + Send + 'static) -> (Google, Requests) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let requests = Requests::default();
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("a connection");
                let mut reader = BufReader::new(stream.try_clone().expect("a copy"));
                let (mut first, mut length) = (String::new(), 0);
                reader.read_line(&mut first).expect("a request");
                let mut head = first.trim().to_owned();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).expect("a header");
                    let line = line.trim().to_ascii_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("content-length: ") {
                        length = value.parse().expect("a length");
                    }
                    if line.starts_with("authorization") {
                        head = format!("{head} {line}");
                    }
                }
                let mut content = vec![0; length];
                reader.read_exact(&mut content).expect("the content");
                let content = String::from_utf8(content).expect("text");
                seen.lock()
                    .expect("a list")
                    .push(format!("{head} {content}"));
                let (status, body) = answer(&head, &content);
                let body = body.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .expect("sent");
            }
        });
        let google = Google::at(Addresses {
            login: format!("{base}/login"),
            keys: format!("{base}/keys"),
            data: format!("{base}/data"),
        });
        (google, requests)
    }

    fn client() -> Client {
        Client {
            id: "an id".to_owned(),
            secret: "test".to_owned(),
        }
    }

    /// What the browser does after the user has decided.
    fn visit(address: &str, path: &str) -> String {
        let host = address.strip_prefix("http://").expect("an address");
        let mut stream = TcpStream::connect(host).expect("connected");
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").expect("sent");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        answer
    }

    #[test]
    fn the_browser_brings_back_a_code_that_becomes_a_key() {
        let (google, requests) = google(|_, _| {
            let keys = json!({ "access_token": "short", "refresh_token": "long", "new": 1 });
            (200, keys)
        });
        let login = google.begin_login(&client()).expect("a login");
        assert!(
            login
                .page
                .contains("/login?client_id=an%20id&redirect_uri=http%3A%2F%2F127.0.0.1")
        );
        assert!(login.page.contains("youtube.readonly&"));
        let (back, state) = (login.back.clone(), login.state.clone());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&login.verifier));
        assert!(login.page.contains(&format!("code_challenge={challenge}&")));
        let verifier = login.verifier.clone();
        let browser = std::thread::spawn(move || {
            assert!(visit(&back, "/favicon.ico").starts_with("HTTP/1.1 404"));
            assert!(visit(&back, "/?state=wrong&code=evil").starts_with("HTTP/1.1 404"));
            visit(&back, &format!("/?state={state}&code=4%2Fab&scope=x"))
        });
        let key = google.finish_login(&client(), login, &AtomicBool::new(false));
        assert_eq!(key.expect("a key"), "long");
        let page = browser.join().expect("the browser");
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("go back to ZOFIO"));
        let requests = requests.lock().expect("requests");
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with("POST /keys/token"));
        assert!(requests[0].contains("code=4%2Fab&"), "{}", requests[0]);
        assert!(requests[0].contains(&format!("code_verifier={verifier}")));
    }

    #[test]
    fn the_user_can_say_no() {
        let (google, _) = google(|_, _| (500, Value::Null));
        let login = google.begin_login(&client()).expect("a login");
        let (back, state) = (login.back.clone(), login.state.clone());
        let browser = std::thread::spawn(move || {
            visit(&back, &format!("/?error=access_denied&state={state}"))
        });
        let result = google.finish_login(&client(), login, &AtomicBool::new(false));
        assert!(matches!(result, Err(GoogleError::Cancelled)));
        assert!(
            browser
                .join()
                .expect("the browser")
                .contains("did not log in")
        );

        let login = google.begin_login(&client()).expect("a login");
        let result = google.finish_login(&client(), login, &AtomicBool::new(true));
        assert!(matches!(result, Err(GoogleError::Cancelled)));
    }

    #[test]
    fn playlists_come_in_pages() {
        let (google, requests) = google(|head, _| {
            let item = |id: &str, picture: &str| {
                json!({
                    "id": id,
                    "snippet": { "title": id, "thumbnails": { "medium": { "url": picture } } },
                    "contentDetails": { "itemCount": 3 },
                })
            };
            let page = if head.contains("pageToken=second") {
                json!({ "items": [item("PL2", "https://i.ytimg.com/img/no_thumbnail.jpg")] })
            } else {
                let items = [item("PL1", "https://i.ytimg.com/vi/a/mqdefault.jpg")];
                json!({ "items": items, "nextPageToken": "second" })
            };
            (200, page)
        });
        let playlists = google.playlists("short").expect("playlists");
        let ids: Vec<&str> = playlists.iter().map(|list| list.id.as_str()).collect();
        assert_eq!(ids, ["PL1", "PL2"]);
        assert_eq!(playlists[0].length, Some(3));
        assert!(playlists[0].artwork.is_some() && playlists[1].artwork.is_none());
        let requests = requests.lock().expect("requests");
        assert!(requests[0].contains("mine=true") && requests[0].contains("bearer short"));
    }

    #[test]
    fn only_music_is_taken_from_a_playlist() {
        let (google, _) = google(|head, _| {
            if head.contains("/playlistItems") {
                let item = |id: &str| json!({ "contentDetails": { "videoId": id } });
                return (
                    200,
                    json!({ "items": [item("c"), item("gone"), item("a"), item("b")] }),
                );
            }
            let item =
                |id: &str, kind: &str| json!({ "id": id, "snippet": { "categoryId": kind } });
            let items = [item("a", "10"), item("b", "22"), item("c", "10")];
            (200, json!({ "items": items }))
        });
        assert_eq!(google.music_in("short", LIKES).expect("music"), ["c", "a"]);
    }

    #[test]
    fn refusals_are_explained() {
        let about_keys = |reason: &str| json!({ "error": reason, "error_description": "Bad." });
        let about_data = |reason: &str| json!({ "error": { "message": "No.", "errors": [{ "reason": reason }] } });
        let ask = |code: u16, answer: Value| {
            let (google, _) = google(move |_, _| (code, answer.clone()));
            google
        };
        let access = |code, answer| ask(code, answer).access(&client(), "long");
        assert!(matches!(
            access(400, about_keys("invalid_grant")),
            Err(GoogleError::LoggedOut)
        ));
        let Err(GoogleError::Refused(text)) = access(401, about_keys("invalid_client")) else {
            panic!("it should be refused");
        };
        assert!(text.contains("client ID"));
        let playlists = |code, answer| ask(code, answer).playlists("short");
        assert!(matches!(
            playlists(403, about_data("accessNotConfigured")),
            Err(GoogleError::NotTurnedOn)
        ));
        assert!(matches!(
            playlists(403, about_data("quotaExceeded")),
            Err(GoogleError::TooManyQuestions)
        ));
        assert!(matches!(
            playlists(401, about_data("authError")),
            Err(GoogleError::LoggedOut)
        ));
        let none = playlists(404, about_data("channelNotFound"));
        assert_eq!(none.expect("no playlists"), []);
        assert!(ask(400, about_keys("invalid_token")).log_out("old").is_ok());
        assert!(ask(503, Value::Null).log_out("long").is_err());
    }

    #[test]
    fn addresses_are_written_and_read() {
        assert_eq!(encode("a b/ü~"), "a%20b%2F%C3%BC~");
        assert_eq!(decode("a%20b%2F%C3%BC~+%zz%4"), "a b/ü~ %zz%4");
    }
}
