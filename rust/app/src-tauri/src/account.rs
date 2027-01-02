//! The user's YouTube account, for those who log in. Everything else works without it.
//!
//! It is only read. What came from it is kept in a file of its own, for at most 30 days, and is
//! gone as soon as the user logs out.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use zofio_core::ipc::{Account, GoogleClient, Login, Notice, OnlineSongs, events};
use zofio_core::youtube::OnlinePlaylist;
use zofio_online::Versions;
use zofio_online::google::{Google, GoogleError, LIKES};

use crate::library::Library;
use crate::online::{self, Online};
use crate::playback;

/// The list of playlists is asked for again after this time, in the background.
const FRESH_FOR: u64 = 6 * 60 * 60;
/// So are the songs in a playlist, when it is opened.
const SONGS_FRESH_FOR: u64 = 24 * 60 * 60;
/// Google's rules for apps allow no more.
const KEPT_FOR: u64 = 30 * 24 * 60 * 60;
/// Google gives access for an hour. This leaves some time to use it.
const ACCESS_FOR: Duration = Duration::from_secs(50 * 60);
const EXPIRED: &str = "You are not logged in any more. Please log in again.";

pub struct GoogleAccount {
    google: Arc<Google>,
    file: PathBuf,
    saved: Mutex<Saved>,
    access: Mutex<Option<(String, Instant)>>,
    /// Of the login that waits for the user, if there is one.
    is_stopped: Mutex<Arc<AtomicBool>>,
}

/// What is in the file.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    client: Option<GoogleClient>,
    /// From the login. Phones keep it themselves.
    key: Option<String>,
    account: Option<Account>,
    /// When `account` was asked for, in seconds since 1970.
    fetched: u64,
    playlists: HashMap<String, SavedPlaylist>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedPlaylist {
    found: OnlineSongs,
    fetched: u64,
    has_videos: bool,
    /// The songs of the videos in it, to find new ones faster.
    versions: Versions,
}

impl Saved {
    fn forget_old(&mut self, now: u64) {
        let is_kept = |fetched: u64| now.saturating_sub(fetched) < KEPT_FOR;
        if !is_kept(self.fetched) {
            // They are still logged in, so it comes back with the next answer.
            self.account = self.account.as_ref().map(|_| Account::default());
        }
        self.playlists.retain(|_, list| is_kept(list.fetched));
    }

    fn forget_account(&mut self) {
        *self = Self {
            client: self.client.take(),
            ..Self::default()
        };
    }
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |time| time.as_secs())
}

/// Saves a file that only the user can read.
fn save_private(file: &Path, content: &[u8]) -> io::Result<()> {
    let new = file.with_extension("new");
    // Its rights are set only when it is made.
    match std::fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(content)?;
    std::fs::rename(&new, file)
}

impl GoogleAccount {
    pub fn open(data_folder: &Path) -> Self {
        let file = data_folder.join("account.json");
        let mut saved: Saved = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        saved.forget_old(now());
        Self {
            google: Arc::default(),
            file,
            saved: Mutex::new(saved),
            access: Mutex::default(),
            is_stopped: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Saved)) -> Result<(), String> {
        let mut saved = self.lock();
        change(&mut saved);
        let text = serde_json::to_vec(&*saved).map_err(|error| error.to_string())?;
        save_private(&self.file, &text)
            .map_err(|error| format!("The login could not be saved: {error}"))
    }

    pub fn login(&self) -> Login {
        let saved = self.lock();
        Login {
            needs_client: cfg!(desktop) && saved.client.is_none(),
            account: saved.account.clone(),
        }
    }

    fn set_access(&self, access: Option<String>) {
        *self.access.lock().unwrap_or_else(PoisonError::into_inner) =
            access.map(|access| (access, Instant::now()));
    }

    fn known_access(&self) -> Option<String> {
        let access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        let (access, since) = access.as_ref()?;
        (since.elapsed() < ACCESS_FOR).then(|| access.clone())
    }

