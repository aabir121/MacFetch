# Cross-Platform BitTorrent Support Plan (MacFetch & WinFetch)

**Goal:** Add first-class BitTorrent support (magnet links and `.torrent` files) to **both** **MacFetch** (macOS / SwiftUI) and **WinFetch** (Windows / Tauri v2) using a single shared Rust BitTorrent engine so protocol behavior, persistence semantics, and UX are identical on both platforms.

**Architecture:** Add a small standalone Rust daemon crate **`TorrentEngine/`** (`fetch-torrentd`) powered by `librqbit` (Apache-2.0, Tokio-based). Both desktop apps spawn and manage `fetch-torrentd` as a local bundled helper over a loopback JSON/HTTP (or line-delimited JSON-RPC over stdio) API authenticated with a per-launch random token. Neither app duplicates BitTorrent protocol logic, DHT state, or fastresume handling.

**Tech Stack:**
- Shared engine: Rust (`librqbit`, `tokio`, `serde`, `serde_json`, `axum` or stdio JSON-RPC)
- macOS: Swift / SwiftUI / SwiftData (`MacFetch/`)
- Windows: Rust / Tauri v2 / SQLite (`rusqlite`) / React + TypeScript (`WinFetch/`)
- Browser bridge: Chrome MV3 (`Extension/`) + macOS & Windows native messaging hosts (`NativeHost/`, `WinFetch/native-host/`)

---

## Global Constraints

- **One shared engine:** All BitTorrent networking (DHT, PEX, uTP, tracker announces, piece verification, fastresume, file selection, rate limiting) lives in `TorrentEngine/` (`fetch-torrentd`).
- **Backward compatibility:** Existing HTTP/HTTPS records, SQLite DBs, SwiftData stores, segment ledgers, Overview charts, and Analytics CSV exports continue working unchanged.
- **Safe defaults:**
  - Default seeding policy is **Stop on complete** (matches download-manager expectations and avoids surprise uploads on metered connections); ratio/continuous seeding is opt-in.
  - Registering as the OS default handler for `magnet:` / `.torrent` is opt-in in Settings.
  - Unavailable metrics render as `—`, never `0`.
- **Clean lifecycle:** `fetch-torrentd` is owned by the parent app and must shut down cleanly when MacFetch or WinFetch quits (plus self-exit if its parent PID/stdin closes to prevent orphaned processes).
- **Zero extra runtime requirements:** `fetch-torrentd` is compiled as a native binary per platform (`arm64` / `x86_64` macOS, `x86_64-pc-windows-msvc` Windows) and signed alongside each app bundle.

---

## Shared Sidecar Protocol (`TorrentEngine/`)

Run `fetch-torrentd` bound to `127.0.0.1:0` (ephemeral port written to stdout on startup alongside a random session token), **or** via line-delimited JSON-RPC over stdin/stdout (stdio avoids firewall prompts on loopback and automatically tears down on parent exit via EOF).

**Core API commands:**
- `add_magnet { uri, output_dir, paused? }` -> `{ id, info_hash }`
- `add_torrent_file { path, output_dir, selected_files?, paused? }` -> `{ id, info_hash }`
- `list_torrents` -> `[TorrentStatus]`
- `get_files { id }` -> `[{ index, path, size_bytes, downloaded_bytes, selected }]`
- `set_files { id, selected_indices }`
- `pause { id }` / `resume { id }`
- `remove { id, delete_files: bool }`
- `update_config { download_limit_bps, upload_limit_bps, dht_enabled, listen_port, stop_ratio? }`
- `shutdown`

**Event stream (1 Hz push):**
- `{ id, info_hash, name, state, total_bytes, downloaded_bytes, uploaded_bytes, download_speed, upload_speed, seeders, leechers, peers, error_message? }`

**Normalized states:** `metadata`, `verifying`, `queued`, `downloading`, `paused`, `seeding`, `completed`, `failed`, `cancelled`.

---

## Unified Data Model Changes

Apply the same logical schema to:
- **MacFetch:** `MacFetch/Models.swift` (all new SwiftData fields optional or defaulted for lightweight migration)
- **WinFetch:** `WinFetch/src-tauri/src/models.rs` + `WinFetch/src-tauri/src/db.rs` (`ALTER TABLE` migrations)
- **WinFetch UI:** `WinFetch/src/types.ts`

New fields on `DownloadRecord`:
- `kind`: `"http" | "torrent"` (default `"http"`)
- `infoHash`: optional hex string (primary dedup key for torrents)
- `uploadedBytes`: `Int64` / `i64` (default `0`)
- `errorMessage`: reused for tracker/metadata/disk errors

New preferences (persisted in `UserDefaults` on macOS and `preferences` SQLite table on Windows):
- `uploadRateLimitBps` (default `0` / unlimited)
- `seedStopPolicy`: `"stop_on_complete" | "ratio" | "manual"` (default `"stop_on_complete"`)
- `seedTargetRatio`: `Double` (default `1.0`)
- `torrentListenPort`: `Int` (default `0` / random)
- `torrentDhtEnabled`: `Bool` (default `true`)
- `torrentAskFileSelection`: `Bool` (default `true`)

---

## Implementation Tasks

