import { DragEvent, useEffect, useMemo, useRef, useState } from "react";
import {
  BarChart3,
  CheckCircle2,
  Download,
  LayoutDashboard,
  List,
  PauseCircle,
  AlertCircle,
} from "lucide-react";
import { useDownloads } from "./hooks/useDownloads";
import { DownloadsTable, FilterKind } from "./components/DownloadsTable";
import { SpeedInspector } from "./components/SpeedInspector";
import { AddDownloadDialog } from "./components/AddDownloadDialog";
import { AnalyticsWorkspace } from "./components/AnalyticsWorkspace";
import { CaptureConfirmDialog } from "./components/CaptureConfirmDialog";
import { OverviewDashboard } from "./components/OverviewDashboard";
import { SettingsModal } from "./components/SettingsModal";
import { TorrentFileSelectDialog } from "./components/TorrentFileSelectDialog";
import { RemoveConfirmDialog } from "./components/RemoveConfirmDialog";
import { DownloadRecord, TorrentFileInfo, formatSpeed } from "./types";

type AppSection = "overview" | "analytics" | "downloads";

export default function App() {
  const {
    records,
    samples,
    preferences,
    speeds,
    speedHistory,
    connections,
    torrentStatuses,
    pendingCapture,
    setPendingCapture,
    addDownload,
    getTorrentFiles,
    setTorrentFiles,
    pauseDownloads,
    resumeDownloads,
    cancelDownloads,
    retryDownloads,
    removeDownloads,
    updatePreferences,
    openDownload,
    revealDownload,
  } = useDownloads();

  const [section, setSection] = useState<AppSection>("downloads");
  const [filter, setFilter] = useState<FilterKind>("all");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [inspectedId, setInspectedId] = useState<string | null>(null);
  const [showAdd, setShowAdd] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const [removeIds, setRemoveIds] = useState<string[] | null>(null);
  const [fileSelection, setFileSelection] = useState<{
    record: DownloadRecord;
    files: TorrentFileInfo[];
  } | null>(null);
  const promptedTorrents = useRef<Set<string>>(new Set());

  const inspectedRecord = useMemo(
    () => records.find((r) => r.id === inspectedId) ?? null,
    [records, inspectedId]
  );

  const torrentCount = useMemo(
    () => records.filter((r) => r.kind === "torrent").length,
    [records]
  );

  const removeRecords = useMemo(
    () => (removeIds ? records.filter((r) => removeIds.includes(r.id)) : []),
    [records, removeIds]
  );

  useEffect(() => {
    if (!preferences.torrentAskFileSelection) return;
    for (const record of records) {
      if (record.kind !== "torrent" || !record.infoHash) continue;
      if (promptedTorrents.current.has(record.id)) continue;
      if (
        !["downloading", "verifying", "seeding", "completed"].includes(
          record.state
        )
      ) {
        continue;
      }
      promptedTorrents.current.add(record.id);
      getTorrentFiles(record.id)
        .then((files) => {
          if (files.length > 1) {
            setFileSelection((current) =>
              current ?? { record, files }
            );
          }
        })
        .catch(() => {
          // Metadata may not be ready yet; allow another attempt on the next update.
          promptedTorrents.current.delete(record.id);
        });
    }
  }, [records, preferences.torrentAskFileSelection, getTorrentFiles]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type !== "drop") return;
          const torrentPaths = event.payload.paths.filter((path) =>
            path.toLowerCase().endsWith(".torrent")
          );
          for (const path of torrentPaths) {
            addDownload(path).catch((err) => {
              console.error("Failed to add dropped torrent:", err);
            });
          }
        })
      )
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {
        // Browser preview / non-Tauri environments fall back to HTML5 drop.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [addDownload]);

  const aggregateSpeed = useMemo(
    () => Object.values(speeds).reduce((sum, v) => sum + v, 0),
    [speeds]
  );

  const handleDrop = async (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragActive(false);
    const raw =
      e.dataTransfer.getData("text/uri-list") ||
      e.dataTransfer.getData("text/plain");
    const candidate = raw
      .split(/\r?\n/)
      .map((s) => s.trim())
      .find(
        (s) =>
          s.startsWith("http://") ||
          s.startsWith("https://") ||
          s.startsWith("magnet:") ||
          s.toLowerCase().endsWith(".torrent")
      );
    if (candidate) {
      await addDownload(candidate);
    }
  };

  const navFilter = (f: FilterKind) => {
    setSection("downloads");
    setFilter(f);
  };

  const requestRemove = (ids: string[]) => {
    if (ids.length > 0) setRemoveIds(ids);
  };

  const confirmRemove = async (deleteFiles: boolean) => {
    const ids = removeIds;
    if (!ids) return;
    setRemoveIds(null);
    await removeDownloads(ids, deleteFiles);
    if (inspectedId && ids.includes(inspectedId)) setInspectedId(null);
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const id of ids) next.delete(id);
      return next;
    });
  };

  return (
    <div
      className="app-shell"
      onDragOver={(e) => {
        e.preventDefault();
        setDragActive(true);
      }}
      onDragLeave={() => setDragActive(false)}
      onDrop={handleDrop}
    >
      <aside className="sidebar">
        <div className="brand">
          <Download size={18} />
          <span>WinFetch</span>
        </div>

        <div className="nav-group">
          <button
            className={`nav-item ${section === "overview" ? "active" : ""}`}
            onClick={() => setSection("overview")}
          >
            <LayoutDashboard size={15} /> Overview
          </button>
          <button
            className={`nav-item ${section === "analytics" ? "active" : ""}`}
            onClick={() => setSection("analytics")}
          >
            <BarChart3 size={15} /> Analytics
          </button>
        </div>

        <div className="nav-divider" />

        <div className="nav-group">
          <button
            className={`nav-item ${section === "downloads" && filter === "all" ? "active" : ""}`}
            onClick={() => navFilter("all")}
          >
            <List size={15} /> All Downloads
          </button>
          <button
            className={`nav-item ${section === "downloads" && filter === "torrents" ? "active" : ""}`}
            onClick={() => navFilter("torrents")}
          >
            <Download size={15} /> Torrents
            {torrentCount > 0 && <span className="nav-badge">{torrentCount}</span>}
          </button>
          <button
            className={`nav-item ${section === "downloads" && filter === "active" ? "active" : ""}`}
            onClick={() => navFilter("active")}
          >
            <Download size={15} /> Active
          </button>
          <button
            className={`nav-item ${section === "downloads" && filter === "completed" ? "active" : ""}`}
            onClick={() => navFilter("completed")}
          >
            <CheckCircle2 size={15} /> Completed
          </button>
          <button
            className={`nav-item ${section === "downloads" && filter === "paused" ? "active" : ""}`}
            onClick={() => navFilter("paused")}
          >
            <PauseCircle size={15} /> Paused
          </button>
          <button
            className={`nav-item ${section === "downloads" && filter === "failed" ? "active" : ""}`}
            onClick={() => navFilter("failed")}
          >
            <AlertCircle size={15} /> Failed
          </button>
        </div>

        <div className="sidebar-footer">
          <div>Aggregate Speed</div>
          <strong>{aggregateSpeed > 0 ? formatSpeed(aggregateSpeed) : "Idle"}</strong>
        </div>
      </aside>

      <main className="main-area">
        {section === "downloads" && (
          <div className="downloads-layout">
            <DownloadsTable
              records={records}
              speeds={speeds}
              torrentStatuses={torrentStatuses}
              preferences={preferences}
              selectedIds={selectedIds}
              inspectedId={inspectedId}
              filter={filter}
              onSelectIds={setSelectedIds}
              onInspect={setInspectedId}
              onOpenAdd={() => setShowAdd(true)}
              onOpenSettings={() => setShowSettings(true)}
              onPause={pauseDownloads}
              onResume={resumeDownloads}
              onCancel={cancelDownloads}
              onRetry={retryDownloads}
              onRemove={requestRemove}
              onReveal={revealDownload}
              onOpenFile={openDownload}
              onRateLimitChange={(bps) =>
                updatePreferences({ ...preferences, rateLimitBps: bps })
              }
            />
            {inspectedRecord && (
              <SpeedInspector
                record={inspectedRecord}
                speed={speeds[inspectedRecord.id] ?? 0}
                history={speedHistory[inspectedRecord.id] ?? []}
                connections={connections[inspectedRecord.id]}
                torrentStatus={torrentStatuses[inspectedRecord.id]}
                onClose={() => setInspectedId(null)}
                onPause={(id) => pauseDownloads([id])}
                onResume={(id) => resumeDownloads([id])}
                onStop={(id) => cancelDownloads([id])}
                onRetry={(id) => retryDownloads([id])}
                onRemove={(id) => requestRemove([id])}
                onLoadTorrentFiles={getTorrentFiles}
                onSetTorrentFiles={setTorrentFiles}
                onOpenFile={openDownload}
                onReveal={revealDownload}
              />
            )}
          </div>
        )}

        {section === "overview" && (
          <OverviewDashboard
            records={records}
            samples={samples}
            onOpenAdd={() => setShowAdd(true)}
          />
        )}

        {section === "analytics" && (
          <AnalyticsWorkspace records={records} samples={samples} />
        )}
      </main>

      {dragActive && (
        <div className="drop-overlay">Drop URL anywhere to start download</div>
      )}

      {showAdd && (
        <AddDownloadDialog
          onClose={() => setShowAdd(false)}
          onAdd={async (url, fileName) => {
            await addDownload(url, fileName);
          }}
        />
      )}

      {showSettings && (
        <SettingsModal
          preferences={preferences}
          onClose={() => setShowSettings(false)}
          onSave={updatePreferences}
        />
      )}

      {pendingCapture && (
        <CaptureConfirmDialog
          capture={pendingCapture}
          onCancel={() => setPendingCapture(null)}
          onConfirm={async () => {
            const c = pendingCapture;
            setPendingCapture(null);
            await addDownload(c.url, c.filename ?? undefined);
          }}
        />
      )}

      {removeIds && removeRecords.length > 0 && (
        <RemoveConfirmDialog
          records={removeRecords}
          onCancel={() => setRemoveIds(null)}
          onConfirm={(deleteFiles) => void confirmRemove(deleteFiles)}
        />
      )}

      {fileSelection && (
        <TorrentFileSelectDialog
          record={fileSelection.record}
          files={fileSelection.files}
          onClose={() => setFileSelection(null)}
          onSave={async (selectedIndices) => {
            await setTorrentFiles(fileSelection.record.id, selectedIndices);
          }}
        />
      )}
    </div>
  );
}
