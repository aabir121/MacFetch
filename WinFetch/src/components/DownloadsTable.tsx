import { useMemo, useState } from "react";
import {
  FolderOpen,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Search,
  Square,
  Trash2,
  SlidersHorizontal,
} from "lucide-react";
import {
  DownloadPreferences,
  DownloadRecord,
  RATE_LIMIT_PRESETS,
  TorrentStatusEvent,
  formatBytes,
  formatCount,
  formatDuration,
  formatRatio,
  formatSpeed,
  recordFileType,
} from "../types";

export type FilterKind =
  | "all"
  | "active"
  | "completed"
  | "paused"
  | "failed"
  | "torrents";
export type SortKind = "newest" | "oldest" | "name";
export type GroupKind = "none" | "type" | "day";

interface DownloadsTableProps {
  records: DownloadRecord[];
  speeds: Record<string, number>;
  torrentStatuses: Record<string, TorrentStatusEvent>;
  preferences: DownloadPreferences;
  selectedIds: Set<string>;
  inspectedId: string | null;
  filter: FilterKind;
  onSelectIds: (ids: Set<string>) => void;
  onInspect: (id: string | null) => void;
  onOpenAdd: () => void;
  onOpenSettings: () => void;
  onPause: (ids: string[]) => void;
  onResume: (ids: string[]) => void;
  onCancel: (ids: string[]) => void;
  onRetry: (ids: string[]) => void;
  onRemove: (ids: string[]) => void;
  onReveal: (path: string) => void;
  onOpenFile: (path: string) => void;
  onRateLimitChange: (bps: number) => void;
}

const STATE_BADGE: Record<string, { bg: string; fg: string; label: string }> = {
  queued: { bg: "#27272a", fg: "#d4d4d8", label: "Queued" },
  metadata: { bg: "#334155", fg: "#e0f2fe", label: "Fetching metadata" },
  verifying: { bg: "#3f3f46", fg: "#fde68a", label: "Verifying" },
  downloading: { bg: "#1d4ed8", fg: "#dbeafe", label: "Downloading" },
  paused: { bg: "#854d0e", fg: "#fef08a", label: "Paused" },
  seeding: { bg: "#0f766e", fg: "#ccfbf1", label: "Seeding" },
  completed: { bg: "#15803d", fg: "#dcfce7", label: "Completed" },
  failed: { bg: "#991b1b", fg: "#fee2e2", label: "Failed" },
  cancelled: { bg: "#3f3f46", fg: "#a1a1aa", label: "Cancelled" },
};

