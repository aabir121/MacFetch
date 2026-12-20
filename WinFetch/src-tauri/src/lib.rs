mod db;
mod engine;
mod manager;
mod models;
mod torrent_client;

use db::Db;
use manager::{
    add_download, add_torrent_file, cancel_downloads, get_preferences, get_torrent_files,
    list_downloads, list_samples, pause_downloads, remove_downloads, resume_downloads,
    retry_downloads, reveal_download, set_torrent_files, update_preferences, DownloadManager,
};
use models::{DownloadKind, DownloadRecord, DownloadState};
use serde::Serialize;
use std::path::Path;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent};
use tauri_plugin_deep_link::DeepLinkExt;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CapturePayload {
    url: String,
    filename: Option<String>,
    kind: String,
}

#[tauri::command]
fn health_check() -> &'static str {
    "ok"
}

fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn dispatch_captured_url(app: &AppHandle, url: String, filename: Option<String>) {
    let lower_url = url.to_ascii_lowercase();
    let url_path = lower_url.split(['?', '#']).next().unwrap_or("");
    let kind = if url.starts_with("magnet:") || url_path.ends_with(".torrent") {
        "torrent"
    } else {
        "http"
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mgr = handle.state::<DownloadManager>();
        let prefs = mgr.get_preferences().await;
        if prefs.ask_before_captured_download {
            focus_main_window(&handle);
            let _ = handle.emit(
                "capture:confirm",
                CapturePayload {
                    url,
                    filename,
                    kind: kind.to_string(),
                },
            );
        } else {
            let _ = mgr.add_download(url, filename, None).await;
        }
    });
}

fn handle_deep_link_url(app: &AppHandle, raw: &str) {
    if raw.starts_with("magnet:") {
        dispatch_captured_url(app, raw.to_string(), None);
        return;
    }
    let Ok(parsed) = reqwest::Url::parse(raw) else {
        return;
    };
    if parsed.scheme() != "macfetch" {
        return;
    }

    let mut target_url: Option<String> = None;
    let mut filename: Option<String> = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "url" if !v.is_empty() => target_url = Some(v.into_owned()),
            "filename" if !v.is_empty() => filename = Some(v.into_owned()),
            _ => {}
        }
    }

    let Some(url) = target_url else { return };
    if !url.starts_with("http://")
        && !url.starts_with("https://")
        && !url.starts_with("magnet:")
    {
        return;
    }

    dispatch_captured_url(app, url, filename);
}

fn handle_args(app: &AppHandle, args: &[String]) {
    for arg in args {
        if arg.starts_with("macfetch://") || arg.starts_with("magnet:") {
            handle_deep_link_url(app, arg);
        } else if arg.to_ascii_lowercase().ends_with(".torrent") && Path::new(arg).is_file() {
            let handle = app.clone();
            let path = arg.clone();
            tauri::async_runtime::spawn(async move {
                let mgr = handle.state::<DownloadManager>();
                let _ = mgr.add_torrent_file(path, None).await;
            });
        }
    }
}

fn is_tray_torrent(record: &DownloadRecord) -> bool {
    record.kind == DownloadKind::Torrent
        && (record.state.is_active() || record.state == DownloadState::Paused)
}

fn tray_signature(records: &[DownloadRecord]) -> String {
    records
        .iter()
        .filter(|r| is_tray_torrent(r))
        .map(|r| format!("{}:{}:{}", r.id, r.file_name, r.state.as_str()))
        .collect::<Vec<_>>()
        .join("|")
}

