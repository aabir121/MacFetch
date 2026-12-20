mod config;
mod engine;
mod protocol;

use config::DaemonConfig;
use engine::TorrentEngine;
use protocol::{RpcCommand, RpcMessage, RpcRequest, StatusSnapshotEvent};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() {
    let config = match DaemonConfig::from_args(std::env::args()) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("fetch-torrentd: {err}");
            std::process::exit(2);
        }
    };

    let engine = match TorrentEngine::new(config).await {
        Ok(engine) => Arc::new(engine),
        Err(err) => {
            eprintln!("fetch-torrentd startup error: {err:#}");
            std::process::exit(1);
        }
    };

    let (out_tx, mut out_rx) = mpsc::channel::<RpcMessage>(128);

    // Single writer task serializing line-delimited JSON messages to stdout.
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(msg) = out_rx.recv().await {
            if let Ok(mut line) = serde_json::to_vec(&msg) {
                line.push(b'\n');
                if stdout.write_all(&line).await.is_err() || stdout.flush().await.is_err() {
                    break;
                }
            }
        }
    });

    // Background 1 Hz telemetry emitter.
    let telemetry_engine = Arc::clone(&engine);
    let telemetry_tx = out_tx.clone();
    let telemetry = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            interval.tick().await;
            let torrents = telemetry_engine.list_torrents().await;
            if torrents.is_empty() {
                continue;
            }
            let event = RpcMessage::event("torrents_snapshot", StatusSnapshotEvent { torrents });
            if telemetry_tx.send(event).await.is_err() {
                break;
            }
        }
    });

    // Announce readiness to the host app (MacFetch / WinFetch).
    let _ = out_tx
        .send(RpcMessage::event(
            "ready",
            serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }),
        ))
        .await;

    // Read JSON-RPC requests line by line from stdin.
    // On stdin EOF (parent app exited or crashed), exit cleanly so no orphan holds ports.
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: RpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let _ = out_tx
                    .send(RpcMessage::err("unknown".to_string(), format!("invalid JSON: {err}")))
                    .await;
                continue;
            }
        };

        let is_shutdown = matches!(req.command, RpcCommand::Shutdown);
        let response = handle_command(&engine, req).await;
        let _ = out_tx.send(response).await;
        if is_shutdown {
            break;
        }
    }

    telemetry.abort();
    engine.shutdown().await;
    drop(out_tx);
    let _ = writer.await;
}

async fn handle_command(engine: &TorrentEngine, req: RpcRequest) -> RpcMessage {
    let id = req.id;
    match req.command {
        RpcCommand::Ping => RpcMessage::ok(id, serde_json::json!({ "pong": true })),
        RpcCommand::AddMagnet {
            uri,
            output_dir,
            paused,
        } => match engine.add_magnet(uri, output_dir, paused).await {
            Ok(added) => RpcMessage::ok(id, added),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::AddTorrentFile {
            path,
            output_dir,
            selected_files,
            paused,
        } => match engine
            .add_torrent_file(path, output_dir, selected_files, paused)
            .await
        {
            Ok(added) => RpcMessage::ok(id, added),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::ListTorrents => RpcMessage::ok(id, engine.list_torrents().await),
        RpcCommand::GetFiles { torrent_id } => match engine.get_files(torrent_id).await {
            Ok(files) => RpcMessage::ok(id, files),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::SetFiles {
            torrent_id,
            selected_indices,
        } => match engine.set_files(torrent_id, selected_indices).await {
            Ok(()) => RpcMessage::ok(id, serde_json::json!({ "updated": true })),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::Pause { torrent_id } => match engine.pause(torrent_id).await {
            Ok(()) => RpcMessage::ok(id, serde_json::json!({ "paused": true })),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::Resume { torrent_id } => match engine.resume(torrent_id).await {
            Ok(()) => RpcMessage::ok(id, serde_json::json!({ "resumed": true })),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::Remove {
            torrent_id,
            delete_files,
        } => match engine.remove(torrent_id, delete_files).await {
            Ok(()) => RpcMessage::ok(id, serde_json::json!({ "removed": true })),
            Err(err) => RpcMessage::err(id, format!("{err:#}")),
        },
        RpcCommand::UpdateConfig {
            download_limit_bps,
            upload_limit_bps,
            dht_enabled,
            listen_port,
            seed_stop_policy,
            seed_target_ratio,
        } => {
            engine
                .update_config(
                    download_limit_bps,
                    upload_limit_bps,
                    dht_enabled,
                    listen_port,
                    seed_stop_policy,
                    seed_target_ratio,
                )
                .await;
            RpcMessage::ok(id, serde_json::json!({ "updated": true }))
        }
        RpcCommand::Shutdown => RpcMessage::ok(id, serde_json::json!({ "shuttingDown": true })),
    }
}
