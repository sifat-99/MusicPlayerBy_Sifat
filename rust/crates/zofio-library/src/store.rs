use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, Transaction, params};
use thiserror::Error;
use zofio_core::{Favorites, Playlist, Queue, Session, Settings, Track, TrackKey};

/// One entry per schema version. Only ever append: released entries must not change.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE settings (
        name  TEXT PRIMARY KEY,
        value TEXT NOT NULL              -- JSON
    ) STRICT;
    CREATE TABLE tracks (
        key         TEXT PRIMARY KEY,
        track       TEXT NOT NULL,       -- JSON
        size_bytes  INTEGER,
        modified_ms INTEGER
    ) STRICT;
    CREATE TABLE favorites (
        key      TEXT PRIMARY KEY,
        track    TEXT NOT NULL,          -- JSON
        position INTEGER NOT NULL
    ) STRICT;
",
    "
    CREATE TABLE session (               -- what was playing; one row, or none
        id          INTEGER PRIMARY KEY CHECK (id = 1),
        queue       TEXT NOT NULL,       -- JSON
        place       INTEGER NOT NULL,
        position_ms INTEGER NOT NULL,
        duration_ms INTEGER,
        speed       REAL NOT NULL,
        pitch       REAL NOT NULL
    ) STRICT;
    CREATE TABLE history (
        key       TEXT PRIMARY KEY,
        track     TEXT NOT NULL,         -- JSON
        plays     INTEGER NOT NULL,
        last_play INTEGER NOT NULL       -- counts up with every play
    ) STRICT;
    CREATE TABLE playlists (
        id     INTEGER PRIMARY KEY AUTOINCREMENT,
        name   TEXT NOT NULL,
        tracks TEXT NOT NULL             -- JSON
    ) STRICT;
",
    "
    ALTER TABLE playlists ADD COLUMN online_id TEXT;
    CREATE TABLE song_versions (         -- which song a video on YouTube shows
        video TEXT PRIMARY KEY,
        track TEXT                       -- JSON, or NULL if there is no such song
    ) STRICT;
",
];

/// Songs that were not played for the longest time are forgotten beyond this number.
const MAX_HISTORY: i64 = 500;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("stored data could not be read: {0}")]
    Data(#[from] serde_json::Error),
    #[error(
        "the database was made by a newer version of ZOFIO (schema {found}, supported {supported})"
    )]
    TooNew { found: u32, supported: u32 },
}

/// Size and modification time, used to skip unchanged files when rescanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size_bytes: i64,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedTrack {
    pub track: Track,
    /// `None` for tracks that are not plain files.
    pub stamp: Option<FileStamp>,
}

pub struct Store {
    connection: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // Playback is saved often. This way that needs no waiting for the disk, and only a
        // power cut could lose the last few changes.
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        Self::prepare(connection)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, StoreError> {
        connection.busy_timeout(Duration::from_secs(5))?;
        let found: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let supported = MIGRATIONS.len() as u32;
        if found > supported {
            return Err(StoreError::TooNew { found, supported });
        }
        let transaction = connection.transaction()?;
        for migration in &MIGRATIONS[found as usize..] {
            transaction.execute_batch(migration)?;
        }
        transaction.pragma_update(None, "user_version", supported)?;
        transaction.commit()?;
        Ok(Self { connection })
    }

    /// Returns the defaults for anything not saved yet.
    pub fn settings(&self) -> Result<Settings, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT name, value FROM settings")?;
        let mut rows = statement.query([])?;
        let mut values = serde_json::Map::new();
        while let Some(row) = rows.next()? {
            let value: String = row.get(1)?;
            values.insert(row.get(0)?, serde_json::from_str(&value)?);
        }
        let settings: Settings = serde_json::from_value(values.into())?;
        Ok(settings.normalized())
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<(), StoreError> {
        let settings = serde_json::to_value(settings.clone().normalized())?;
        self.write(|transaction| {
            let mut statement = transaction
                .prepare("INSERT OR REPLACE INTO settings (name, value) VALUES (?1, ?2)")?;
            for (name, value) in settings.as_object().into_iter().flatten() {
                statement.execute(params![name, value.to_string()])?;
            }
            Ok(())
        })
    }