    async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&Google) -> Result<T, GoogleError> + Send + 'static,
    ) -> Result<T, String> {
        let google = Arc::clone(&self.google);
        let answer = tauri::async_runtime::spawn_blocking(move || question(&google))
            .await
            .map_err(|error| error.to_string())?;
        if let Err(GoogleError::LoggedOut) = answer {
            // The user may have ended it on Google's website.
            self.set_access(None);
            self.change(Saved::forget_account)?;
        }
        answer.map_err(|error| error.to_string())
    }

    /// What opens the user's data for the next hour.
    async fn access(&self, app: &AppHandle) -> Result<String, String> {
        if let Some(access) = self.known_access() {
            return Ok(access);
        }
        #[cfg(target_os = "android")]
        let access = match crate::android::google_access(app, false).await? {
            Some(access) => access,
            None => {
                self.change(Saved::forget_account)?;
                return Err(EXPIRED.to_owned());
            }
        };
        #[cfg(not(target_os = "android"))]
        let access = {
            let _ = app;
            let (client, key) = {
                let saved = self.lock();
                let keys = saved.client.clone().zip(saved.key.clone());
                keys.ok_or(EXPIRED)?
            };
            self.ask(move |google| google.access(&client, &key)).await?
        };
        self.set_access(Some(access.clone()));
        Ok(access)
    }

    /// Gets the name and the playlists.
    async fn refresh(&self, app: &AppHandle) -> Result<(), String> {
        let access = self.access(app).await?;
        let account = self.ask(move |google| {
            let likes = OnlinePlaylist {
                id: LIKES.to_owned(),
                title: "Liked music".to_owned(),
                length: None,
                artwork: None,
            };
            let mut playlists = vec![likes];
            playlists.extend(google.playlists(&access)?);
            let name = google.name(&access)?;
            Ok(Account { name, playlists })
        });
        let account = account.await?;
        self.change(|saved| {
            saved.account = Some(account);
            saved.fetched = now();
        })
    }

    /// Gets the keys on a computer, in the browser.
    #[cfg(not(target_os = "android"))]
    async fn log_in(&self, app: &AppHandle, client: Option<GoogleClient>) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt;

        let client = client.or_else(|| self.lock().client.clone());
        let client = client.ok_or("ZOFIO needs a client ID from Google first")?;
        let is_stopped = Arc::new(AtomicBool::new(false));
        let before = std::mem::replace(
            &mut *self
                .is_stopped
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            Arc::clone(&is_stopped),
        );
        before.store(true, Ordering::Relaxed);
        let login = self
            .google
            .begin_login(&client)
            .map_err(|error| error.to_string())?;
        app.opener()
            .open_url(&login.page, None::<&str>)
            .map_err(|error| error.to_string())?;
        let key = self
            .ask({
                let client = client.clone();
                move |google| google.finish_login(&client, login, &is_stopped)
            })
            .await?;
        self.set_access(None);
        // Only now is it clear that the client is right. A wrong one must not be used again.
        self.change(|saved| {
            saved.client = Some(client);
            saved.key = Some(key);
        })
    }

    #[cfg(target_os = "android")]
    async fn log_in(&self, app: &AppHandle, _: Option<GoogleClient>) -> Result<(), String> {
        let access = crate::android::google_access(app, true).await?;
        self.set_access(Some(access.ok_or("The login was cancelled.")?));
        Ok(())
    }
}

/// Waits until the user has logged in, or given up. `client` is needed only once.
#[tauri::command]
pub async fn log_in(
    app: AppHandle,
    account: State<'_, GoogleAccount>,
    client: Option<GoogleClient>,
) -> Result<Login, String> {
    let client = client.map(|client| GoogleClient {
        id: client.id.trim().to_owned(),
        secret: client.secret.trim().to_owned(),
    });
    if client.as_ref().is_some_and(|client| !is_client(client)) {
        return Err("This is not a client ID. It ends with .apps.googleusercontent.com".to_owned());
    }
    account.log_in(&app, client).await?;
    account.refresh(&app).await?;
    Ok(account.login())
}

fn is_client(client: &GoogleClient) -> bool {
    client.id.ends_with(".apps.googleusercontent.com") && !client.secret.is_empty()
}

/// Ends a login that waits for the user.
#[tauri::command]
pub fn stop_login(account: State<GoogleAccount>) {
    let is_stopped = account.is_stopped.lock();
    is_stopped
        .unwrap_or_else(PoisonError::into_inner)
        .store(true, Ordering::Relaxed);
}

/// Ends the app's access to the account, and deletes everything that came from it.
#[tauri::command]
pub async fn log_out(app: AppHandle, account: State<'_, GoogleAccount>) -> Result<Login, String> {
    // Phones have no key, but what it opens does the same here.
    let key = account.lock().key.clone();
    let key = match key {
        Some(key) => Ok(key),
        None => account.access(&app).await,
    };
    account.change(Saved::forget_account)?;
    account.set_access(None);
    let told = match key {
        Ok(key) => {
            #[cfg(target_os = "android")]
            crate::android::forget_google_access(&app, key.clone()).await?;
            account.ask(move |google| google.log_out(&key)).await
        }
        Err(error) => Err(error),
    };
    told.map_err(|_| {
        "You are logged out here, but Google could not be told. You can also remove ZOFIO in \
         your Google account, under \"Third-party apps and services\"."
            .to_owned()
    })?;
    Ok(account.login())
}

