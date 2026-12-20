use crate::config::DaemonConfig;
use crate::protocol::{SeedStopPolicy, TorrentAdded, TorrentFileInfo, TorrentState, TorrentStatus};
use anyhow::{anyhow, Context, Result};
use librqbit::api::TorrentIdOrHash;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent, Session,
    SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Shared BitTorrent engine wrapper backed by `librqbit`.
///
/// Both MacFetch (macOS) and WinFetch (Windows) control this daemon over stdio JSON-RPC.
pub struct TorrentEngine {
    session: Arc<Session>,
    config: RwLock<DaemonConfig>,
}

impl TorrentEngine {
    pub async fn new(config: DaemonConfig) -> Result<Self> {
        std::fs::create_dir_all(&config.state_dir)
            .with_context(|| format!("failed to create state dir {:?}", config.state_dir))?;
        std::fs::create_dir_all(&config.default_output_dir).with_context(|| {
            format!(
                "failed to create default output dir {:?}",
                config.default_output_dir
            )
        })?;

        let opts = SessionOptions {
            dht: if config.dht_enabled {
                Some(DhtSessionConfig::default())
            } else {
                None
            },
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(config.state_dir.clone()),
            }),
            fastresume: true,
            ..Default::default()
        };

        let session = Session::new_with_opts(config.default_output_dir.clone(), opts)
            .await
            .context("failed to initialize librqbit session")?;

        Ok(Self {
            session,
            config: RwLock::new(config),
        })
    }

    pub async fn add_magnet(
        &self,
        uri: String,
        output_dir: String,
        paused: bool,
    ) -> Result<TorrentAdded> {
        if !uri.starts_with("magnet:") {
            return Err(anyhow!("URI must start with magnet:"));
        }
        let opts = AddTorrentOptions {
            paused,
            overwrite: true,
            output_folder: Some(output_dir),
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_url(uri), Some(opts))
            .await
            .context("failed to add magnet torrent")?;

        Ok(extract_added(response))
    }

    pub async fn add_torrent_file(
        &self,
        path: String,
        output_dir: String,
        selected_files: Option<Vec<usize>>,
        paused: bool,
    ) -> Result<TorrentAdded> {
        let bytes = tokio::fs::read(&path)
            .await
            .with_context(|| format!("failed to read .torrent file: {path}"))?;

        let opts = AddTorrentOptions {
            paused,
            overwrite: true,
            output_folder: Some(output_dir),
            only_files: selected_files,
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await
            .context("failed to add .torrent file")?;

        Ok(extract_added(response))
    }

    pub async fn list_torrents(&self) -> Vec<TorrentStatus> {
        let config = self.config.read().await.clone();
        let mut out = Vec::new();
        let handles: Vec<(usize, Arc<ManagedTorrent>)> = self
            .session
            .with_torrents(|iter| iter.map(|(id, h)| (id, h.clone())).collect());

        for (id, handle) in handles {
            let status = build_status(id, &handle);
            // Enforce configured stop-seeding policy once a torrent finishes.
            if status.finished
                && matches!(status.state, TorrentState::Seeding)
                && config.should_stop_seeding(
                    status.finished,
                    status.total_bytes,
                    status.uploaded_bytes,
                )
            {
                let _ = self.session.pause(&handle).await;
            }
            out.push(status);
        }
        out
    }

    pub async fn get_files(&self, torrent_id: usize) -> Result<Vec<TorrentFileInfo>> {
        let handle = self.find_handle(torrent_id)?;
        let mut files = Vec::new();
        handle
            .with_metadata(|meta| {
                let stats = handle.stats();
                let only_files: Option<HashSet<usize>> =
                    handle.only_files().map(|v| v.into_iter().collect());
                for (index, info) in meta.file_infos.iter().enumerate() {
                    let selected = only_files
                        .as_ref()
                        .map(|set| set.contains(&index))
                        .unwrap_or(true);
                    let downloaded = stats.file_progress.get(index).copied().unwrap_or(0);
                    files.push(TorrentFileInfo {
                        index,
                        path: info.relative_filename.to_string_lossy().into_owned(),
                        size_bytes: info.len,
                        downloaded_bytes: downloaded,
                        selected,
                    });
                }
            })
            .context("torrent metadata is not available yet")?;
        Ok(files)
    }

    pub async fn set_files(&self, torrent_id: usize, selected_indices: Vec<usize>) -> Result<()> {
        let handle = self.find_handle(torrent_id)?;
        let set: HashSet<usize> = selected_indices.into_iter().collect();
        handle
            .wait_until_initialized()
            .await
            .context("torrent failed to initialize")?;
        self.session
            .update_only_files(&handle, &set)
            .await
            .context("failed to update selected files")
    }

    pub async fn pause(&self, torrent_id: usize) -> Result<()> {
        let handle = self.find_handle(torrent_id)?;
        self.session
            .pause(&handle)
            .await
            .context("failed to pause torrent")
    }

    pub async fn resume(&self, torrent_id: usize) -> Result<()> {
        let handle = self.find_handle(torrent_id)?;
        self.session
            .unpause(&handle)
            .await
            .context("failed to resume torrent")
    }

    pub async fn remove(&self, torrent_id: usize, delete_files: bool) -> Result<()> {
        self.session
            .delete(TorrentIdOrHash::Id(torrent_id), delete_files)
            .await
            .context("failed to remove torrent")
    }

    pub async fn update_config(
        &self,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
        dht_enabled: Option<bool>,
        listen_port: Option<u16>,
        seed_stop_policy: Option<SeedStopPolicy>,
        seed_target_ratio: Option<f64>,
    ) {
        let mut cfg = self.config.write().await;
        if let Some(limit) = download_limit_bps {
            cfg.download_limit_bps = if limit == 0 { None } else { Some(limit) };
        }
        if let Some(limit) = upload_limit_bps {
            cfg.upload_limit_bps = if limit == 0 { None } else { Some(limit) };
        }
        if let Some(dht) = dht_enabled {
            cfg.dht_enabled = dht;
        }
        if let Some(port) = listen_port {
            cfg.listen_port = port;
        }
        if let Some(policy) = seed_stop_policy {
            cfg.seed_stop_policy = policy;
        }
        if let Some(ratio) = seed_target_ratio {
            cfg.seed_target_ratio = ratio.max(0.0);
        }
    }

    pub async fn shutdown(&self) {
        self.session.stop().await;
    }

    fn find_handle(&self, torrent_id: usize) -> Result<Arc<ManagedTorrent>> {
        self.session
            .get(TorrentIdOrHash::Id(torrent_id))
            .ok_or_else(|| anyhow!("torrent not found: {torrent_id}"))
    }
}

