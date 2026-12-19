use crate::db::Db;
use crate::engine::SegmentDownloader;
use crate::models::{
    DownloadConnectionSnapshot, DownloadPreferences, DownloadRecord, DownloadSample, DownloadState,
};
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

struct ManagerInner {
    db: Db,
    engine: SegmentDownloader,
    records: Vec<DownloadRecord>,
    preferences: DownloadPreferences,
    jobs: HashMap<String, CancellationToken>,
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
        let manager = Self {
            inner: Arc::new(Mutex::new(ManagerInner {
                db,
                engine: SegmentDownloader::new(),
                records,
                preferences,
                jobs: HashMap::new(),
                last_bytes: HashMap::new(),
                max_concurrent: 3,
            })),
            app,
        };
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

    async fn on_tick(&self) {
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
        let mut guard = self.inner.lock().await;
        guard.db.save_preferences(&prefs)?;
        guard.preferences = prefs;
        Ok(())
    }

    pub async fn add_download(
        &self,
        url: String,
        file_name: Option<String>,
        destination_folder: Option<String>,
    ) -> Result<DownloadRecord, String> {
        let parsed = reqwest::Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only http and https URLs are supported".to_string());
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
            };

            guard.db.upsert_record(&rec)?;
            guard.records.push(rec.clone());
            rec
        };

        let _ = self.app.emit("download:updated", &record);
        self.start_queued().await;
        Ok(record)
    }

    pub async fn pause(&self, ids: Vec<String>) {
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                if let Some(tok) = guard.jobs.remove(&id) {
                    tok.cancel();
                }
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    if rec.state == DownloadState::Downloading || rec.state == DownloadState::Queued {
                        rec.state = DownloadState::Paused;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                    }
                }
            }
        }
        self.start_queued().await;
    }

    pub async fn resume(&self, ids: Vec<String>) {
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    if matches!(rec.state, DownloadState::Paused | DownloadState::Queued) {
                        rec.state = DownloadState::Queued;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                    }
                }
            }
        }
        self.start_queued().await;
    }

    pub async fn cancel(&self, ids: Vec<String>) {
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
                if let Some(tok) = guard.jobs.remove(&id) {
                    tok.cancel();
                }
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == id) {
                    if matches!(
                        rec.state,
                        DownloadState::Downloading | DownloadState::Queued | DownloadState::Paused
                    ) {
                        rec.state = DownloadState::Cancelled;
                        let clone = rec.clone();
                        let _ = guard.db.upsert_record(&clone);
                        let _ = self.app.emit("download:updated", &clone);
                    }
                }
            }
        }
        self.start_queued().await;
    }

    pub async fn retry(&self, ids: Vec<String>) {
        {
            let mut guard = self.inner.lock().await;
            for id in ids {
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
        self.start_queued().await;
    }

    pub async fn remove(&self, ids: Vec<String>) {
        {
            let mut guard = self.inner.lock().await;
            for id in &ids {
                if let Some(tok) = guard.jobs.remove(id) {
                    tok.cancel();
                }
                let _ = guard.db.delete_record(id);
            }
            guard.records.retain(|r| !ids.contains(&r.id));
        }
        let _ = self.app.emit("download:removed", &ids);
        self.start_queued().await;
    }

    async fn start_queued(&self) {
        let to_start: Vec<(DownloadRecord, SegmentDownloader, usize, Option<f64>)> = {
            let mut guard = self.inner.lock().await;
            let mut list = Vec::new();
            while guard.jobs.len() + list.len() < guard.max_concurrent {
                let next_idx = guard
                    .records
                    .iter()
                    .position(|r| r.state == DownloadState::Queued && !guard.jobs.contains_key(&r.id));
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
pub async fn remove_downloads(mgr: State<'_, DownloadManager>, ids: Vec<String>) -> Result<(), String> {
    mgr.remove(ids).await;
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
