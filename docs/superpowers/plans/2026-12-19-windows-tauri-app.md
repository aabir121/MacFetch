# Windows App (WinFetch) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Build a lightweight, high-performance Windows desktop version of MacFetch (**WinFetch**) using Tauri v2 (Rust backend + React/TypeScript UI) with feature parity for parallel segmented downloads, SQLite persistence, Overview/Analytics dashboards, System Tray controls, and Chrome Native Messaging integration.

**Architecture:** Place the Windows app in a self-contained `WinFetch/` directory alongside `MacFetch/`. Use a Cargo workspace containing the Tauri v2 desktop app (`WinFetch/src-tauri`) and a standalone ~1 MB Chrome Native Messaging host executable (`WinFetch/native-host`). The Rust backend handles HTTP range probing, parallel segmented downloads with persisted segment ledgers, rate limiting, SQLite storage (`rusqlite`), System Tray controls, deep-linking (`macfetch://`), and single-instance IPC. The React/TypeScript frontend renders the Downloads workspace, speed inspector, Overview dashboard, and Analytics workspace inside Windows' built-in Edge WebView2.

**Tech Stack:** Rust (`tokio`, `reqwest`, `rusqlite`, `serde`, `tauri` v2), TypeScript, React, Vite, ECharts/Recharts, NSIS/MSI bundler, GitHub Actions (`windows-latest`).

## Global Constraints

- Keep `MacFetch/` and existing macOS build/install flows untouched.
- Reuse `Extension/` (Manifest V3 Chrome extension) without breaking macOS compatibility; keep Native Messaging host identifier `com.macfetch.native` and URL scheme `macfetch://` compatible.
- Persist all app state and SQLite data under `%LocalAppData%\WinFetch\` (no cloud sync or external database dependencies).
- Unavailable analytics metrics must render as `—`, never as `0`.
- Windows builds must not require Python or third-party runtimes on end-user machines (`winfetch-native-host.exe` must be a compiled native binary, and Edge WebView2 is built into Windows 10/11).

## Review Focus

- **Segment ledger & recovery:** Interrupted downloads from an unclean exit must transition from `downloading` to `paused` on startup and resume from persisted `SegmentLedger` checkpoints without corrupting files.
- **Single-instance Chrome capture:** Launching `winfetch-native-host.exe` or `macfetch://add?url=...` while WinFetch is already open must forward the URL + filename to the running instance without spawning a duplicate window.
- **Windows Registry & Installer:** NSIS/MSI installer must cleanly register and unregister both `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.macfetch.native` and `HKCU\Software\Classes\macfetch`.
- **Rate limiting & cancellation:** Pausing/cancelling must abort active HTTP streams promptly and preserve `.part` / ledger files for resume (or clean them up on cancel/remove).

---

### Task 1: Scaffold the `WinFetch/` Tauri v2 + Cargo Workspace

**Files:**
- Create: `WinFetch/package.json`
- Create: `WinFetch/tsconfig.json`
- Create: `WinFetch/vite.config.ts`
- Create: `WinFetch/index.html`
- Create: `WinFetch/src/main.tsx`
- Create: `WinFetch/src/App.tsx`
- Create: `WinFetch/Cargo.toml` (workspace root for `src-tauri` and `native-host`)
- Create: `WinFetch/src-tauri/Cargo.toml`
- Create: `WinFetch/src-tauri/tauri.conf.json`
- Create: `WinFetch/src-tauri/capabilities/default.json`
- Create: `WinFetch/src-tauri/src/main.rs`
- Create: `WinFetch/src-tauri/src/lib.rs`

**Interfaces:**
- Cargo workspace members: `src-tauri` (`winfetch`) and `native-host` (`winfetch-native-host`).
- Tauri plugins configured in `lib.rs`: `tauri-plugin-single-instance`, `tauri-plugin-deep-link`, `tauri-plugin-dialog`, `tauri-plugin-opener`.
- Custom URL scheme `macfetch` registered in `tauri.conf.json`.