fn extract_added(response: AddTorrentResponse) -> TorrentAdded {
    match response {
        AddTorrentResponse::Added(id, handle) | AddTorrentResponse::AlreadyManaged(id, handle) => {
            TorrentAdded {
                torrent_id: id,
                info_hash: handle.info_hash().as_string(),
                name: handle.name(),
            }
        }
        AddTorrentResponse::ListOnly(list_only) => TorrentAdded {
            torrent_id: 0,
            info_hash: list_only.info_hash.as_string(),
            name: None,
        },
    }
}

fn build_status(id: usize, handle: &ManagedTorrent) -> TorrentStatus {
    let stats = handle.stats();
    let total_bytes = stats.total_bytes;
    let downloaded_bytes = stats.progress_bytes;
    let uploaded_bytes = stats.uploaded_bytes;
    let finished = stats.finished;

    let (download_speed, upload_speed, peers, seeders, leechers) = match stats.live.as_ref() {
        Some(live) => {
            let dl = live.download_speed.mbps * 1_000_000.0 / 8.0;
            let ul = live.upload_speed.mbps * 1_000_000.0 / 8.0;
            let ps = &live.snapshot.peer_stats;
            (
                Some(dl),
                Some(ul),
                Some(ps.live as u64),
                None,
                None,
            )
        }
        None => (None, None, None, None, None),
    };

    let state = match stats.state {
        TorrentStatsState::Initializing { paused } => {
            if paused {
                TorrentState::Paused
            } else if total_bytes == 0 {
                TorrentState::Metadata
            } else {
                TorrentState::Verifying
            }
        }
        TorrentStatsState::Live => {
            if finished {
                TorrentState::Seeding
            } else {
                TorrentState::Downloading
            }
        }
        TorrentStatsState::Paused => {
            if finished {
                TorrentState::Completed
            } else {
                TorrentState::Paused
            }
        }
        TorrentStatsState::Error => TorrentState::Failed,
    };

    let ratio = if total_bytes > 0 {
        Some(uploaded_bytes as f64 / total_bytes as f64)
    } else {
        None
    };

    let output_dir: PathBuf = handle.output_folder().to_path_buf();

    TorrentStatus {
        torrent_id: id,
        info_hash: handle.info_hash().as_string(),
        name: handle
            .name()
            .unwrap_or_else(|| handle.info_hash().as_string()),
        state,
        output_dir: output_dir.to_string_lossy().into_owned(),
        total_bytes,
        downloaded_bytes,
        uploaded_bytes,
        download_speed,
        upload_speed,
        seeders,
        leechers,
        peers,
        ratio,
        finished,
        error_message: stats.error,
    }
}
