use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DownloadKind {
    #[default]
    Http,
    Torrent,
}

impl DownloadKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Torrent => "torrent",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "torrent" => Self::Torrent,
            _ => Self::Http,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Queued,
    Metadata,
    Verifying,
    Downloading,
    Paused,
    Seeding,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Metadata => "metadata",
            Self::Verifying => "verifying",
            Self::Downloading => "downloading",
            Self::Paused => "paused",
            Self::Seeding => "seeding",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "queued" => Self::Queued,
            "metadata" => Self::Metadata,
            "verifying" => Self::Verifying,
            "downloading" => Self::Downloading,
            "paused" => Self::Paused,
            "seeding" => Self::Seeding,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Queued,
        }
    }

    /// States that count as an active transfer for scheduling / speed sampling.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Metadata | Self::Verifying | Self::Downloading | Self::Seeding
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: String,
    pub url_string: String,
    pub file_name: String,
    pub destination_path: String,
    pub state: DownloadState,
    pub total_bytes: i64,
    pub downloaded_bytes: i64,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub peak_speed: Option<f64>,
    pub error_message: Option<String>,
    /// `http` for the existing segmented HTTP engine, `torrent` for the BitTorrent sidecar.
    #[serde(default)]
    pub kind: DownloadKind,
    /// Hex info hash; primary dedup key for torrents.
    #[serde(default)]
    pub info_hash: Option<String>,
    /// Bytes uploaded back to the swarm (torrents only).
    #[serde(default)]
    pub uploaded_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSample {
    pub id: String,
    pub record_id: String,
    pub timestamp: i64,
    pub downloaded_bytes: i64,
    pub speed: f64,
    pub state: DownloadState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DownloadPreferences {
    pub download_location_path: String,
    pub rate_limit_bps: f64,
    pub max_connections: usize,
    pub ask_before_captured_download: bool,
    /// Upload rate limit in bytes per second; `0` means unlimited.
    pub upload_rate_limit_bps: f64,
    /// `stop_on_complete`, `ratio`, or `manual`.
    pub seed_stop_policy: String,
    pub seed_target_ratio: f64,
    /// `0` requests a random ephemeral port.
    pub torrent_listen_port: u16,
    pub torrent_dht_enabled: bool,
    pub torrent_ask_file_selection: bool,
    /// Opt-in: register WinFetch as the Windows handler for magnet: and .torrent.
    pub torrent_register_os_handler: bool,
}

impl Default for DownloadPreferences {
    fn default() -> Self {
        Self {
            download_location_path: default_downloads_dir().to_string_lossy().into_owned(),
            rate_limit_bps: 0.0,
            max_connections: 8,
            ask_before_captured_download: true,
            upload_rate_limit_bps: 0.0,
            seed_stop_policy: "stop_on_complete".to_string(),
            seed_target_ratio: 1.0,
            torrent_listen_port: 0,
            torrent_dht_enabled: true,
            torrent_ask_file_selection: true,
            torrent_register_os_handler: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentSnapshot {
    pub id: String,
    pub start: i64,
    pub end: i64,
    pub completed: i64,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadConnectionSnapshot {
    pub active_connections: usize,
    pub target_connections: usize,
    pub segments: Vec<SegmentSnapshot>,
}

/// Status payload emitted by `fetch-torrentd` for a single torrent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentStatus {
    pub torrent_id: usize,
    pub info_hash: String,
    pub name: String,
    pub state: String,
    pub output_dir: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_speed: Option<f64>,
    pub upload_speed: Option<f64>,
    pub seeders: Option<u64>,
    pub leechers: Option<u64>,
    pub peers: Option<u64>,
    pub ratio: Option<f64>,
    pub finished: bool,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentAdded {
    pub torrent_id: usize,
    pub info_hash: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFileInfo {
    pub index: usize,
    pub path: String,
    pub size_bytes: u64,
    pub downloaded_bytes: u64,
    pub selected: bool,
}

pub fn default_torrent_state_dir() -> PathBuf {
    default_app_data_dir().join("torrents")
}

pub fn default_downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("Downloads");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn default_app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("WinFetch");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".winfetch");
    }
    PathBuf::from(".winfetch")
}
