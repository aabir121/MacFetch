use serde::{Deserialize, Serialize};

/// Normalized torrent lifecycle state shared identically by MacFetch and WinFetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentState {
    Metadata,
    Verifying,
    Queued,
    Downloading,
    Paused,
    Seeding,
    Completed,
    Failed,
    Cancelled,
}

impl TorrentState {
    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Metadata | Self::Verifying | Self::Downloading | Self::Seeding
        )
    }
}

/// Seeding behavior once a torrent reaches 100%.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SeedStopPolicy {
    /// Immediately pause/stop uploading once all selected bytes are downloaded.
    #[default]
    StopOnComplete,
    /// Continue seeding until `uploaded_bytes / total_bytes >= seed_target_ratio`.
    Ratio,
    /// Continue seeding until the user manually pauses or removes the torrent.
    Manual,
}

/// Inbound JSON-RPC line command sent over stdin by MacFetch or WinFetch.
#[derive(Debug, Clone, Deserialize)]
pub struct RpcRequest {
    pub id: String,
    #[serde(flatten)]
    pub command: RpcCommand,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum RpcCommand {
    Ping,
    AddMagnet {
        uri: String,
        output_dir: String,
        #[serde(default)]
        paused: bool,
    },
    AddTorrentFile {
        path: String,
        output_dir: String,
        #[serde(default)]
        selected_files: Option<Vec<usize>>,
        #[serde(default)]
        paused: bool,
    },
    ListTorrents,
    GetFiles {
        torrent_id: usize,
    },
    SetFiles {
        torrent_id: usize,
        selected_indices: Vec<usize>,
    },
    Pause {
        torrent_id: usize,
    },
    Resume {
        torrent_id: usize,
    },
    Remove {
        torrent_id: usize,
        #[serde(default)]
        delete_files: bool,
    },
    UpdateConfig {
        #[serde(default)]
        download_limit_bps: Option<u64>,
        #[serde(default)]
        upload_limit_bps: Option<u64>,
        #[serde(default)]
        dht_enabled: Option<bool>,
        #[serde(default)]
        listen_port: Option<u16>,
        #[serde(default)]
        seed_stop_policy: Option<SeedStopPolicy>,
        #[serde(default)]
        seed_target_ratio: Option<f64>,
    },
    Shutdown,
}

/// Outbound JSON line written to stdout.
/// Either a direct reply to an `RpcRequest` (`response`) or a pushed telemetry event (`event`).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RpcMessage {
    Response {
        id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Event {
        event: String,
        payload: serde_json::Value,
    },
}

impl RpcMessage {
    pub fn ok(id: String, result: impl Serialize) -> Self {
        Self::Response {
            id,
            ok: true,
            result: Some(serde_json::to_value(result).unwrap_or(serde_json::Value::Null)),
            error: None,
        }
    }

    pub fn err(id: String, message: impl Into<String>) -> Self {
        Self::Response {
            id,
            ok: false,
            result: None,
            error: Some(message.into()),
        }
    }

    pub fn event(name: &str, payload: impl Serialize) -> Self {
        Self::Event {
            event: name.to_string(),
            payload: serde_json::to_value(payload).unwrap_or(serde_json::Value::Null),
        }
    }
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
pub struct TorrentStatus {
    pub torrent_id: usize,
    pub info_hash: String,
    pub name: String,
    pub state: TorrentState,
    pub output_dir: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    /// Bytes per second (None when unavailable / paused).
    pub download_speed: Option<f64>,
    /// Bytes per second (None when unavailable / paused).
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
pub struct TorrentFileInfo {
    pub index: usize,
    pub path: String,
    pub size_bytes: u64,
    pub downloaded_bytes: u64,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusSnapshotEvent {
    pub torrents: Vec<TorrentStatus>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_add_magnet_command() {
        let raw = r#"{"id":"1","method":"add_magnet","params":{"uri":"magnet:?xt=urn:btih:abc","output_dir":"/tmp"}}"#;
        let req: RpcRequest = serde_json::from_str(raw).unwrap();
        assert_eq!(req.id, "1");
        match req.command {
            RpcCommand::AddMagnet {
                uri,
                output_dir,
                paused,
            } => {
                assert!(uri.starts_with("magnet:"));
                assert_eq!(output_dir, "/tmp");
                assert!(!paused);
            }
            _ => panic!("expected AddMagnet"),
        }
    }

    #[test]
    fn serializes_state_snake_case() {
        let json = serde_json::to_string(&TorrentState::Seeding).unwrap();
        assert_eq!(json, "\"seeding\"");
    }

    #[test]
    fn default_seed_policy_is_stop_on_complete() {
        assert_eq!(SeedStopPolicy::default(), SeedStopPolicy::StopOnComplete);
    }
}
