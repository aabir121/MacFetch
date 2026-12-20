use crate::db::Db;
use crate::engine::SegmentDownloader;
use crate::models::{
    DownloadConnectionSnapshot, DownloadKind, DownloadPreferences, DownloadRecord, DownloadSample,
    DownloadState, TorrentFileInfo,
};
use crate::torrent_client::TorrentClient;
use chrono::Utc;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub id: String,
    pub downloaded_bytes: i64,
    pub total_bytes: i64,
    pub speed: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionsEvent {
    pub id: String,
    pub snapshot: DownloadConnectionSnapshot,
}

/// Live BitTorrent telemetry pushed to the frontend every tick.
mod torrent_os_handler {
    pub fn apply(enabled: bool) {
        #[cfg(target_os = "windows")]
        windows_impl::apply(enabled);
        #[cfg(not(target_os = "windows"))]
        let _ = enabled;
    }

    #[cfg(target_os = "windows")]
    mod windows_impl {
        use std::process::Command;

        fn run_reg(args: &[&str]) -> bool {
            Command::new("reg")
                .args(args)
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        }

        fn query_reg(path: &str) -> String {
            match Command::new("reg").args(["query", path, "/ve"]).output() {
                Ok(output) if output.status.success() => {
                    String::from_utf8_lossy(&output.stdout).into_owned()
                }
                _ => String::new(),
            }
        }

        fn current_exe_string() -> String {
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "WinFetch.exe".to_string())
        }

