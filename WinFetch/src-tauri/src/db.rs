use crate::models::{
    default_app_data_dir, DownloadPreferences, DownloadRecord, DownloadSample, DownloadState,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open_default() -> Result<Self, String> {
        let dir = default_app_data_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Self::open_path(&dir.join("winfetch.db"))
    }

    pub fn open_path(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        db.recover_interrupted()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                url_string TEXT NOT NULL,
                file_name TEXT NOT NULL,
                destination_path TEXT NOT NULL,
                state TEXT NOT NULL,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                started_at INTEGER,
                completed_at INTEGER,
                peak_speed REAL,
                error_message TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_downloads_created_at ON downloads(created_at);

            CREATE TABLE IF NOT EXISTS download_samples (
                id TEXT PRIMARY KEY,
                record_id TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                downloaded_bytes INTEGER NOT NULL,
                speed REAL NOT NULL,
                state TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_samples_record_ts ON download_samples(record_id, timestamp);

            CREATE TABLE IF NOT EXISTS preferences (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| e.to_string())
    }

    /// Marks any downloads left in `downloading` state from an unclean exit as `paused`
    /// so they can be cleanly resumed or inspected on startup.
    pub fn recover_interrupted(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE downloads SET state = 'paused' WHERE state = 'downloading'",
            [],
        )
        .map_err(|e| e.to_string())
    }

    pub fn list_records(&self) -> Result<Vec<DownloadRecord>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, url_string, file_name, destination_path, state, total_bytes,
                        downloaded_bytes, created_at, started_at, completed_at, peak_speed, error_message
                 FROM downloads ORDER BY created_at ASC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                let state_str: String = row.get(4)?;
                Ok(DownloadRecord {
                    id: row.get(0)?,
                    url_string: row.get(1)?,
                    file_name: row.get(2)?,
                    destination_path: row.get(3)?,
                    state: DownloadState::from_str(&state_str),
                    total_bytes: row.get(5)?,
                    downloaded_bytes: row.get(6)?,
                    created_at: row.get(7)?,
                    started_at: row.get(8)?,
                    completed_at: row.get(9)?,
                    peak_speed: row.get(10)?,
                    error_message: row.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn upsert_record(&self, r: &DownloadRecord) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO downloads (
                id, url_string, file_name, destination_path, state, total_bytes,
                downloaded_bytes, created_at, started_at, completed_at, peak_speed, error_message
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                url_string = excluded.url_string,
                file_name = excluded.file_name,
                destination_path = excluded.destination_path,
                state = excluded.state,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                started_at = excluded.started_at,
                completed_at = excluded.completed_at,
                peak_speed = excluded.peak_speed,
                error_message = excluded.error_message",
            params![
                r.id,
                r.url_string,
                r.file_name,
                r.destination_path,
                r.state.as_str(),
                r.total_bytes,
                r.downloaded_bytes,
                r.created_at,
                r.started_at,
                r.completed_at,
                r.peak_speed,
                r.error_message,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_record(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn insert_samples(&self, samples: &[DownloadSample]) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO download_samples (id, record_id, timestamp, downloaded_bytes, speed, state)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| e.to_string())?;
            for s in samples {
                stmt.execute(params![
                    s.id,
                    s.record_id,
                    s.timestamp,
                    s.downloaded_bytes,
                    s.speed,
                    s.state.as_str(),
                ])
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn list_samples(&self) -> Result<Vec<DownloadSample>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, record_id, timestamp, downloaded_bytes, speed, state
                 FROM download_samples ORDER BY timestamp ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let state_str: String = row.get(5)?;
                Ok(DownloadSample {
                    id: row.get(0)?,
                    record_id: row.get(1)?,
                    timestamp: row.get(2)?,
                    downloaded_bytes: row.get(3)?,
                    speed: row.get(4)?,
                    state: DownloadState::from_str(&state_str),
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn load_preferences(&self) -> Result<DownloadPreferences, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM preferences WHERE key = 'app_preferences'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        match raw {
            Some(json) => serde_json::from_str(&json).map_err(|e| e.to_string()),
            None => Ok(DownloadPreferences::default()),
        }
    }

    pub fn save_preferences(&self, prefs: &DownloadPreferences) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let json = serde_json::to_string(prefs).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO preferences (key, value) VALUES ('app_preferences', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_and_recovery_work() {
        let db = Db::open_in_memory().unwrap();
        let rec = DownloadRecord {
            id: "r1".into(),
            url_string: "https://example.com/file.zip".into(),
            file_name: "file.zip".into(),
            destination_path: "C:\\Downloads\\file.zip".into(),
            state: DownloadState::Downloading,
            total_bytes: 1024,
            downloaded_bytes: 512,
            created_at: 1000,
            started_at: Some(1001),
            completed_at: None,
            peak_speed: Some(256.0),
            error_message: None,
        };
        db.upsert_record(&rec).unwrap();
        assert_eq!(db.recover_interrupted().unwrap(), 1);

        let list = db.list_records().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state, DownloadState::Paused);

        let prefs = DownloadPreferences {
            download_location_path: "D:\\Downloads".into(),
            rate_limit_bps: 1_000_000.0,
            max_connections: 16,
            ask_before_captured_download: false,
        };
        db.save_preferences(&prefs).unwrap();
        let loaded = db.load_preferences().unwrap();
        assert_eq!(loaded.max_connections, 16);
        assert!(!loaded.ask_before_captured_download);
    }
}