- [ ] **Step 1: Initialize frontend workspace**

Set up `WinFetch/package.json` with React, TypeScript, Vite, `@tauri-apps/api`, `@tauri-apps/plugin-dialog`, `@tauri-apps/plugin-opener`, and a lightweight charting library (e.g., `recharts` or `echarts`).

- [ ] **Step 2: Initialize Cargo workspace and Tauri v2 config**

Configure `WinFetch/Cargo.toml` as a workspace, add `tauri` (with `tray-icon` feature), `tokio`, `reqwest`, `rusqlite` (with `bundled` feature), `serde`, `serde_json`, `uuid`, and `chrono` to `src-tauri/Cargo.toml`.

- [ ] **Step 3: Verify skeleton build**

Run `npm install` and `cargo check` in `WinFetch/`.

Expected: Workspace compiles cleanly with zero errors.

---

### Task 2: Implement SQLite Persistence & Domain Models

**Files:**
- Create: `WinFetch/src-tauri/src/models.rs`
- Create: `WinFetch/src-tauri/src/db.rs`

**Interfaces:**
- `DownloadState`: `Queued | Downloading | Paused | Completed | Failed | Cancelled`
- `DownloadRecord`: `id`, `url_string`, `file_name`, `destination_path`, `state`, `total_bytes`, `downloaded_bytes`, `created_at`, `started_at`, `completed_at`, `peak_speed`, `error_message`
- `DownloadSample`: `id`, `record_id`, `timestamp`, `downloaded_bytes`, `speed`, `state`
- `DownloadPreferences`: `download_location_path`, `rate_limit_bps`, `max_connections`, `ask_before_captured_download`
- `Db::open_default()` -> opens `%LocalAppData%\WinFetch\winfetch.db`, runs migrations, and resets any stale `downloading` rows to `paused`.

- [ ] **Step 1: Define Rust domain structs and enums**

Mirror `MacFetch/Models.swift` with `Serialize`/`Deserialize` (`camelCase` JSON keys) so Tauri IPC payloads match TypeScript types directly.

- [ ] **Step 2: Create SQLite schema and migrations**

Create `downloads`, `download_samples`, and `preferences` tables with indexes on `download_samples(record_id, timestamp)` and `downloads(created_at)`.

- [ ] **Step 3: Implement CRUD + startup recovery**

Add methods to insert/update/delete `DownloadRecord`, batch-insert `DownloadSample`, query records/samples, and mark any `downloading` rows as `paused` on startup.

- [ ] **Step 4: Unit test DB recovery and CRUD**

Run `cargo test -p winfetch db::tests` using an in-memory SQLite database.

Expected: All CRUD, preference persistence, and startup recovery tests pass.

---

### Task 3: Port the Parallel Segmented Download Engine

**Files:**
- Create: `WinFetch/src-tauri/src/engine.rs`
- Create: `WinFetch/src-tauri/src/manager.rs`

**Interfaces:**
- `RangeCoordinator` (actor/mutex-guarded state) managing `SegmentLedger` JSON checkpoint files (`.winfetch-ledger.json`), dynamic segment splitting, and adaptive `target_connections` (1–32).
- `DownloadManager` managing active `CancellationToken`s, duplicate URL guard, rate-limit token bucket (`DownloadRateLimit`), and periodic Tauri event emission (`download:progress`, `download:connections`, `download:updated`).
- Tauri commands: `list_downloads`, `add_download`, `pause_downloads`, `resume_downloads`, `stop_downloads`, `retry_downloads`, `remove_downloads`, `get_preferences`, `update_preferences`, `open_download`, `reveal_download`.

- [ ] **Step 1: Implement HTTP range probe and single-stream fallback**

Send `HEAD` (or `GET` with `Range: bytes=0-0`) via `reqwest` to detect `Content-Length` and `Accept-Ranges: bytes`. Fall back to single-stream download when range requests are unsupported or size is unknown.