        fn register(exe: &str) {
            let open_command = format!("\"{exe}\" \"%1\"");
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\magnet",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                "URL:Magnet Protocol",
                "/f",
            ]);
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\magnet",
                "/v",
                "URL Protocol",
                "/t",
                "REG_SZ",
                "/d",
                "",
                "/f",
            ]);
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\magnet\shell\open\command",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                open_command.as_str(),
                "/f",
            ]);
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\.torrent",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                "WinFetch.Torrent",
                "/f",
            ]);
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\WinFetch.Torrent",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                "BitTorrent metadata",
                "/f",
            ]);
            run_reg(&[
                "add",
                r"HKCU\Software\Classes\WinFetch.Torrent\shell\open\command",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                open_command.as_str(),
                "/f",
            ]);
        }

        fn unregister() {
            let magnet = query_reg(r"HKCU\Software\Classes\magnet\shell\open\command");
            if magnet.to_ascii_lowercase().contains("winfetch") {
                run_reg(&["delete", r"HKCU\Software\Classes\magnet", "/f"]);
            }
            let torrent = query_reg(r"HKCU\Software\Classes\.torrent");
            if torrent.to_ascii_lowercase().contains("winfetch") {
                run_reg(&["delete", r"HKCU\Software\Classes\.torrent", "/f"]);
                run_reg(&["delete", r"HKCU\Software\Classes\WinFetch.Torrent", "/f"]);
            }
        }

        pub fn apply(enabled: bool) {
            if enabled {
                register(&current_exe_string());
            } else {
                unregister();
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentStatusEvent {
    pub id: String,
    pub info_hash: String,
    pub state: DownloadState,
    pub upload_speed: Option<f64>,
    pub peers: Option<u64>,
    pub seeders: Option<u64>,
    pub leechers: Option<u64>,
    pub ratio: Option<f64>,
    pub uploaded_bytes: i64,
    pub finished: bool,
}

struct ManagerInner {
    db: Db,
    engine: SegmentDownloader,
    torrent: TorrentClient,
    records: Vec<DownloadRecord>,
    preferences: DownloadPreferences,
    jobs: HashMap<String, CancellationToken>,
    /// info_hash -> librqbit torrent id.
    torrent_ids: HashMap<String, usize>,
    last_bytes: HashMap<String, i64>,
    max_concurrent: usize,
}

#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<Mutex<ManagerInner>>,
    app: AppHandle,
}

impl DownloadManager {
    pub fn new(db: Db, app: AppHandle) -> Result<Self, String> {
        let records = db.list_records()?;
        let preferences = db.load_preferences()?;
        let torrent = TorrentClient::new();
        if preferences.torrent_register_os_handler {
            torrent_os_handler::apply(true);
        }
        let manager = Self {
            inner: Arc::new(Mutex::new(ManagerInner {
                db,
                engine: SegmentDownloader::new(),
                torrent: torrent.clone(),
                records,
                preferences,
                jobs: HashMap::new(),
                torrent_ids: HashMap::new(),
                last_bytes: HashMap::new(),
                max_concurrent: 3,
            })),
            app,
        };

        // Start the shared BitTorrent sidecar and reconcile persisted torrents.
        let mgr = manager.clone();
        let app_handle = manager.app.clone();
        tauri::async_runtime::spawn(async move {
            let prefs = mgr.get_preferences().await;
            if let Err(err) = torrent.start(&app_handle, &prefs).await {
                eprintln!("fetch-torrentd unavailable: {err}");
                return;
            }
            let _ = torrent.update_config(&prefs).await;
            mgr.restore_torrents().await;
        });

        manager.spawn_ticker();
        Ok(manager)
    }

    fn spawn_ticker(&self) {
        let mgr = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                interval.tick().await;
                mgr.on_tick().await;
            }
        });
    }

    async fn restore_torrents(&self) {
        let records = self.list_records().await;
        for rec in records {
            if rec.kind != DownloadKind::Torrent {
                continue;
            }
            if !matches!(
                rec.state,
                DownloadState::Queued
                    | DownloadState::Metadata
                    | DownloadState::Verifying
                    | DownloadState::Downloading
                    | DownloadState::Paused
                    | DownloadState::Seeding
            ) {
                continue;
            }
            let paused = rec.state == DownloadState::Paused;
            let _ = self.start_torrent(rec, paused).await;
        }
    }

    async fn mutate_record<F: FnOnce(&mut DownloadRecord)>(&self, id: &str, f: F) -> Option<DownloadRecord> {
        let clone = {
            let mut guard = self.inner.lock().await;
            let rec = guard.records.iter_mut().find(|r| r.id == id)?;
            f(rec);
            let clone = rec.clone();
            let _ = guard.db.upsert_record(&clone);
            clone
        };
        let _ = self.app.emit("download:updated", &clone);
        Some(clone)
    }

    /// Applies the latest 1 Hz torrent snapshot to matching records.
    async fn sync_torrents(&self) {
        let client = { self.inner.lock().await.torrent.clone() };
        if !client.is_running().await {
            return;
        }
        let statuses = client.latest_snapshot().await;
        if statuses.is_empty() {
            return;
        }

        let now = Utc::now().timestamp();
        let mut changed: Vec<DownloadRecord> = Vec::new();
        let mut status_events: Vec<TorrentStatusEvent> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for status in statuses {
                guard
                    .torrent_ids
                    .insert(status.info_hash.clone(), status.torrent_id);
                let Some(rec) = guard.records.iter_mut().find(|r| {
                    r.kind == DownloadKind::Torrent
                        && r.info_hash.as_deref() == Some(status.info_hash.as_str())
                }) else {
                    continue;
                };

                let new_state = map_torrent_state(&status.state);
                let total = status.total_bytes as i64;
                let downloaded = status.downloaded_bytes as i64;
                let uploaded = status.uploaded_bytes as i64;
                status_events.push(TorrentStatusEvent {
                    id: rec.id.clone(),
                    info_hash: status.info_hash.clone(),
                    state: new_state,
                    upload_speed: status.upload_speed,
                    peers: status.peers,
                    seeders: status.seeders,
                    leechers: status.leechers,
                    ratio: status.ratio,
                    uploaded_bytes: uploaded,
                    finished: status.finished,
                });
                let error = if new_state == DownloadState::Failed {
                    Some(
                        status
                            .error_message
                            .clone()
                            .unwrap_or_else(|| "Torrent failed".to_string()),
                    )
                } else {
                    status.error_message.clone()
                };
                let name = if status.name.is_empty() {
                    rec.file_name.clone()
                } else {
                    status.name.clone()
                };

                let dirty = rec.state != new_state
                    || rec.total_bytes != total
                    || rec.downloaded_bytes != downloaded
                    || rec.uploaded_bytes != uploaded
                    || rec.file_name != name
                    || rec.error_message != error
                    || (rec.completed_at.is_none()
                        && status.finished
                        && matches!(new_state, DownloadState::Seeding | DownloadState::Completed));
                if !dirty {
                    continue;
                }

                rec.state = new_state;
                rec.total_bytes = total;
                rec.downloaded_bytes = downloaded;
                rec.uploaded_bytes = uploaded;
                rec.file_name = name;
                rec.error_message = error;
                if rec.started_at.is_none()
                    && matches!(
                        new_state,
                        DownloadState::Downloading | DownloadState::Seeding
                    )
                {
                    rec.started_at = Some(now);
                }
                if status.finished
                    && rec.completed_at.is_none()
                    && matches!(new_state, DownloadState::Seeding | DownloadState::Completed)
                {
                    rec.completed_at = Some(now);
                }
                let clone = rec.clone();
                changed.push(clone);
            }
            for rec in &changed {
                let _ = guard.db.upsert_record(rec);
            }
        }
        for rec in changed {
            let _ = self.app.emit("download:updated", &rec);
        }
        for status in status_events {
            let _ = self.app.emit("torrent:status", &status);
        }
    }

    async fn on_tick(&self) {
        self.sync_torrents().await;

        let now = Utc::now().timestamp();
        let mut samples_to_save = Vec::new();
        let mut events = Vec::new();
        let mut records_to_save = Vec::new();

        {
            let mut guard = self.inner.lock().await;
            let mut updates: Vec<(usize, f64)> = Vec::new();

            for (idx, rec) in guard.records.iter().enumerate() {
                let prev = guard
                    .last_bytes
                    .get(&rec.id)
                    .copied()
                    .unwrap_or(rec.downloaded_bytes);
                let delta = (rec.downloaded_bytes - prev).max(0);
                if rec.state == DownloadState::Downloading {
                    let speed = delta as f64;
                    updates.push((idx, speed));
                }
            }

            for (idx, speed) in updates {
                let rec = &mut guard.records[idx];
                rec.peak_speed = Some(rec.peak_speed.unwrap_or(0.0).max(speed));
                samples_to_save.push(DownloadSample {
                    id: Uuid::new_v4().to_string(),
                    record_id: rec.id.clone(),
                    timestamp: now,
                    downloaded_bytes: rec.downloaded_bytes,
                    speed,
                    state: rec.state,
                });
                events.push(ProgressEvent {
                    id: rec.id.clone(),
                    downloaded_bytes: rec.downloaded_bytes,
                    total_bytes: rec.total_bytes,
                    speed,
                });
                records_to_save.push(rec.clone());
            }

            let snapshot_bytes: Vec<(String, i64)> = guard
                .records
                .iter()
                .map(|r| (r.id.clone(), r.downloaded_bytes))
                .collect();
            for (id, bytes) in snapshot_bytes {
                guard.last_bytes.insert(id, bytes);
            }

            if !samples_to_save.is_empty() {
                let _ = guard.db.insert_samples(&samples_to_save);
                for rec in &records_to_save {
                    let _ = guard.db.upsert_record(rec);
                }
            }
        }

        for ev in events {
            let _ = self.app.emit("download:progress", ev);
        }
    }

    pub async fn list_records(&self) -> Vec<DownloadRecord> {
        self.inner.lock().await.records.clone()
    }

    pub async fn list_samples(&self) -> Result<Vec<DownloadSample>, String> {
        let db = self.inner.lock().await.db.clone();
        db.list_samples()
    }

    pub async fn get_preferences(&self) -> DownloadPreferences {
        self.inner.lock().await.preferences.clone()
    }

    pub async fn update_preferences(&self, prefs: DownloadPreferences) -> Result<(), String> {
        let (client, register_os_handler) = {
            let mut guard = self.inner.lock().await;
            guard.db.save_preferences(&prefs)?;
            guard.preferences = prefs.clone();
            (guard.torrent.clone(), prefs.torrent_register_os_handler)
        };
        torrent_os_handler::apply(register_os_handler);
        let _ = client.update_config(&prefs).await;
        Ok(())
    }

    pub async fn add_download(
        &self,
        url: String,
        file_name: Option<String>,
        destination_folder: Option<String>,
    ) -> Result<DownloadRecord, String> {
        let url = url.trim().to_string();
        let is_magnet = url.starts_with("magnet:");
        let torrent_name_hint = file_name
            .as_deref()
            .map(|name| name.to_ascii_lowercase().ends_with(".torrent"))
            .unwrap_or(false);
        let is_http_torrent = is_http_torrent_url(&url);
        let local_torrent = local_torrent_path(&url);
        if is_magnet || is_http_torrent || torrent_name_hint || local_torrent.is_some() {
            return self
                .add_torrent(url, local_torrent, file_name, destination_folder)
                .await;
        }

        let parsed = reqwest::Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(
                "Only http(s) URLs, magnet links, and .torrent files are supported".to_string(),
            );
        }

        let record = {
            let mut guard = self.inner.lock().await;
            if guard
                .records
                .iter()
                .any(|r| r.url_string == url && r.state != DownloadState::Failed)
            {
                return Err("Download already exists".to_string());
            }

            let resolved_name = file_name
                .and_then(|s| {
                    Path::new(&s)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                })
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    parsed
                        .path_segments()
                        .and_then(|mut segs| segs.next_back())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| "download".to_string());

            let folder = destination_folder
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(&guard.preferences.download_location_path));
            let dest_path = folder.join(&resolved_name);

            let rec = DownloadRecord {
                id: Uuid::new_v4().to_string(),
                url_string: url,
                file_name: resolved_name,
                destination_path: dest_path.to_string_lossy().into_owned(),
                state: DownloadState::Queued,
                total_bytes: 0,
                downloaded_bytes: 0,
                created_at: Utc::now().timestamp(),
                started_at: None,
                completed_at: None,
                peak_speed: None,
                error_message: None,
                kind: DownloadKind::Http,
                info_hash: None,
                uploaded_bytes: 0,
            };

            guard.db.upsert_record(&rec)?;
            guard.records.push(rec.clone());
            rec
        };

        let _ = self.app.emit("download:updated", &record);
        self.start_queued().await;
        Ok(record)
    }

    async fn add_torrent(
        &self,
        source: String,
        local_path: Option<PathBuf>,
        file_name: Option<String>,
        destination_folder: Option<String>,
    ) -> Result<DownloadRecord, String> {
        let normalized_source = match &local_path {
            Some(path) => path.to_string_lossy().into_owned(),
            None => source.clone(),
        };

        let record = {
            let mut guard = self.inner.lock().await;
            if guard.records.iter().any(|r| {
                r.url_string == normalized_source && r.state != DownloadState::Failed
            }) {
                return Err("Torrent already exists in the list".to_string());
            }

            let resolved_name = file_name
                .and_then(|s| {
                    Path::new(&s)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                })
                .map(|name| strip_torrent_extension(&name))
                .filter(|s| !s.is_empty())
                .or_else(|| magnet_display_name(&normalized_source))
                .or_else(|| http_torrent_display_name(&normalized_source))
                .or_else(|| {
                    local_path.as_ref().and_then(|p| {
                        p.file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                    })
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "torrent".to_string());

            let folder = destination_folder
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(&guard.preferences.download_location_path));
            if let Err(err) = std::fs::create_dir_all(&folder) {
                return Err(format!("Failed to create download folder: {err}"));
            }

            let now = Utc::now().timestamp();
            let rec = DownloadRecord {
                id: Uuid::new_v4().to_string(),
                url_string: normalized_source,
                file_name: resolved_name,
                // For torrents `destination_path` is the output folder; `file_name` is the
                // torrent's resolved name inside that folder.
                destination_path: folder.to_string_lossy().into_owned(),
                state: DownloadState::Queued,
                total_bytes: 0,
                downloaded_bytes: 0,
                created_at: now,
                started_at: None,
                completed_at: None,
                peak_speed: None,
                error_message: None,
                kind: DownloadKind::Torrent,
                info_hash: None,
                uploaded_bytes: 0,
            };
            guard.db.upsert_record(&rec)?;
            guard.records.push(rec.clone());
            rec
        };

        let _ = self.app.emit("download:updated", &record);
        let _ = self.start_torrent(record.clone(), false).await;
        Ok(record)
    }

    pub async fn add_torrent_file(
        &self,
        path: String,
        destination_folder: Option<String>,
    ) -> Result<DownloadRecord, String> {
        self.add_download(path, None, destination_folder).await
    }

    async fn start_torrent(&self, rec: DownloadRecord, paused: bool) -> Result<(), String> {
        let client = {
            let guard = self.inner.lock().await;
            guard.torrent.clone()
        };
        let result = if rec.url_string.starts_with("magnet:") {
            client
                .add_magnet(&rec.url_string, &rec.destination_path, paused)
                .await
        } else if rec.url_string.starts_with("http://") || rec.url_string.starts_with("https://") {
            match fetch_torrent_metadata(&rec.url_string).await {
                Ok(path) => {
                    let added = client
                        .add_torrent_file(
                            &path.to_string_lossy(),
                            &rec.destination_path,
                            None,
                            paused,
                        )
                        .await;
                    let _ = std::fs::remove_file(&path);
                    added
                }
                Err(err) => Err(err),
            }
        } else {
            let path = normalize_torrent_path(&rec.url_string);
            client
                .add_torrent_file(&path, &rec.destination_path, None, paused)
                .await
        };

        match result {
            Ok(added) => {
                if paused {
                    let _ = client.pause(added.torrent_id).await;
                }
                let changed = {
                    let mut guard = self.inner.lock().await;
                    guard
                        .torrent_ids
                        .insert(added.info_hash.clone(), added.torrent_id);
                    let now = Utc::now().timestamp();
                    if let Some(r) = guard.records.iter_mut().find(|r| r.id == rec.id) {
                        r.info_hash = Some(added.info_hash.clone());
                        if let Some(name) = added.name.filter(|n| !n.is_empty()) {
                            if r.file_name == "torrent" || r.file_name == added.info_hash {
                                r.file_name = name;
                            }
                        }
                        if !paused && r.state == DownloadState::Queued {
                            r.state = DownloadState::Downloading;
                            if r.started_at.is_none() {
                                r.started_at = Some(now);
                            }
                        } else if paused {
                            r.state = DownloadState::Paused;
                        }
                        let clone = r.clone();
                        let _ = guard.db.upsert_record(&clone);
                        clone
                    } else {
                        return Ok(());
                    }
                };
                let _ = self.app.emit("download:updated", &changed);
                Ok(())
            }
            Err(err) => {
                let changed = {
                    let mut guard = self.inner.lock().await;
                    if let Some(r) = guard.records.iter_mut().find(|r| r.id == rec.id) {
                        if !matches!(
                            r.state,
                            DownloadState::Paused | DownloadState::Cancelled
                        ) {
                            r.state = DownloadState::Failed;
                            r.error_message = Some(err.clone());
                            let clone = r.clone();
                            let _ = guard.db.upsert_record(&clone);
                            Some(clone)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(rec) = changed {
                    let _ = self.app.emit("download:updated", &rec);
                }
                Err(err)
            }
        }
    }

    pub async fn get_torrent_files(&self, id: String) -> Result<Vec<TorrentFileInfo>, String> {
        let (client, torrent_id) = {
            let guard = self.inner.lock().await;
            let rec = guard
                .records
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(|| "Download not found".to_string())?;
            let hash = rec
                .info_hash
                .as_ref()
                .ok_or_else(|| "Torrent metadata is not available yet".to_string())?;
            let tid = guard
                .torrent_ids
                .get(hash)
                .copied()
                .ok_or_else(|| "Torrent is not active".to_string())?;
            (guard.torrent.clone(), tid)
        };
        client.get_files(torrent_id).await
    }

    pub async fn set_torrent_files(
        &self,
        id: String,
        selected_indices: Vec<usize>,
    ) -> Result<(), String> {
        let (client, torrent_id) = {
            let guard = self.inner.lock().await;
            let rec = guard
                .records
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(|| "Download not found".to_string())?;
            let hash = rec
                .info_hash
                .as_ref()
                .ok_or_else(|| "Torrent metadata is not available yet".to_string())?;
            let tid = guard
                .torrent_ids
                .get(hash)
                .copied()
                .ok_or_else(|| "Torrent is not active".to_string())?;
            (guard.torrent.clone(), tid)
        };
        client.set_files(torrent_id, selected_indices).await
    }

    pub async fn pause(&self, ids: Vec<String>) {
        let mut torrent_targets: Vec<(String, Option<usize>)> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                let is_torrent = guard
                    .records
                    .iter()
                    .any(|r| r.id == id && r.kind == DownloadKind::Torrent);
                if is_torrent {
                    let in_active_state = guard.records.iter().any(|r| {
                        r.id == id
                            && matches!(
                                r.state,
                                DownloadState::Queued
                                    | DownloadState::Metadata
                                    | DownloadState::Verifying
                                    | DownloadState::Downloading
                                    | DownloadState::Seeding
                            )
                    });
                    if in_active_state {
                        let tid = guard
                            .records
                            .iter()
                            .find(|r| r.id == id)
                            .and_then(|r| r.info_hash.as_ref())
                            .and_then(|hash| guard.torrent_ids.get(hash).copied());
                        torrent_targets.push((id, tid));
                    }
                    continue;
                }
                if let Some(tok) = guard.jobs.remove(&id) {
                    tok.cancel();
                }
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    if rec.state == DownloadState::Downloading
                        || rec.state == DownloadState::Queued
                    {
                        rec.state = DownloadState::Paused;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                    }
                }
            }
        }
        if !torrent_targets.is_empty() {
            let client = { self.inner.lock().await.torrent.clone() };
            for (id, tid) in torrent_targets {
                if let Some(tid) = tid {
                    let _ = client.pause(tid).await;
                }
                self.mutate_record(&id, |r| r.state = DownloadState::Paused)
                    .await;
            }
        }
        self.start_queued().await;
    }

    pub async fn resume(&self, ids: Vec<String>) {
        let mut torrents_to_resume: Vec<(DownloadRecord, Option<usize>)> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                let Some(idx) = guard.records.iter().position(|r| r.id == id) else {
                    continue;
                };
                let kind = guard.records[idx].kind;
                if kind == DownloadKind::Torrent {
                    if matches!(
                        guard.records[idx].state,
                        DownloadState::Paused | DownloadState::Queued
                    ) {
                        guard.records[idx].state = DownloadState::Queued;
                        let clone = guard.records[idx].clone();
                        let tid = clone
                            .info_hash
                            .as_ref()
                            .and_then(|h| guard.torrent_ids.get(h).copied());
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                        torrents_to_resume.push((clone, tid));
                    }
                    continue;
                }
                if matches!(
                    guard.records[idx].state,
                    DownloadState::Paused | DownloadState::Queued
                ) {
                    guard.records[idx].state = DownloadState::Queued;
                    let clone = guard.records[idx].clone();
                    let _ = guard.db.upsert_record(&clone);
                    let _ = self.app.emit("download:updated", &clone);
                }
            }
        }
        if !torrents_to_resume.is_empty() {
            let client = { self.inner.lock().await.torrent.clone() };
            for (rec, tid) in torrents_to_resume {
                match tid {
                    Some(tid) => {
                        if let Err(err) = client.resume(tid).await {
                            self.mutate_record(&rec.id, |r| {
                                r.state = DownloadState::Failed;
                                r.error_message = Some(err);
                            })
                            .await;
                        }
                    }
                    None => {
                        let _ = self.start_torrent(rec, false).await;
                    }
                }
            }
        }
        self.start_queued().await;
    }

    pub async fn cancel(&self, ids: Vec<String>) {
        let mut torrent_targets: Vec<(String, Option<usize>)> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                let is_torrent = guard
                    .records
                    .iter()
                    .any(|r| r.id == id && r.kind == DownloadKind::Torrent);
                if is_torrent {
                    let in_active_state = guard.records.iter().any(|r| {
                        r.id == id
                            && matches!(
                                r.state,
                                DownloadState::Queued
                                    | DownloadState::Metadata
                                    | DownloadState::Verifying
                                    | DownloadState::Downloading
                                    | DownloadState::Seeding
                                    | DownloadState::Paused
                            )
                    });
                    if in_active_state {
                        let hash = guard
                            .records
                            .iter()
                            .find(|r| r.id == id)
                            .and_then(|r| r.info_hash.clone());
                        let tid = hash.and_then(|hash| guard.torrent_ids.remove(&hash));
                        torrent_targets.push((id, tid));
                    }
                    continue;
                }
                if let Some(tok) = guard.jobs.remove(&id) {
                    tok.cancel();
                }
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    if matches!(
                        rec.state,
                        DownloadState::Downloading
                            | DownloadState::Queued
                            | DownloadState::Paused
                    ) {
                        rec.state = DownloadState::Cancelled;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                    }
                }
            }
        }
        if !torrent_targets.is_empty() {
            let client = { self.inner.lock().await.torrent.clone() };
            for (id, tid) in torrent_targets {
                if let Some(tid) = tid {
                    let _ = client.remove(tid, false).await;
                }
                self.mutate_record(&id, |r| r.state = DownloadState::Cancelled)
                    .await;
            }
        }
        self.start_queued().await;
    }

    pub async fn retry(&self, ids: Vec<String>) {
        let mut torrents_to_restart: Vec<DownloadRecord> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                let is_torrent = guard
                    .records
                    .iter()
                    .any(|r| r.id == id && r.kind == DownloadKind::Torrent);
                if is_torrent {
                    let existing_hash = guard
                        .records
                        .iter()
                        .find(|r| r.id == id)
                        .and_then(|r| r.info_hash.clone());
                    if let Some(hash) = existing_hash {
                        if let Some(tid) = guard.torrent_ids.remove(&hash) {
                            let client = guard.torrent.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = client.remove(tid, false).await;
                            });
                        }
                    }
                    if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                        rec.state = DownloadState::Queued;
                        rec.error_message = None;
                        rec.total_bytes = 0;
                        rec.downloaded_bytes = 0;
                        rec.uploaded_bytes = 0;
                        rec.started_at = None;
                        rec.completed_at = None;
                        rec.peak_speed = None;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                        torrents_to_restart.push(clone);
                    }
                    continue;
                }
                if let Some(tok) = guard.jobs.remove(&id) {
                    tok.cancel();
                }
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    rec.state = DownloadState::Queued;
                    rec.error_message = None;
                    rec.total_bytes = 0;
                    rec.downloaded_bytes = 0;
                    rec.started_at = None;
                    rec.completed_at = None;
                    rec.peak_speed = None;
                    let clone = rec.clone();
                    let _ = guard.db.upsert_record(&clone);
                    let _ = self.app.emit("download:updated", &clone);
                }
            }
        }
        for rec in torrents_to_restart {
            let _ = self.start_torrent(rec, false).await;
        }
        self.start_queued().await;
    }

    pub async fn remove(&self, ids: Vec<String>, delete_files: bool) {
        let mut torrent_targets: Vec<(String, Option<usize>, String)> = Vec::new();
        {
            let mut guard = self.inner.lock().await;
            for id in &ids {
                let torrent_info = guard.records.iter().find(|r| r.id == *id).and_then(|rec| {
                    (rec.kind == DownloadKind::Torrent)
                        .then(|| (rec.info_hash.clone(), rec.file_name.clone()))
                });
                if let Some((hash, file_name)) = torrent_info {
                    let tid = hash.and_then(|hash| guard.torrent_ids.remove(&hash));
                    torrent_targets.push((id.clone(), tid, file_name));
                    let _ = guard.db.delete_record(id);
                    continue;
                }
                if let Some(tok) = guard.jobs.remove(id) {
                    tok.cancel();
                }
                let local_path = guard
                    .records
                    .iter()
                    .find(|r| r.id == *id)
                    .map(|r| r.destination_path.clone());
                if delete_files {
                    if let Some(path) = local_path {
                        delete_local_path(&path);
                    }
                }
                let _ = guard.db.delete_record(id);
            }
            guard.records.retain(|r| !ids.contains(&r.id));
        }
        if !torrent_targets.is_empty() {
            let client = { self.inner.lock().await.torrent.clone() };
            for (_id, tid, _name) in torrent_targets {
                if let Some(tid) = tid {
                    let _ = client.remove(tid, delete_files).await;
                }
            }
        }
        let _ = self.app.emit("download:removed", &ids);
        self.start_queued().await;
    }

    pub async fn shutdown(&self) {
        let client = { self.inner.lock().await.torrent.clone() };
        client.shutdown().await;
    }

    fn start_queued(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let to_start: Vec<(DownloadRecord, SegmentDownloader, usize, Option<f64>)> = {
                let mut guard = self.inner.lock().await;
                let mut list = Vec::new();
                while guard.jobs.len() + list.len() < guard.max_concurrent {
                    let next_idx = guard.records.iter().position(|r| {
                        r.kind == DownloadKind::Http
                            && r.state == DownloadState::Queued
                            && !guard.jobs.contains_key(&r.id)
                    });
                    let Some(idx) = next_idx else { break };
                    let now = Utc::now().timestamp();
                    guard.records[idx].state = DownloadState::Downloading;
                    if guard.records[idx].started_at.is_none() {
                        guard.records[idx].started_at = Some(now);
                    }
                    guard.records[idx].completed_at = None;
                    let rec = guard.records[idx].clone();
                    let _ = guard.db.upsert_record(&rec);
                    let _ = self.app.emit("download:updated", &rec);

                    let token = CancellationToken::new();
                    guard.jobs.insert(rec.id.clone(), token);
                    let rate = (guard.preferences.rate_limit_bps > 0.0)
                        .then_some(guard.preferences.rate_limit_bps);
                    list.push((rec, guard.engine.clone(), guard.preferences.max_connections, rate));
                }
                list
            };

            for (rec, engine, connections, rate_limit) in to_start {
                let token = {
                    let guard = self.inner.lock().await;
                    guard.jobs.get(&rec.id).cloned()
                };
                let Some(cancel) = token else { continue };
                let mgr = self.clone();
                tauri::async_runtime::spawn(async move {
                    mgr.run_job(rec, engine, connections, rate_limit, cancel).await;
                });
            }
        })
    }

    async fn run_job(
        &self,
        rec: DownloadRecord,
        engine: SegmentDownloader,
        connections: usize,
        rate_limit: Option<f64>,
        cancel: CancellationToken,
    ) {
        let id = rec.id.clone();
        let dest = PathBuf::from(&rec.destination_path);

        let mgr_started = self.clone();
        let id_started = id.clone();
        let mgr_prog = self.clone();
        let id_prog = id.clone();
        let app_conn = self.app.clone();
        let id_conn = id.clone();

        let result = engine
            .download(
                &rec.url_string,
                &dest,
                connections,
                rate_limit,
                cancel.clone(),
                move |size| {
                    let mgr = mgr_started.clone();
                    let id = id_started.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut guard = mgr.inner.lock().await;
                        if let Some(r) = guard.records.iter_mut().find(|r| r.id == id) {
                            r.total_bytes = size;
                            let clone = r.clone();
                            let _ = guard.db.upsert_record(&clone);
                            let _ = mgr.app.emit("download:updated", &clone);
                        }
                    });
                },
                move |delta| {
                    let mgr = mgr_prog.clone();
                    let id = id_prog.clone();
                    tauri::async_runtime::spawn(async move {
                        let mut guard = mgr.inner.lock().await;
                        if let Some(r) = guard.records.iter_mut().find(|r| r.id == id) {
                            r.downloaded_bytes += delta;
                        }
                    });
                },
                move |snapshot| {
                    let _ = app_conn.emit(
                        "download:connections",
                        ConnectionsEvent {
                            id: id_conn.clone(),
                            snapshot,
                        },
                    );
                },
            )
            .await;

        {
            let mut guard = self.inner.lock().await;
            guard.jobs.remove(&id);
            if let Some(r) = guard.records.iter_mut().find(|r| r.id == id) {
                if !cancel.is_cancelled() {
                    let now = Utc::now().timestamp();
                    match result {
                        Ok(()) => {
                            r.state = DownloadState::Completed;
                            if r.total_bytes > 0 {
                                r.downloaded_bytes = r.total_bytes;
                            }
                            r.completed_at = Some(now);
                            r.error_message = None;
                        }
                        Err(err) => {
                            r.state = DownloadState::Failed;
                            r.error_message = Some(err);
                            r.completed_at = Some(now);
                        }
                    }
                    let clone = r.clone();
                    let _ = guard.db.upsert_record(&clone);
                    let _ = self.app.emit("download:updated", &clone);
                }
            }
        }

        self.start_queued().await;
    }
}

