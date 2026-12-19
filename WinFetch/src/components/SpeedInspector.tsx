import {
  Area,
  AreaChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { ExternalLink, FolderOpen, Pause, Play, RotateCcw, X } from "lucide-react";
import {
  DownloadConnectionSnapshot,
  DownloadRecord,
  formatBytes,
  formatSpeed,
} from "../types";

interface SpeedInspectorProps {
  record: DownloadRecord;
  speed: number;
  history: { t: number; speed: number }[];
  connections?: DownloadConnectionSnapshot;
  onClose: () => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onRetry: (id: string) => void;
  onOpenFile: (path: string) => void;
  onReveal: (path: string) => void;
}

export function SpeedInspector({
  record,
  speed,
  history,
  connections,
  onClose,
  onPause,
  onResume,
  onRetry,
  onOpenFile,
  onReveal,
}: SpeedInspectorProps) {
  const chartData = history.map((pt, idx) => ({
    idx,
    speedKB: Math.round(pt.speed / 1024),
  }));

  return (
    <aside className="inspector">
      <div className="inspector-header">
        <div>
          <div className="inspector-title" title={record.fileName}>
            {record.fileName}
          </div>
          <div className="inspector-sub">{record.state.toUpperCase()}</div>
        </div>
        <button className="icon-btn" onClick={onClose} title="Close Inspector">
          <X size={15} />
        </button>
      </div>

      <div className="inspector-actions">
        {record.state === "downloading" && (
          <button className="btn" onClick={() => onPause(record.id)}>
            <Pause size={13} /> Pause
          </button>
        )}
        {(record.state === "paused" || record.state === "queued") && (
          <button className="btn" onClick={() => onResume(record.id)}>
            <Play size={13} /> Resume
          </button>
        )}
        {(record.state === "failed" || record.state === "cancelled") && (
          <button className="btn" onClick={() => onRetry(record.id)}>
            <RotateCcw size={13} /> Retry
          </button>
        )}
        {record.state === "completed" && (
          <button className="btn btn-primary" onClick={() => onOpenFile(record.destinationPath)}>
            <ExternalLink size={13} /> Open
          </button>
        )}
        <button className="btn" onClick={() => onReveal(record.destinationPath)}>
          <FolderOpen size={13} /> Reveal
        </button>
      </div>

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
