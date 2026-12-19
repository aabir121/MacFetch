import { DragEvent, useMemo, useState } from "react";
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
import { formatSpeed } from "./types";

type AppSection = "overview" | "analytics" | "downloads";

export default function App() {
  const {
    records,
    samples,
    preferences,
    speeds,
    speedHistory,
    connections,
    pendingCapture,
    setPendingCapture,
    addDownload,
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

  const inspectedRecord = useMemo(
    () => records.find((r) => r.id === inspectedId) ?? null,
    [records, inspectedId]
  );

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
      .find((s) => s.startsWith("http://") || s.startsWith("https://"));
    if (candidate) {
      await addDownload(candidate);
    }
  };

  const navFilter = (f: FilterKind) => {
    setSection("downloads");
    setFilter(f);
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
              onRemove={removeDownloads}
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
                onClose={() => setInspectedId(null)}
                onPause={(id) => pauseDownloads([id])}
                onResume={(id) => resumeDownloads([id])}
                onRetry={(id) => retryDownloads([id])}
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
    </div>
  );
}