fn delete_local_path(path: &str) {
    let path = Path::new(path);
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn map_torrent_state(state: &str) -> DownloadState {
    match state {
        "metadata" => DownloadState::Metadata,
        "verifying" => DownloadState::Verifying,
        "queued" => DownloadState::Queued,
        "downloading" => DownloadState::Downloading,
        "paused" => DownloadState::Paused,
        "seeding" => DownloadState::Seeding,
        "completed" => DownloadState::Completed,
        "failed" => DownloadState::Failed,
        "cancelled" => DownloadState::Cancelled,
        _ => DownloadState::Downloading,
    }
}

fn local_torrent_path(raw: &str) -> Option<PathBuf> {
    let path = if raw.starts_with("file://") {
        reqwest::Url::parse(raw).ok()?.to_file_path().ok()?
    } else {
        PathBuf::from(raw)
    };
    let is_torrent = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("torrent"))
        .unwrap_or(false);
    (is_torrent && path.is_file()).then_some(path)
}

fn normalize_torrent_path(raw: &str) -> String {
    if raw.starts_with("file://") {
        if let Some(path) = reqwest::Url::parse(raw)
            .ok()
            .and_then(|url| url.to_file_path().ok())
        {
            return path.to_string_lossy().into_owned();
        }
    }
    raw.to_string()
}