/// Brings the account up to date if it has been a while.
#[tauri::command]
pub async fn refresh_account(
    app: AppHandle,
    account: State<'_, GoogleAccount>,
) -> Result<Login, String> {
    let (is_logged_in, fetched) = {
        let saved = account.lock();
        (saved.account.is_some(), saved.fetched)
    };
    if is_logged_in && now().saturating_sub(fetched) > FRESH_FOR {
        let result = account.refresh(&app).await;
        // Without an answer, what is known stays as it is.
        if let Err(text) = result
            && account.login().account.is_none()
        {
            let is_error = true;
            playback::send(&app, events::NOTICE, Notice { text, is_error });
        }
    }
    Ok(account.login())
}

/// The songs in one of the user's playlists on YouTube.
#[tauri::command]
pub async fn account_playlist(
    app: AppHandle,
    account: State<'_, GoogleAccount>,
    id: String,
    again: bool,
) -> Result<OnlineSongs, String> {
    let has_videos = app.state::<Library>().wants_videos();
    let before = account.lock().playlists.get(&id).cloned();
    if let Some(list) = &before
        && !again
        && !list.found.is_unfinished
        && list.has_videos == has_videos
        && now().saturating_sub(list.fetched) < SONGS_FRESH_FOR
    {
        return Ok(list.found.clone());
    }
    let access = account.access(&app).await?;
    let wanted = id.clone();
    let videos = account
        .ask(move |google| google.music_in(&access, &wanted))
        .await?;
    let online = app.state::<Online>();
    let entries = online.ask(move |music| music.videos(&videos)).await?;
    let mut versions = before.map(|list| list.versions).unwrap_or_default();
    let mut known = app.state::<Library>().song_versions();
    known.extend(versions.clone());
    let found = online::find_songs(&app, entries, known).await;
    if let Some(problem) = &found.problem
        && found.songs.is_empty()
    {
        return Err(problem.to_string());
    }
    versions.extend(found.versions);
    let list = SavedPlaylist {
        found: OnlineSongs {
            songs: found.songs,
            left_out: found.left_out,
            is_unfinished: found.is_unfinished,
        },
        fetched: now(),
        has_videos,
        versions,
    };
    let songs = list.found.clone();
    // The user may have logged out in the meantime.
    account.change(|saved| {
        if saved.account.is_some() {
            saved.playlists.insert(id, list);
        }
    })?;
    Ok(songs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(fetched: u64) -> SavedPlaylist {
        SavedPlaylist {
            found: OnlineSongs::default(),
            fetched,
            has_videos: false,
            versions: Versions::new(),
        }
    }

    fn saved(fetched: u64) -> Saved {
        let name = Some("Rain".to_owned());
        Saved {
            client: Some(GoogleClient {
                id: "test.apps.googleusercontent.com".to_owned(),
                secret: "test".to_owned(),
            }),
            key: Some("test".to_owned()),
            account: Some(Account {
                name,
                playlists: Vec::new(),
            }),
            fetched,
            playlists: HashMap::from([
                ("old".to_owned(), list(fetched)),
                ("new".to_owned(), list(fetched + KEPT_FOR)),
            ]),
        }
    }

    #[test]
    fn nothing_is_kept_longer_than_allowed() {
        let mut saved = saved(1000);
        saved.forget_old(1000 + KEPT_FOR - 1);
        assert_eq!(saved.playlists.len(), 2);
        saved.forget_old(1000 + KEPT_FOR);
        assert_eq!(saved.account, Some(Account::default()), "still logged in");
        assert_eq!(saved.playlists.keys().collect::<Vec<_>>(), ["new"]);
        assert!(saved.key.is_some());
    }

    #[test]
    fn logging_out_leaves_only_the_client() {
        let folder = tempfile::tempdir().expect("a folder");
        let account = GoogleAccount::open(folder.path());
        assert_eq!(
            account.login(),
            Login {
                needs_client: true,
                account: None
            }
        );
        account.change(|file| *file = saved(now())).expect("saved");

        let account = GoogleAccount::open(folder.path());
        assert!(account.login().account.is_some() && !account.login().needs_client);
        account.change(Saved::forget_account).expect("saved");
        let text = std::fs::read_to_string(&account.file).expect("a file");
        assert!(
            !text.contains("Rain") && !text.contains("\"old\""),
            "{text}"
        );
        let account = GoogleAccount::open(folder.path());
        assert_eq!(account.login(), Login::default());
        assert!(account.lock().key.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().expect("a folder");
        let account = GoogleAccount::open(folder.path());
        // Also when somebody has put a file there.
        std::fs::write(account.file.with_extension("new"), "x").expect("written");
        account.change(|_| ()).expect("saved");
        let rights = std::fs::metadata(&account.file).expect("a file");
        assert_eq!(rights.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn only_a_client_id_is_accepted() {
        let client = |id: &str, secret: &str| GoogleClient {
            id: id.to_owned(),
            secret: secret.to_owned(),
        };
        assert!(is_client(&client("1-a.apps.googleusercontent.com", "x")));
        assert!(!is_client(&client("1-a.apps.googleusercontent.com", "")));
        assert!(!is_client(&client("somebody@example.com", "x")));
    }
}
