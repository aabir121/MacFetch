# `fetch-torrentd`

Shared BitTorrent sidecar daemon for **MacFetch** (macOS) and **WinFetch** (Windows), powered by [`librqbit`](https://github.com/ikatson/rqbit) (Apache-2.0).

## Usage

```sh
fetch-torrentd --state-dir <path> [--output-dir <path>] [--listen-port <port>] [--no-dht]
```

Communicates via line-delimited JSON over `stdin`/`stdout`. Exits cleanly on `{"id":"...","method":"shutdown"}` or when `stdin` reaches EOF (parent app exited).

## Commands

| Method | Params |
| --- | --- |
| `ping` | — |
| `add_magnet` | `{ uri, output_dir, paused? }` |
| `add_torrent_file` | `{ path, output_dir, selected_files?, paused? }` |
| `list_torrents` | — |
| `get_files` | `{ torrent_id }` |
| `set_files` | `{ torrent_id, selected_indices }` |
| `pause` | `{ torrent_id }` |
| `resume` | `{ torrent_id }` |
| `remove` | `{ torrent_id, delete_files? }` |
| `update_config` | `{ download_limit_bps?, upload_limit_bps?, dht_enabled?, listen_port?, seed_stop_policy?, seed_target_ratio? }` |
| `shutdown` | — |

## Events (pushed to `stdout`)

- `ready`: `{ version }`
- `torrents_snapshot` (1 Hz while torrents exist): `{ torrents: [TorrentStatus] }`

## Build & Test

```sh
cd TorrentEngine
cargo test
cargo build --release
```
