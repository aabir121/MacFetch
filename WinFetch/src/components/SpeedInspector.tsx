import { useEffect, useState } from "react";
import {
  Area,
  AreaChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  ExternalLink,
  FolderOpen,
  Pause,
  Play,
  RotateCcw,
  Square,
  Trash2,
  X,
} from "lucide-react";
import {
  DownloadConnectionSnapshot,
  DownloadRecord,
  TorrentFileInfo,
  TorrentStatusEvent,
  formatBytes,
  formatCount,
  formatRatio,
  formatSpeed,
} from "../types";

interface SpeedInspectorProps {
  record: DownloadRecord;
  speed: number;
  history: { t: number; speed: number }[];
  connections?: DownloadConnectionSnapshot;
  torrentStatus?: TorrentStatusEvent;
  onClose: () => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onStop: (id: string) => void;
  onRetry: (id: string) => void;
  onRemove: (id: string) => void;
  onLoadTorrentFiles: (id: string) => Promise<TorrentFileInfo[]>;
  onSetTorrentFiles: (id: string, selectedIndices: number[]) => Promise<void>;
  onOpenFile: (path: string) => void;
  onReveal: (path: string) => void;
}

export function SpeedInspector({
  record,
  speed,
  history,
  connections,
  torrentStatus,
  onClose,
  onPause,
  onResume,
  onStop,
  onRetry,
  onRemove,
  onLoadTorrentFiles,
  onSetTorrentFiles,
  onOpenFile,
  onReveal,
}: SpeedInspectorProps) {
  const [files, setFiles] = useState<TorrentFileInfo[]>([]);
  const [filesLoading, setFilesLoading] = useState(false);
  const [filesSaving, setFilesSaving] = useState(false);
  const [filesError, setFilesError] = useState<string | null>(null);

  const isTorrent = record.kind === "torrent";
  const torrentReady =
    isTorrent &&
    !!record.infoHash &&
    ["downloading", "verifying", "seeding", "completed"].includes(record.state);

  useEffect(() => {
    let cancelled = false;
    if (!torrentReady) {
      setFiles([]);
      setFilesError(null);
      setFilesLoading(false);
      return;
    }
    setFilesLoading(true);
    setFilesError(null);
    onLoadTorrentFiles(record.id)
      .then((list) => {
        if (!cancelled) setFiles(list);
      })
      .catch((err) => {
        if (!cancelled) {
          setFiles([]);
          setFilesError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!cancelled) setFilesLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [record.id, record.infoHash, record.state, torrentReady, onLoadTorrentFiles]);

  const toggleFile = async (file: TorrentFileInfo) => {
    if (filesSaving) return;
    const next = files.map((f) =>
      f.index === file.index ? { ...f, selected: !f.selected } : f
    );
    const selectedIndices = next.filter((f) => f.selected).map((f) => f.index);
    if (selectedIndices.length === 0) return;
    const previous = files;
    setFiles(next);
    setFilesSaving(true);
    setFilesError(null);
    try {
      await onSetTorrentFiles(record.id, selectedIndices);
    } catch (err) {
      setFiles(previous);
      setFilesError(err instanceof Error ? err.message : String(err));
    } finally {
      setFilesSaving(false);
    }
  };

  const chartData = history.map((pt, idx) => ({
    idx,
    speedKB: Math.round(pt.speed / 1024),
  }));

  const canPause =
    record.state === "downloading" ||
    record.state === "metadata" ||
    record.state === "verifying" ||
    record.state === "seeding";
  const canStop =
    record.state === "downloading" ||
    record.state === "metadata" ||
    record.state === "verifying" ||
    record.state === "seeding" ||
    record.state === "paused" ||
    record.state === "queued";

  return (
    <aside className="inspector">
      <div className="inspector-header">
        <div>
          <div className="inspector-title" title={record.fileName}>
            {record.fileName}
          </div>
          <div className="inspector-sub">
            {record.state.toUpperCase()}
            {isTorrent ? " · TORRENT" : ""}
          </div>
        </div>
        <button className="icon-btn" onClick={onClose} title="Close Inspector">
          <X size={15} />
        </button>
      </div>

      <div className="inspector-actions">
        {canPause && (
          <button className="btn" onClick={() => onPause(record.id)}>
            <Pause size={13} /> Pause
          </button>
        )}
        {(record.state === "paused" || record.state === "queued") && (
          <button className="btn" onClick={() => onResume(record.id)}>
            <Play size={13} /> Resume
          </button>
        )}
        {isTorrent && canStop && (
          <button className="btn" onClick={() => onStop(record.id)}>
            <Square size={13} /> Stop
          </button>
        )}
        {(record.state === "failed" || record.state === "cancelled") && (
          <button className="btn" onClick={() => onRetry(record.id)}>
            <RotateCcw size={13} /> Retry
          </button>
        )}
        {record.state === "completed" && (
          <button
            className="btn btn-primary"
            onClick={() => onOpenFile(record.destinationPath)}
          >
            <ExternalLink size={13} /> Open
          </button>
        )}
        <button className="btn" onClick={() => onReveal(record.destinationPath)}>
          <FolderOpen size={13} /> Reveal
        </button>
        <button
          className="btn btn-danger"
          onClick={() => onRemove(record.id)}
          title="Remove download"
        >
          <Trash2 size={13} /> Remove
        </button>
      </div>

      {isTorrent && (
        <>
          <div className="inspector-section">
            <div className="inspector-label">BitTorrent</div>
            <div className="torrent-stats-grid">
              <div>
                <span>Peers</span>
                <strong>{formatCount(torrentStatus?.peers)}</strong>
              </div>
              <div>
                <span>Seeders</span>
                <strong>{formatCount(torrentStatus?.seeders)}</strong>
              </div>
              <div>
                <span>Leechers</span>
                <strong>{formatCount(torrentStatus?.leechers)}</strong>
              </div>
              <div>
                <span>Upload Speed</span>
                <strong>{formatSpeed(torrentStatus?.uploadSpeed ?? null)}</strong>
              </div>
              <div>
                <span>Ratio</span>
                <strong>{formatRatio(torrentStatus?.ratio)}</strong>
              </div>
              <div>
                <span>Uploaded</span>
                <strong>{formatBytes(record.uploadedBytes)}</strong>
              </div>
            </div>
            <div className="inspector-meta">
              <div>
                <span>Info hash</span>
                <strong className="mono-wrap">{record.infoHash ?? "—"}</strong>
              </div>
            </div>
          </div>

          <div className="inspector-section">
            <div className="inspector-label">
              Files{files.length > 0 ? ` (${files.length})` : ""}
            </div>
            {filesLoading && <div className="inspector-hint">Loading files…</div>}
            {filesError && !filesLoading && (
              <div className="modal-error">{filesError}</div>
            )}
            {!filesLoading && !filesError && files.length === 0 && (
              <div className="inspector-hint">
                {torrentReady
                  ? "No files available"
                  : "Waiting for torrent metadata…"}
              </div>
            )}
            {files.length > 0 && (
              <div className="torrent-file-list compact">
                {files.map((file) => (
                  <label key={file.index} className="torrent-file-row">
                    <input
                      type="checkbox"
                      checked={file.selected}
                      disabled={filesSaving}
                      onChange={() => void toggleFile(file)}
                    />
                    <span className="torrent-file-path" title={file.path}>
                      {file.path}
                    </span>
                    <span className="torrent-file-size">
                      {formatBytes(file.sizeBytes)}
                    </span>
                  </label>
                ))}
              </div>
            )}
          </div>
        </>
      )}

      <div className="inspector-section">
        <div className="inspector-label">Live Speed ({formatSpeed(speed)})</div>
        <div style={{ width: "100%", height: 140 }}>
          <ResponsiveContainer>
            <AreaChart data={chartData}>
              <XAxis dataKey="idx" hide />
              <YAxis width={42} tick={{ fill: "#94a3b8", fontSize: 11 }} />
              <Tooltip
                contentStyle={{
                  background: "#181c24",
                  border: "1px solid #2c3340",
                  borderRadius: 6,
                  fontSize: 12,
                }}
                formatter={(val: number) => [`${val} KB/s`, "Speed"]}
              />
              <Area
                type="monotone"
                dataKey="speedKB"
                stroke="#3b82f6"
                fill="#1d4ed8"
                fillOpacity={0.35}
                isAnimationActive={false}
              />
            </AreaChart>
          </ResponsiveContainer>
        </div>
      </div>

      {connections && (
        <div className="inspector-section">
          <div className="inspector-label">
            Segments ({connections.activeConnections} / {connections.targetConnections} active)
          </div>
          <div className="segment-list">
            {connections.segments.map((seg) => {
              const len = Math.max(1, seg.end - seg.start + 1);
              const pct = Math.min(100, Math.round((seg.completed / len) * 100));
              return (
                <div key={seg.id} className="segment-row">
                  <div className="progress-bar">
                    <div
                      className="progress-fill"
                      style={{
                        width: `${pct}%`,
                        background: seg.active ? "#3b82f6" : "#22c55e",
                      }}
                    />
                  </div>
                  <span className="segment-pct">{pct}%</span>
                </div>
              );
            })}
          </div>
        </div>
      )}

      <div className="inspector-section inspector-meta">
        <div>
          <span>Size</span>
          <strong>
            {record.totalBytes > 0
              ? `${formatBytes(record.downloadedBytes)} / ${formatBytes(record.totalBytes)}`
              : formatBytes(record.downloadedBytes)}
          </strong>
        </div>
        <div>
          <span>Peak Speed</span>
          <strong>{record.peakSpeed ? formatSpeed(record.peakSpeed) : "—"}</strong>
        </div>
        <div>
          <span>URL</span>
          <strong className="mono-wrap">{record.urlString}</strong>
        </div>
        <div>
          <span>Destination</span>
          <strong className="mono-wrap">{record.destinationPath}</strong>
        </div>
      </div>
    </aside>
  );
}