- [ ] **Step 2: Implement `RangeCoordinator` and `.part` segment downloads**

Port the segment-splitting, ledger persistence, and ordered merge logic from `MacFetch/DownloadEngine.swift` using `tokio::fs::File` and `tokio::task::JoinSet`.

- [ ] **Step 3: Implement throttling, speed sampling, and lifecycle events**

Add byte-rate throttling, compute aggregate speed and ETA on a 250–500 ms tick, record `DownloadSample` rows, update `peak_speed`, and emit Tauri events to the frontend.

- [ ] **Step 4: Implement Windows File Explorer actions**

Use `std::process::Command::new("explorer").args(["/select,", &path])` for `reveal_download`, and `tauri-plugin-opener` for `open_download` and opening the Downloads folder.

- [ ] **Step 5: Integration test against local fixture server**

Start `python3 TestAssets/server.py` and run `cargo test -p winfetch engine::tests` (or a smoke test binary) downloading `http://127.0.0.1:8765/macfetch-browser-trigger.txt`.

Expected: File downloads cleanly, matches expected bytes, and ledger/temp files are cleaned up on completion.

---

### Task 4: Build the React UI, System Tray & Deep-Link Handling

**Files:**
- Create: `WinFetch/src/types.ts`
- Create: `WinFetch/src/hooks/useDownloads.ts`
- Create: `WinFetch/src/components/DownloadsTable.tsx`
- Create: `WinFetch/src/components/SpeedInspector.tsx`
- Create: `WinFetch/src/components/AddDownloadDialog.tsx`
- Create: `WinFetch/src/components/CaptureConfirmDialog.tsx`
- Create: `WinFetch/src/components/SettingsModal.tsx`
- Modify: `WinFetch/src/App.tsx`
- Modify: `WinFetch/src-tauri/src/lib.rs`

**Interfaces:**
- Sidebar navigation: `Overview`, `Analytics`, and filter list (`All`, `Active`, `Completed`, `Paused`, `Failed`).
- `DownloadsTable`: columns for State, Filename, Progress, Size, Speed, Elapsed Time, Estimated Time, Type; multi-select with bulk Pause/Resume/Stop/Remove; drag-and-drop URL support; search, sort, group by type/day, and transfer rate limit selector.
- `TrayIconBuilder`: System Tray icon with active downloads summary, Pause All, Open WinFetch, Open Downloads Folder, and Quit.

- [ ] **Step 1: Wire Tauri IPC & event listeners in `useDownloads.ts`**

Subscribe to `download:progress`, `download:updated`, `download:connections`, and `capture:confirm` events; invoke Rust commands for all actions.

- [ ] **Step 2: Build Downloads workspace + Speed Inspector**

Implement `DownloadsTable.tsx`, `SpeedInspector.tsx` (live speed chart + active segment bars), `AddDownloadDialog.tsx`, and `SettingsModal.tsx` (folder picker via `@tauri-apps/plugin-dialog` + capture confirmation toggle).

- [ ] **Step 3: Implement System Tray & Single-Instance Deep-Link handler**

In `lib.rs`, configure `tauri-plugin-single-instance` so secondary launches pass CLI/deep-link args (`macfetch://add?url=...&filename=...`) to the main window, triggering either auto-start or `CaptureConfirmDialog` depending on user preference.

- [ ] **Step 4: Smoke-test UI locally**

Run `npm run tauri dev` in `WinFetch/` (works on macOS for UI/engine verification) and test adding, pausing, resuming, multi-selecting, and inspecting a download from `TestAssets/server.py`.

Expected: UI updates smoothly, tray icon works, and all table columns/actions behave like `MacFetch`.

---

### Task 5: Port Overview Dashboard & Analytics Workspace

**Files:**
- Create: `WinFetch/src-tauri/src/analytics.rs` (or `WinFetch/src/utils/analytics.ts`)
- Create: `WinFetch/src/components/OverviewDashboard.tsx`
- Create: `WinFetch/src/components/AnalyticsWorkspace.tsx`