### Task 1: Scaffold Shared `TorrentEngine/` (`fetch-torrentd`)
- Create `TorrentEngine/Cargo.toml` and `TorrentEngine/src/` (`main.rs`, `protocol.rs`, `engine.rs`, `config.rs`).
- Integrate `librqbit` with session persistence under a `--state-dir` argument passed by the host app (`~/Library/Application Support/MacFetch/torrents` or `%LocalAppData%\WinFetch\torrents`).
- Implement stdio JSON-RPC (or authenticated loopback HTTP + SSE) with EOF parent-exit watchdog.
- Add unit tests for magnet parsing, `.torrent` metadata inspection, state mapping, and clean shutdown.

### Task 2: Integrate `fetch-torrentd` in **WinFetch** (Windows)
- **Files:** `WinFetch/src-tauri/src/{models.rs,db.rs,torrent_client.rs,manager.rs,lib.rs}`, `WinFetch/src-tauri/tauri.conf.json`, `WinFetch/src-tauri/windows/hooks.nsh`.
- Add SQLite migration for `kind`, `info_hash`, `uploaded_bytes` and new states.
- Add `TorrentClient` wrapper managing the bundled `fetch-torrentd.exe` process via `tauri.conf.json` `bundle.resources`.
- Route `kind == "torrent"` in `DownloadManager` to `TorrentClient`; keep `SegmentDownloader` for HTTP.
- Feed torrent download speeds into `download_samples` so Overview and Analytics stay accurate.
- Handle `magnet:` URIs and `.torrent` file paths in `lib.rs` (`handle_deep_link_url`, `handle_args`) and `tauri.conf.json` (`deep-link` schemes).

### Task 3: Integrate `fetch-torrentd` in **MacFetch** (macOS)
- **Files:** `MacFetch/Models.swift`, `MacFetch/TorrentClient.swift` (new), `MacFetch/DownloadManager.swift`, `MacFetch/MacFetchApp.swift`, `MacFetch/Info.plist`, `MacFetch.xcodeproj`.
- Bundle `fetch-torrentd` into `MacFetch.app/Contents/Resources/fetch-torrentd` and ad-hoc/Developer ID sign it with the app.
- Extend `DownloadRecord` and `DownloadState` with lightweight migration-safe defaults.
- Add `TorrentClient` (`actor`) spawning `fetch-torrentd`, decoding 1 Hz status events, and sending commands.
- Route `kind == .torrent` in `DownloadManager`; terminate `fetch-torrentd` in `applicationWillTerminate`.
- Accept `magnet:` URLs and `.torrent` file opens in `MacFetchApp.swift` (`onOpenURL` / `NSApplicationDelegate`).

### Task 4: Shared UX & UI Parity (Both Apps)
- **WinFetch UI:** `WinFetch/src/types.ts`, `AddDownloadDialog.tsx`, `DownloadsTable.tsx`, `SpeedInspector.tsx`, `SettingsModal.tsx`, new `TorrentFileSelectDialog.tsx`.
- **MacFetch UI:** `MacFetch/ContentView.swift`, `MacFetch/MacFetchApp.swift` (`SettingsView`, `MenuBarDownloadsView`), new torrent file-selection sheet & inspector view.
- Features in **both** apps:
  - Add dialog accepts `http(s)://`, `magnet:?xt=...`, or `.torrent` file picker / drag-and-drop.
  - Optional file-selection dialog when metadata resolves for multi-file torrents.
  - **Torrents** sidebar filter / badge; torrent rows show peers/seeders and upload speed/ratio.
  - Inspector shows **Peers / Seeders**, **Upload speed & Ratio**, **Info hash**, and **Files list** (with file toggle support).
  - Remove confirmation offers *Remove from list* vs. *Remove and delete files*.
  - Menu bar (macOS) and tray (Windows) show active/seeding torrents with pause/stop actions.
  - Settings section for upload limit, seeding policy, listen port, DHT toggle, and file-selection prompt.

### Task 5: Browser Extension & Native Messaging Hosts
- **Files:** `Extension/background.js`, `NativeHost/macfetch-native-host`, `WinFetch/native-host/src/main.rs`.
- Intercept `.torrent` downloads (extension `.torrent` or MIME `application/x-bittorrent`).
- Allow `magnet:` URIs through both native messaging hosts and forward them via `macfetch://add?url=magnet:...` (preserving existing `http`/`https` behavior).

### Task 6: CI, Packaging & Verification
- Add cross-platform build steps for `fetch-torrentd` in GitHub Actions (Windows `x86_64-pc-windows-msvc` and macOS `universal` / host arch).
- Verify macOS signing (`codesign --verify --deep --strict`) covers `Contents/Resources/fetch-torrentd`.
- Verify Windows NSIS/MSI installer bundles `fetch-torrentd.exe` and cleanly registers/unregisters `magnet:` and `.torrent` associations if opted in.
- Smoke-test both platforms against a legal public-domain torrent (e.g., Linux ISO `.torrent` and magnet link): add → metadata → file select → download → pause → restart app → resume → complete/stop → remove.

---

## Key Risks & Mitigations

| Risk | Mitigation |
| --- | --- |
| Orphaned `fetch-torrentd` holding port after crash | Parent-exit watchdog (close on stdin EOF) + graceful shutdown hook on app quit. |
| SwiftData crash on existing MacFetch stores | Make all new `DownloadRecord` properties optional or provide default values; test upgrade from existing store. |
| Windows Firewall popup on listening port | Bind loopback IPC over stdio (no local HTTP port needed); only bind P2P port when a torrent starts. |
| App notarization / code signing failure on macOS | Sign `Contents/Resources/fetch-torrentd` explicitly with the same identity/flags before signing the `.app` bundle. |