fn is_http_torrent_url(raw: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.path().to_ascii_lowercase().ends_with(".torrent")
}

fn strip_torrent_extension(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".torrent") {
        name[..name.len() - ".torrent".len()].to_string()
    } else {
        name.to_string()
    }
}

fn http_torrent_display_name(raw: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let segment = parsed.path_segments()?.filter(|s| !s.is_empty()).last()?;
    let name = strip_torrent_extension(segment);
    (!name.is_empty()).then_some(name)
}

async fn fetch_torrent_metadata(url: &str) -> Result<PathBuf, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("failed to create torrent metadata client: {e}"))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("failed to download .torrent metadata: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "failed to download .torrent metadata: HTTP {}",
            response.status()
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("failed to read .torrent metadata: {e}"))?;
    if bytes.is_empty() {
        return Err("downloaded .torrent metadata is empty".to_string());
    }
    let cache_dir = crate::models::default_torrent_state_dir().join("metadata");
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("failed to create torrent metadata cache: {e}"))?;
    let path = cache_dir.join(format!("{}.torrent", Uuid::new_v4()));
    std::fs::write(&path, &bytes)
        .map_err(|e| format!("failed to store .torrent metadata: {e}"))?;
    Ok(path)
}

fn magnet_display_name(uri: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(uri).ok()?;
    parsed
        .query_pairs()
        .find(|(key, _)| key == "dn")
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.is_empty())
}