export function DownloadsTable({
  records,
  speeds,
  torrentStatuses,
  preferences,
  selectedIds,
  inspectedId,
  filter,
  onSelectIds,
  onInspect,
  onOpenAdd,
  onOpenSettings,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onRemove,
  onReveal,
  onOpenFile,
  onRateLimitChange,
}: DownloadsTableProps) {
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<SortKind>("newest");
  const [groupBy, setGroupBy] = useState<GroupKind>("none");

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = records.filter((r) => {
      if (filter === "torrents" && r.kind !== "torrent") return false;
      if (
        filter === "active" &&
        ![
          "downloading",
          "queued",
          "metadata",
          "verifying",
          "seeding",
        ].includes(r.state)
      ) {
        return false;
      }
      if (filter === "completed" && r.state !== "completed") return false;
      if (filter === "paused" && r.state !== "paused") return false;
      if (filter === "failed" && r.state !== "failed") return false;
      if (q && !r.fileName.toLowerCase().includes(q) && !r.urlString.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });

    list.sort((a, b) => {
      if (sortBy === "name") return a.fileName.localeCompare(b.fileName);
      if (sortBy === "oldest") return a.createdAt - b.createdAt;
      return b.createdAt - a.createdAt;
    });
    return list;
  }, [records, filter, query, sortBy]);

  const groups = useMemo(() => {
    if (groupBy === "none") return [{ label: "", items: filtered }];
    const map = new Map<string, DownloadRecord[]>();
    for (const r of filtered) {
      const key =
        groupBy === "type"
          ? recordFileType(r)
          : new Date(r.createdAt * 1000).toLocaleDateString();
      const arr = map.get(key) ?? [];
      arr.push(r);
      map.set(key, arr);
    }
    return Array.from(map.entries()).map(([label, items]) => ({ label, items }));
  }, [filtered, groupBy]);

  const selectedArray = Array.from(selectedIds);
  const allVisibleSelected =
    filtered.length > 0 && filtered.every((r) => selectedIds.has(r.id));

  const toggleAll = () => {
    if (allVisibleSelected) {
      onSelectIds(new Set());
    } else {
      onSelectIds(new Set(filtered.map((r) => r.id)));
    }
  };

  const toggleOne = (id: string) => {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onSelectIds(next);
  };

  const nowSec = Math.floor(Date.now() / 1000);

  return (
    <div className="downloads-pane">
      <div className="toolbar">
        <div className="toolbar-group">
          <button className="btn btn-primary" onClick={onOpenAdd}>
            <Plus size={15} /> Add URL
          </button>
          {selectedArray.length > 0 && (
            <>
              <button className="btn" onClick={() => onPause(selectedArray)} title="Pause selected">
                <Pause size={14} /> Pause
              </button>
              <button className="btn" onClick={() => onResume(selectedArray)} title="Resume selected">
                <Play size={14} /> Resume
              </button>
              <button className="btn" onClick={() => onCancel(selectedArray)} title="Stop selected">
                <Square size={14} /> Stop
              </button>
              <button className="btn btn-danger" onClick={() => onRemove(selectedArray)} title="Remove selected">
                <Trash2 size={14} /> Remove ({selectedArray.length})
              </button>
            </>
          )}
        </div>

        <div className="toolbar-group">
          <div className="search-box">
            <Search size={14} />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter filename or URL..."
            />
          </div>

          <select
            className="select"
            value={preferences.rateLimitBps}
            onChange={(e) => onRateLimitChange(Number(e.target.value))}
            title="Transfer Rate Limit"
          >
            {RATE_LIMIT_PRESETS.map((p) => (
              <option key={p.bps} value={p.bps}>
                {p.label}
              </option>
            ))}
          </select>

          <select
            className="select"
            value={sortBy}
            onChange={(e) => setSortBy(e.target.value as SortKind)}
            title="Sort"
          >
            <option value="newest">Newest</option>
            <option value="oldest">Oldest</option>
            <option value="name">Name</option>
          </select>

          <select
            className="select"
            value={groupBy}
            onChange={(e) => setGroupBy(e.target.value as GroupKind)}
            title="Group by"
          >
            <option value="none">No Grouping</option>
            <option value="type">Group by Type</option>
            <option value="day">Group by Day</option>
          </select>

          <button className="btn" onClick={onOpenSettings} title="Settings">
            <SlidersHorizontal size={14} />
          </button>
        </div>
      </div>

      <div className="table-wrap">
        <table className="dl-table">
          <thead>
            <tr>
              <th style={{ width: 34 }}>
                <input
                  type="checkbox"
                  checked={allVisibleSelected}
                  onChange={toggleAll}
                />
              </th>
              <th>State</th>
              <th>Filename</th>
              <th style={{ width: 150 }}>Progress</th>
              <th>Size</th>
              <th>Speed</th>
              <th>Upload / Ratio</th>
              <th>Peers / Seeders</th>
              <th>Elapsed</th>
              <th>ETA</th>
              <th>Type</th>
              <th style={{ width: 130 }}>Actions</th>
            </tr>
          </thead>
          <tbody>
            {groups.map((group) => (
              <>
                {group.label && (
                  <tr key={`group-${group.label}`} className="group-row">
                    <td colSpan={12}>{group.label}</td>
                  </tr>
                )}
                {group.items.map((r) => {
                  const badge = STATE_BADGE[r.state] ?? STATE_BADGE.queued;
                  const pct =
                    r.totalBytes > 0
                      ? Math.min(100, Math.round((r.downloadedBytes / r.totalBytes) * 100))
                      : r.state === "completed"
                      ? 100
                      : 0;
                  const speed = r.state === "downloading" ? speeds[r.id] ?? 0 : 0;
                  const elapsed =
                    r.startedAt != null
                      ? (r.completedAt ?? nowSec) - r.startedAt
                      : null;
                  const eta =
                    r.state === "downloading" && speed > 0 && r.totalBytes > r.downloadedBytes
                      ? (r.totalBytes - r.downloadedBytes) / speed
                      : null;
                  const isTorrent = r.kind === "torrent";
                  const torrentStatus = torrentStatuses[r.id];
                  const isInspected = inspectedId === r.id;
                  const canPause = [
                    "downloading",
                    "metadata",
                    "verifying",
                    "seeding",
                  ].includes(r.state);
                  const canStop =
                    isTorrent &&
                    [
                      "queued",
                      "metadata",
                      "verifying",
                      "downloading",
                      "paused",
                      "seeding",
                    ].includes(r.state);

                  return (
                    <tr
                      key={r.id}
                      className={isInspected ? "row-selected" : undefined}
                      onClick={() => onInspect(r.id)}
                      onDoubleClick={() => {
                        if (r.state === "completed") onOpenFile(r.destinationPath);
                      }}
                    >
                      <td onClick={(e) => e.stopPropagation()}>
                        <input
                          type="checkbox"
                          checked={selectedIds.has(r.id)}
                          onChange={() => toggleOne(r.id)}
                        />
                      </td>
                      <td>
                        <span
                          className="state-badge"
                          style={{ background: badge.bg, color: badge.fg }}
                        >
                          {badge.label}
                        </span>
                      </td>
                      <td className="filename-cell" title={r.urlString}>
                        <div className="filename-main">
                          {isTorrent && <span className="kind-badge">Torrent</span>}
                          {r.fileName}
                        </div>
                        {r.errorMessage && (
                          <div className="filename-err">{r.errorMessage}</div>
                        )}
                      </td>
                      <td>
                        <div className="progress-cell">
                          <div className="progress-bar">
                            <div
                              className="progress-fill"
                              style={{ width: `${pct}%` }}
                            />
                          </div>
                          <span className="progress-pct">{pct}%</span>
                        </div>
                      </td>
                      <td>
                        {r.totalBytes > 0
                          ? `${formatBytes(r.downloadedBytes)} / ${formatBytes(r.totalBytes)}`
                          : formatBytes(r.downloadedBytes)}
                      </td>
                      <td>{r.state === "downloading" ? formatSpeed(speed) : "—"}</td>
                      <td>
                        {isTorrent
                          ? `${formatSpeed(torrentStatus?.uploadSpeed ?? null)} · ${formatRatio(
                              torrentStatus?.ratio
                            )}`
                          : "—"}
                      </td>
                      <td>
                        {isTorrent
                          ? `${formatCount(torrentStatus?.peers)} / ${formatCount(
                              torrentStatus?.seeders
                            )}`
                          : "—"}
                      </td>
                      <td>{formatDuration(elapsed)}</td>
                      <td>{formatDuration(eta)}</td>
                      <td>{recordFileType(r)}</td>
                      <td onClick={(e) => e.stopPropagation()}>
                        <div className="row-actions">
                          {canPause ? (
                            <button
                              className="icon-btn"
                              onClick={() => onPause([r.id])}
                              title={r.state === "seeding" ? "Pause seeding" : "Pause"}
                            >
                              <Pause size={13} />
                            </button>
                          ) : r.state === "paused" || r.state === "queued" ? (
                            <button
                              className="icon-btn"
                              onClick={() => onResume([r.id])}
                              title="Resume"
                            >
                              <Play size={13} />
                            </button>
                          ) : r.state === "failed" || r.state === "cancelled" ? (
                            <button
                              className="icon-btn"
                              onClick={() => onRetry([r.id])}
                              title="Retry"
                            >
                              <RotateCcw size={13} />
                            </button>
                          ) : null}
                          {canStop && (
                            <button
                              className="icon-btn"
                              onClick={() => onCancel([r.id])}
                              title={r.state === "seeding" ? "Stop seeding" : "Stop"}
                            >
                              <Square size={13} />
                            </button>
                          )}
                          <button
                            className="icon-btn"
                            onClick={() => onReveal(r.destinationPath)}
                            title="Reveal in Explorer"
                          >
                            <FolderOpen size={13} />
                          </button>
                          <button
                            className="icon-btn"
                            onClick={() => onRemove([r.id])}
                            title="Remove"
                          >
                            <Trash2 size={13} />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </>
            ))}
            {filtered.length === 0 && (
              <tr>
                <td colSpan={12} className="empty-state">
                  No downloads match the current filter. Drop a URL, magnet link, or
                  .torrent file here or click <strong>Add URL</strong>.
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