    pub fn favorites(&self) -> Result<Favorites, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT track FROM favorites ORDER BY position")?;
        let mut rows = statement.query([])?;
        let mut tracks: Vec<Track> = Vec::new();
        while let Some(row) = rows.next()? {
            tracks.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
        }
        Ok(Favorites::new(tracks))
    }

    pub fn save_favorites(&mut self, favorites: &Favorites) -> Result<(), StoreError> {
        self.write(|transaction| {
            transaction.execute("DELETE FROM favorites", [])?;
            let mut statement = transaction
                .prepare("INSERT INTO favorites (key, track, position) VALUES (?1, ?2, ?3)")?;
            for (position, track) in favorites.tracks().iter().enumerate() {
                statement.execute(params![
                    track.key().as_str(),
                    serde_json::to_string(track)?,
                    position as i64
                ])?;
            }
            Ok(())
        })
    }

    /// What was playing when this was last saved. A damaged queue is as good as none.
    pub fn session(&self) -> Result<Option<Session>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT queue, place, position_ms, duration_ms, speed, pitch FROM session")?;
        let mut rows = statement.query([])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let Ok(mut queue) = serde_json::from_str::<Queue>(&row.get::<_, String>(0)?) else {
            return Ok(None);
        };
        queue.set_place(row.get::<_, i64>(1)? as usize);
        Ok(Some(Session {
            queue,
            position_ms: row.get::<_, i64>(2)? as u64,
            duration_ms: row.get::<_, Option<i64>>(3)?.map(|length| length as u64),
            speed: row.get(4)?,
            pitch: row.get(5)?,
        }))
    }

    pub fn save_session(&mut self, session: Option<&Session>) -> Result<(), StoreError> {
        self.write(|transaction| {
            transaction.execute("DELETE FROM session", [])?;
            let Some(session) = session else {
                return Ok(());
            };
            transaction.execute(
                "INSERT INTO session (id, queue, place, position_ms, duration_ms, speed, pitch)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    serde_json::to_string(&session.queue)?,
                    session.queue.place() as i64,
                    session.position_ms as i64,
                    session.duration_ms.map(|length| length as i64),
                    session.speed,
                    session.pitch
                ],
            )?;
            Ok(())
        })
    }

    /// Saves only how far playback has come, which is much less work.
    pub fn save_progress(&mut self, place: usize, position_ms: u64) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE session SET place = ?1, position_ms = ?2",
            params![place as i64, position_ms as i64],
        )?;
        Ok(())
    }

    /// Remembers that a song was played.
    pub fn add_to_history(&mut self, track: &Track) -> Result<(), StoreError> {
        self.write(|transaction| {
            transaction.execute(
                "INSERT INTO history (key, track, plays, last_play)
                 VALUES (?1, ?2, 1, (SELECT coalesce(max(last_play), 0) + 1 FROM history))
                 ON CONFLICT (key) DO UPDATE SET
                     track = excluded.track,
                     plays = plays + 1,
                     last_play = excluded.last_play",
                params![track.key().as_str(), serde_json::to_string(track)?],
            )?;
            transaction.execute(
                "DELETE FROM history WHERE key NOT IN
                     (SELECT key FROM history ORDER BY last_play DESC LIMIT ?1)",
                [MAX_HISTORY],
            )?;
            Ok(())
        })
    }

    /// The songs played last, newest first.
    pub fn recent(&self, count: usize) -> Result<Vec<Track>, StoreError> {
        self.history("last_play DESC", count)
    }

    /// The songs played most often.
    pub fn most_played(&self, count: usize) -> Result<Vec<Track>, StoreError> {
        self.history("plays DESC, last_play DESC", count)
    }

    fn history(&self, order: &str, count: usize) -> Result<Vec<Track>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT track FROM history ORDER BY {order} LIMIT ?1"
        ))?;
        let mut rows = statement.query([i64::try_from(count).unwrap_or(i64::MAX)])?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next()? {
            tracks.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
        }
        Ok(tracks)
    }

    /// The songs that videos on YouTube show, by the videos' ids.
    pub fn song_versions(&self) -> Result<HashMap<String, Option<Track>>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT video, track FROM song_versions")?;
        let mut rows = statement.query([])?;
        let mut versions = HashMap::new();
        while let Some(row) = rows.next()? {
            let track: Option<String> = row.get(1)?;
            let track = track
                .map(|track| serde_json::from_str(&track))
                .transpose()?;
            versions.insert(row.get(0)?, track);
        }
        Ok(versions)
    }

    pub fn add_song_versions(
        &mut self,
        versions: &HashMap<String, Option<Track>>,
    ) -> Result<(), StoreError> {
        self.write(|transaction| {
            let mut statement = transaction
                .prepare("INSERT OR REPLACE INTO song_versions (video, track) VALUES (?1, ?2)")?;
            for (video, track) in versions {
                let track = track.as_ref().map(serde_json::to_string).transpose()?;
                statement.execute(params![video, track])?;
            }
            Ok(())
        })
    }

    /// The user's playlists, oldest first.
    pub fn playlists(&self) -> Result<Vec<Playlist>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, tracks, online_id FROM playlists ORDER BY id")?;
        let mut rows = statement.query([])?;
        let mut playlists = Vec::new();
        while let Some(row) = rows.next()? {
            playlists.push(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                tracks: serde_json::from_str(&row.get::<_, String>(2)?)?,
                online_id: row.get(3)?,
            });
        }
        Ok(playlists)
    }

    /// `online_id` is the playlist on YouTube that this one follows.
    pub fn add_playlist(
        &mut self,
        name: &str,
        tracks: &[Track],
        online_id: Option<&str>,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO playlists (name, tracks, online_id) VALUES (?1, ?2, ?3)",
            params![name, serde_json::to_string(tracks)?, online_id],
        )?;
        Ok(())
    }

    /// Changes nothing if the playlist no longer exists.
    pub fn save_playlist(&mut self, playlist: &Playlist) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE playlists SET name = ?2, tracks = ?3 WHERE id = ?1",
            params![
                playlist.id,
                playlist.name,
                serde_json::to_string(&playlist.tracks)?
            ],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&mut self, id: i64) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn tracks(&self) -> Result<Vec<Track>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT track FROM tracks ORDER BY key")?;
        let mut rows = statement.query([])?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next()? {
            tracks.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
        }
        Ok(tracks)
    }

    /// The stamp each file had when it was last indexed.
    pub fn file_stamps(&self) -> Result<HashMap<TrackKey, FileStamp>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT key, size_bytes, modified_ms FROM tracks
             WHERE size_bytes IS NOT NULL AND modified_ms IS NOT NULL",
        )?;
        let stamps = statement
            .query_map([], |row| {
                let key: String = row.get(0)?;
                let stamp = FileStamp {
                    size_bytes: row.get(1)?,
                    modified_ms: row.get(2)?,
                };
                Ok((key.into(), stamp))
            })?
            .collect::<Result<_, _>>()?;
        Ok(stamps)
    }

    /// Saves one scan's results in a single step: all of it is stored, or none.
    pub fn update_tracks(
        &mut self,
        changed: &[IndexedTrack],
        removed: &[TrackKey],
    ) -> Result<(), StoreError> {
        self.write(|transaction| {
            let mut delete = transaction.prepare("DELETE FROM tracks WHERE key = ?1")?;
            for key in removed {
                delete.execute([key.as_str()])?;
            }
            let mut upsert = transaction.prepare(
                "INSERT OR REPLACE INTO tracks (key, track, size_bytes, modified_ms)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for IndexedTrack { track, stamp } in changed {
                upsert.execute(params![
                    track.key().as_str(),
                    serde_json::to_string(track)?,
                    stamp.map(|s| s.size_bytes),
                    stamp.map(|s| s.modified_ms)
                ])?;
            }
            Ok(())
        })
    }

    /// Runs `work` in a transaction, which is undone if it fails.
    fn write(
        &mut self,
        work: impl FnOnce(&Transaction<'_>) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        work(&transaction)?;
        transaction.commit()?;
        Ok(())
    }
}