#[tauri::command]
pub async fn list_downloads(mgr: State<'_, DownloadManager>) -> Result<Vec<DownloadRecord>, String> {
    Ok(mgr.list_records().await)
}

#[tauri::command]
pub async fn list_samples(mgr: State<'_, DownloadManager>) -> Result<Vec<DownloadSample>, String> {
    mgr.list_samples().await
}

#[tauri::command]
pub async fn add_download(
    mgr: State<'_, DownloadManager>,
    url: String,
    file_name: Option<String>,
    destination_folder: Option<String>,
) -> Result<DownloadRecord, String> {
    mgr.add_download(url, file_name, destination_folder).await
}

#[tauri::command]
pub async fn add_torrent_file(
    mgr: State<'_, DownloadManager>,
    path: String,
    destination_folder: Option<String>,
) -> Result<DownloadRecord, String> {
    mgr.add_torrent_file(path, destination_folder).await
}

#[tauri::command]
pub async fn get_torrent_files(
    mgr: State<'_, DownloadManager>,
    id: String,
) -> Result<Vec<TorrentFileInfo>, String> {
    mgr.get_torrent_files(id).await
}

#[tauri::command]
pub async fn set_torrent_files(
    mgr: State<'_, DownloadManager>,
    id: String,
    selected_indices: Vec<usize>,
) -> Result<(), String> {
    mgr.set_torrent_files(id, selected_indices).await
}

