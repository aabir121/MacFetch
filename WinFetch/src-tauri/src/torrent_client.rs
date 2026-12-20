use crate::models::{
    default_torrent_state_dir, DownloadPreferences, TorrentAdded, TorrentFileInfo, TorrentStatus,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{oneshot, Mutex, RwLock};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
struct SnapshotPayload {
    torrents: Vec<TorrentStatus>,
}

#[derive(Clone)]
pub struct TorrentClient {
    inner: Arc<TorrentClientInner>,
}

struct TorrentClientInner {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    snapshot: RwLock<Vec<TorrentStatus>>,
    next_id: Mutex<u64>,
    started: Mutex<bool>,
}

impl TorrentClient {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(TorrentClientInner {
                child: Mutex::new(None),
                stdin: Mutex::new(None),
                pending: Mutex::new(HashMap::new()),
                snapshot: RwLock::new(Vec::new()),
                next_id: Mutex::new(0),
                started: Mutex::new(false),
            }),
        }
    }

    /// Spawns the bundled `fetch-torrentd` sidecar and starts its stdout reader.
    pub async fn start(&self, app: &AppHandle, prefs: &DownloadPreferences) -> Result<(), String> {
        {
            let started = self.inner.started.lock().await;
            if *started {
                return Ok(());
            }
        }

        let exe = resolve_binary(app);
        let state_dir = default_torrent_state_dir();
        std::fs::create_dir_all(&state_dir)
            .map_err(|e| format!("failed to create torrent state dir: {e}"))?;
        let output_dir = PathBuf::from(&prefs.download_location_path);
        if !output_dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(&output_dir);
        }

        let mut cmd = Command::new(&exe);
        cmd.arg("--state-dir")
            .arg(&state_dir)
            .arg("--output-dir")
            .arg(&output_dir);
        if !prefs.torrent_dht_enabled {
            cmd.arg("--no-dht");
        }
        if prefs.torrent_listen_port > 0 {
            cmd.arg("--listen-port")
                .arg(prefs.torrent_listen_port.to_string());
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: avoid flashing a console window for the sidecar.
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to start {}: {e}", exe.display()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "fetch-torrentd stdin unavailable".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "fetch-torrentd stdout unavailable".to_string())?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    eprintln!("fetch-torrentd: {line}");
                }
            });
        }

        self.inner.stdin.lock().await.replace(stdin);
        self.inner.child.lock().await.replace(child);
        *self.inner.started.lock().await = true;

        let this = self.clone();
        tokio::spawn(async move {
            this.read_loop(stdout).await;
        });

        Ok(())
    }

    pub async fn is_running(&self) -> bool {
        *self.inner.started.lock().await
    }

    async fn read_loop(&self, stdout: ChildStdout) {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            match value.get("kind").and_then(Value::as_str) {
                Some("response") => {
                    let id = value
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let result = if ok {
                        Ok(value.get("result").cloned().unwrap_or(Value::Null))
                    } else {
                        Err(value
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("torrent engine error")
                            .to_string())
                    };
                    if let Some(tx) = self.inner.pending.lock().await.remove(&id) {
                        let _ = tx.send(result);
                    }
                }
                Some("event") => {
                    let event = value.get("event").and_then(Value::as_str).unwrap_or_default();
                    if event == "torrents_snapshot" {
                        if let Some(payload) = value.get("payload") {
                            if let Ok(parsed) =
                                serde_json::from_value::<SnapshotPayload>(payload.clone())
                            {
                                *self.inner.snapshot.write().await = parsed.torrents;
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Sidecar exited: fail any in-flight requests and clear state.
        let mut pending = self.inner.pending.lock().await;
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err("torrent engine stopped".to_string()));
        }
        *self.inner.started.lock().await = false;
        self.inner.stdin.lock().await.take();
    }

    pub async fn latest_snapshot(&self) -> Vec<TorrentStatus> {
        self.inner.snapshot.read().await.clone()
    }

    async fn request(&self, method: &str, params: Option<Value>) -> Result<Value, String> {
        let id = {
            let mut next = self.inner.next_id.lock().await;
            *next += 1;
            next.to_string()
        };
        let mut payload = json!({ "id": id, "method": method });
        if let Some(params) = params {
            payload["params"] = params;
        }
        let mut bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        bytes.push(b'\n');

        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().await.insert(id.clone(), tx);

        {
            let mut stdin_guard = self.inner.stdin.lock().await;
            let Some(stdin) = stdin_guard.as_mut() else {
                self.inner.pending.lock().await.remove(&id);
                return Err("torrent engine is not running".to_string());
            };
            if let Err(err) = stdin.write_all(&bytes).await {
                self.inner.pending.lock().await.remove(&id);
                return Err(format!("failed to write to torrent engine: {err}"));
            }
            if let Err(err) = stdin.flush().await {
                self.inner.pending.lock().await.remove(&id);
                return Err(format!("failed to flush torrent engine: {err}"));
            }
        }

        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("torrent engine stopped".to_string()),
            Err(_) => {
                self.inner.pending.lock().await.remove(&id);
                Err(format!("torrent engine request `{method}` timed out"))
            }
        }
    }

    #[allow(dead_code)]
    pub async fn ping(&self) -> Result<Value, String> {
        self.request("ping", None).await
    }

    pub async fn add_magnet(
        &self,
        uri: &str,
        output_dir: &str,
        paused: bool,
    ) -> Result<TorrentAdded, String> {
        let value = self
            .request(
                "add_magnet",
                Some(json!({ "uri": uri, "output_dir": output_dir, "paused": paused })),
            )
            .await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub async fn add_torrent_file(
        &self,
        path: &str,
        output_dir: &str,
        selected_files: Option<Vec<usize>>,
        paused: bool,
    ) -> Result<TorrentAdded, String> {
        let mut params = json!({ "path": path, "output_dir": output_dir, "paused": paused });
        if let Some(files) = selected_files {
            params["selected_files"] = json!(files);
        }
        let value = self.request("add_torrent_file", Some(params)).await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    #[allow(dead_code)]
    pub async fn list_torrents(&self) -> Result<Vec<TorrentStatus>, String> {
        let value = self.request("list_torrents", None).await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub async fn get_files(&self, torrent_id: usize) -> Result<Vec<TorrentFileInfo>, String> {
        let value = self
            .request("get_files", Some(json!({ "torrent_id": torrent_id })))
            .await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub async fn set_files(
        &self,
        torrent_id: usize,
        selected_indices: Vec<usize>,
    ) -> Result<(), String> {
        self.request(
            "set_files",
            Some(json!({ "torrent_id": torrent_id, "selected_indices": selected_indices })),
        )
        .await
        .map(|_| ())
    }

    pub async fn pause(&self, torrent_id: usize) -> Result<(), String> {
        self.request("pause", Some(json!({ "torrent_id": torrent_id })))
            .await
            .map(|_| ())
    }

    pub async fn resume(&self, torrent_id: usize) -> Result<(), String> {
        self.request("resume", Some(json!({ "torrent_id": torrent_id })))
            .await
            .map(|_| ())
    }

    pub async fn remove(&self, torrent_id: usize, delete_files: bool) -> Result<(), String> {
        self.request(
            "remove",
            Some(json!({ "torrent_id": torrent_id, "delete_files": delete_files })),
        )
        .await
        .map(|_| ())
    }

    pub async fn update_config(&self, prefs: &DownloadPreferences) -> Result<(), String> {
        let policy = match prefs.seed_stop_policy.as_str() {
            "ratio" => "ratio",
            "manual" => "manual",
            _ => "stop_on_complete",
        };
        let upload_limit = if prefs.upload_rate_limit_bps > 0.0 {
            prefs.upload_rate_limit_bps.round() as u64
        } else {
            0
        };
        let download_limit = if prefs.rate_limit_bps > 0.0 {
            prefs.rate_limit_bps.round() as u64
        } else {
            0
        };
        self.request(
            "update_config",
            Some(json!({
                "download_limit_bps": download_limit,
                "upload_limit_bps": upload_limit,
                "dht_enabled": prefs.torrent_dht_enabled,
                "listen_port": prefs.torrent_listen_port,
                "seed_stop_policy": policy,
                "seed_target_ratio": prefs.seed_target_ratio.max(0.0),
            })),
        )
        .await
        .map(|_| ())
    }

    /// Graceful shutdown: ask the daemon to stop, then close its stdin and reap it.
    pub async fn shutdown(&self) {
        if *self.inner.started.lock().await {
            let _ = self.request("shutdown", None).await;
        }
        self.inner.stdin.lock().await.take();
        if let Some(mut child) = self.inner.child.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
            let _ = child.kill().await;
        }
        *self.inner.started.lock().await = false;
    }
}

impl Default for TorrentClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolve the bundled sidecar binary, with dev fallbacks to the shared `TorrentEngine` build.
fn resolve_binary(app: &AppHandle) -> PathBuf {
    let file_name = if cfg!(windows) {
        "fetch-torrentd.exe"
    } else {
        "fetch-torrentd"
    };

    if let Ok(resource_dir) = app.path().resource_dir() {
        for candidate in [
            resource_dir.join(file_name),
            resource_dir.join("resources").join(file_name),
        ] {
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
        let manifest = Path::new(manifest_dir);
        for profile in ["release", "debug"] {
            let candidate = manifest
                .join("..")
                .join("..")
                .join("TorrentEngine")
                .join("target")
                .join(profile)
                .join(file_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from(file_name)
}
