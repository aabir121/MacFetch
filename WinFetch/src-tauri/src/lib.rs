mod db;
mod engine;
mod manager;
mod models;

use db::Db;
use manager::{
    add_download, cancel_downloads, get_preferences, list_downloads, list_samples, pause_downloads,
    remove_downloads, resume_downloads, retry_downloads, reveal_download, update_preferences,
    DownloadManager,
};
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CapturePayload {
    url: String,
    filename: Option<String>,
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

fn handle_deep_link_url(app: &AppHandle, raw: &str) {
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
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mgr = handle.state::<DownloadManager>();
        let prefs = mgr.get_preferences().await;
        if prefs.ask_before_captured_download {
            focus_main_window(&handle);
            let _ = handle.emit("capture:confirm", CapturePayload { url, filename });
        } else {
            let _ = mgr.add_download(url, filename, None).await;
        }
    });
}

fn handle_args(app: &AppHandle, args: &[String]) {
    for arg in args {
        if arg.starts_with("macfetch://") {
            handle_deep_link_url(app, arg);
        }
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show WinFetch", true, None::<&str>)?;
    let pause_all = MenuItem::with_id(app, "pause_all", "Pause All", true, None::<&str>)?;
    let open_folder =
        MenuItem::with_id(app, "open_downloads", "Open Downloads Folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &pause_all, &open_folder, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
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
                        .filter(|r| r.state == models::DownloadState::Downloading)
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
            pause_downloads,
            resume_downloads,
            cancel_downloads,
            retry_downloads,
            remove_downloads,
            get_preferences,
            update_preferences,
            reveal_download,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WinFetch");
}