#[tauri::command]
pub async fn pause_downloads(mgr: State<'_, DownloadManager>, ids: Vec<String>) -> Result<(), String> {
    mgr.pause(ids).await;
    Ok(())
}

#[tauri::command]
pub async fn resume_downloads(mgr: State<'_, DownloadManager>, ids: Vec<String>) -> Result<(), String> {
    mgr.resume(ids).await;
    Ok(())
}

#[tauri::command]
pub async fn cancel_downloads(mgr: State<'_, DownloadManager>, ids: Vec<String>) -> Result<(), String> {
    mgr.cancel(ids).await;
    Ok(())
}

#[tauri::command]
pub async fn retry_downloads(mgr: State<'_, DownloadManager>, ids: Vec<String>) -> Result<(), String> {
    mgr.retry(ids).await;
    Ok(())
}

#[tauri::command]
pub async fn remove_downloads(
    mgr: State<'_, DownloadManager>,
    ids: Vec<String>,
    delete_files: Option<bool>,
) -> Result<(), String> {
    mgr.remove(ids, delete_files.unwrap_or(false)).await;
    Ok(())
}

#[tauri::command]
pub async fn get_preferences(mgr: State<'_, DownloadManager>) -> Result<DownloadPreferences, String> {
    Ok(mgr.get_preferences().await)
}

#[tauri::command]
pub async fn update_preferences(
    mgr: State<'_, DownloadManager>,
    preferences: DownloadPreferences,
) -> Result<(), String> {
    mgr.update_preferences(preferences).await
}

#[tauri::command]
pub async fn reveal_download(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .args(["/select,", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .args(["-R", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = path;
        Ok(())
    }
}