**Interfaces:**
- `AnalyticsRange`: `today | days(7 | 30) | custom(start, end)`
- `AnalyticsMetric`: `downloads | data | speed`
- `summarize(records, samples, range)` -> `AnalyticsSummary` (`completedCount`, `startedCount`, `totalBytes`, `averageSpeed`, `peakSpeed`, `lowSpeed`, `successRate`, `averageDuration`, `mostActiveDate`)
- `points(records, samples, range, metric)` -> `AnalyticsPoint[]`
- CSV export via `@tauri-apps/plugin-dialog` save picker + Rust file write.

- [ ] **Step 1: Port `DownloadAnalytics` aggregation logic**

Translate `MacFetch/DownloadAnalytics.swift` bucket normalization, active-delta speed math, and period comparison logic, keeping `—` for unavailable values.

- [ ] **Step 2: Build `OverviewDashboard.tsx`**

Implement KPI cards, range/metric pickers, and Downloads/Data/Speed area/line charts with tooltips.

- [ ] **Step 3: Build `AnalyticsWorkspace.tsx`**

Implement shared filters, period-over-period comparisons, outcome/source breakdowns, filtered activity table, and CSV export.

- [ ] **Step 4: Verify analytics calculations**

Run unit tests covering empty state, retries, active-only speed averages, and local-day boundary bucketing.

Expected: All analytics unit tests pass and charts render accurately.

---

### Task 6: Build Windows Chrome Native Messaging Host & Installer

**Files:**
- Create: `WinFetch/native-host/Cargo.toml`
- Create: `WinFetch/native-host/src/main.rs`
- Create: `WinFetch/src-tauri/windows/hooks.nsh` (NSIS installer/uninstaller registry hooks)
- Create: `WinFetch/src-tauri/resources/com.macfetch.native.windows.json`
- Create: `.github/workflows/build-windows.yml`

**Interfaces:**
- `winfetch-native-host.exe`: reads 4-byte little-endian length-prefixed JSON from `stdin`, validates `http://`/`https://` URLs, launches/forwards `macfetch://add?url=...&filename=...` to `WinFetch.exe` via Windows `ShellExecute` or Named Pipe, and writes `{"ok": true}` to `stdout`.
- NSIS `hooks.nsh`:
  - `NSIS_HOOK_POSTINSTALL`: writes `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.macfetch.native` pointing to the installed `com.macfetch.native.json` (with `"path"` set to `$INSTDIR\winfetch-native-host.exe`) and registers `HKCU\Software\Classes\macfetch\shell\open\command`.
  - `NSIS_HOOK_POSTUNINSTALL`: removes both registry keys cleanly.

- [ ] **Step 1: Implement `winfetch-native-host.exe`**

Keep dependencies minimal (`serde`, `serde_json`, `urlencoding` or percent-encoding) so the compiled `.exe` is ~1 MB and starts in milliseconds.

- [ ] **Step 2: Configure Tauri NSIS bundling and registry hooks**

Include `winfetch-native-host.exe` as an external binary/resource in `tauri.conf.json` and wire `hooks.nsh` so Chrome Native Messaging works out-of-the-box after installation.

- [ ] **Step 3: Add GitHub Actions Windows build workflow**

Configure `.github/workflows/build-windows.yml` on `windows-latest` to build `winfetch-native-host.exe`, run `cargo test`, build the Tauri NSIS/MSI installer via `tauri-apps/tauri-action`, and upload the installer artifact.

- [ ] **Step 4: End-to-end verification on Windows**

Install the generated NSIS `.exe` on Windows 10/11, load `Extension/` in `chrome://extensions`, start `python3 TestAssets/server.py`, trigger a browser download, and confirm WinFetch intercepts and completes the transfer.

Expected: Chrome download is cancelled/erased, WinFetch receives the URL and exact filename, and the file saves to the configured Windows Downloads folder.