fn refresh_tray_menu(app: &AppHandle, records: &[DownloadRecord]) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show WinFetch", true, None::<&str>)?;
    let pause_all = MenuItem::with_id(app, "pause_all", "Pause All", true, None::<&str>)?;
    let open_folder =
        MenuItem::with_id(app, "open_downloads", "Open Downloads Folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit WinFetch", true, None::<&str>)?;
    let menu = Menu::new(app)?;
    menu.append(&show)?;
    menu.append(&pause_all)?;
    menu.append(&open_folder)?;

    let torrents: Vec<&DownloadRecord> = records.iter().filter(|r| is_tray_torrent(r)).collect();
    if !torrents.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for rec in torrents {
            let title = format!("{} — {}", rec.file_name, rec.state.as_str());
            let submenu = Submenu::new(app, title, true)?;
            if rec.state == DownloadState::Paused {
                let resume = MenuItem::with_id(
                    app,
                    format!("torrent_resume:{}", rec.id),
                    "Resume",
                    true,
                    None::<&str>,
                )?;
                submenu.append(&resume)?;
            } else {
                let pause = MenuItem::with_id(
                    app,
                    format!("torrent_pause:{}", rec.id),
                    "Pause",
                    true,
                    None::<&str>,
                )?;
                submenu.append(&pause)?;
            }
            let stop = MenuItem::with_id(
                app,
                format!("torrent_stop:{}", rec.id),
                "Stop",
                true,
                None::<&str>,
            )?;
            submenu.append(&stop)?;
            menu.append(&submenu)?;
        }
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&quit)?;

    if let Some(tray) = app.tray_by_id("main") {
        tray.set_menu(Some(menu))?;
    }
    Ok(())
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("WinFetch")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => focus_main_window(app),
            "pause_all" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let mgr = handle.state::<DownloadManager>();
                    let ids = mgr
                        .list_records()
                        .await
                        .into_iter()
                        .filter(|r| r.state.is_active())
                        .map(|r| r.id)
                        .collect();
                    mgr.pause(ids).await;
                });
            }
            "open_downloads" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let mgr = handle.state::<DownloadManager>();
                    let path = mgr.get_preferences().await.download_location_path;
                    let _ = tauri_plugin_opener::open_path(path, None::<&str>);
                });
            }
            "quit" => app.exit(0),
            id if id.starts_with("torrent_pause:") => {
                let record_id = id.trim_start_matches("torrent_pause:").to_string();
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let mgr = handle.state::<DownloadManager>();
                    mgr.pause(vec![record_id]).await;
                });
            }
            id if id.starts_with("torrent_resume:") => {
                let record_id = id.trim_start_matches("torrent_resume:").to_string();
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let mgr = handle.state::<DownloadManager>();
                    mgr.resume(vec![record_id]).await;
                });
            }
            id if id.starts_with("torrent_stop:") => {
                let record_id = id.trim_start_matches("torrent_stop:").to_string();
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let mgr = handle.state::<DownloadManager>();
                    mgr.cancel(vec![record_id]).await;
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                focus_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    refresh_tray_menu(app, &[])?;

    // Keep the tray's active/seeding torrent list in sync with download state.
    let tray_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut last_signature = String::new();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let records = {
                let mgr = tray_handle.state::<DownloadManager>();
                mgr.list_records().await
            };
            let signature = tray_signature(&records);
            if signature != last_signature {
                last_signature = signature;
                let _ = refresh_tray_menu(&tray_handle, &records);
            }
        }
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            focus_main_window(app);
            handle_args(app, &args);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let db = Db::open_default().map_err(|e| e.to_string())?;
            let manager = DownloadManager::new(db, app.handle().clone())?;
            app.manage(manager);

            setup_tray(app.handle())?;

            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    handle_deep_link_url(&handle, url.as_str());
                }
            });

            let initial_args: Vec<String> = std::env::args().collect();
            handle_args(app.handle(), &initial_args);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            health_check,
            list_downloads,
            list_samples,
            add_download,
            add_torrent_file,
            get_torrent_files,
            set_torrent_files,
            pause_downloads,
            resume_downloads,
            cancel_downloads,
            retry_downloads,
            remove_downloads,
            get_preferences,
            update_preferences,
            reveal_download,
        ])
        .build(tauri::generate_context!())
        .expect("error while building WinFetch")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                let mgr = app.state::<DownloadManager>();
                tauri::async_runtime::block_on(mgr.shutdown());
            }
        });
}
