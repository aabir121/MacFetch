import { useMemo, useState } from "react";
import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { Download } from "lucide-react";
import {
  DownloadRecord,
  DownloadSample,
  formatBytes,
  formatSpeed,
  getFileType,
} from "../types";
import {
  AnalyticsBreakdown,
  AnalyticsDelta,
  AnalyticsRange,
  buildWorkspaceSnapshot,
  sourceDomain,
} from "../utils/analytics";

interface AnalyticsWorkspaceProps {
  records: DownloadRecord[];
  samples: DownloadSample[];
}

function formatDelta(d: AnalyticsDelta, formatter: (n: number) => string): string {
  const sign = d.absolute >= 0 ? "+" : "-";
  const base = `${sign}${formatter(Math.abs(d.absolute))}`;
  if (d.percentage == null) return base;
  const pct = Math.round(d.percentage * 100);
  return `${base} (${pct >= 0 ? "+" : ""}${pct}%)`;
}

export function AnalyticsWorkspace({ records, samples }: AnalyticsWorkspaceProps) {
  const [days, setDays] = useState<number>(7);
  const [fileTypeFilter, setFileTypeFilter] = useState<string>("all");
  const [statusFilter, setStatusFilter] = useState<string>("all");
  const [domainFilter, setDomainFilter] = useState<string>("all");
  const [breakdown, setBreakdown] = useState<AnalyticsBreakdown>("fileType");

  const availableTypes = useMemo(
    () => Array.from(new Set(records.map((r) => getFileType(r.fileName)))).sort(),
    [records]
  );

  const availableDomains = useMemo(
    () => Array.from(new Set(records.map((r) => sourceDomain(r)))).sort(),
    [records]
  );

  const range: AnalyticsRange = useMemo(
    () => (days === 1 ? { kind: "today" } : { kind: "days", count: days }),
    [days]
  );

  const snapshot = useMemo(
    () =>
      buildWorkspaceSnapshot(records, samples, {
        range,
        fileTypes: fileTypeFilter === "all" ? [] : [fileTypeFilter],
        statuses: statusFilter === "all" ? [] : [statusFilter],
        domains: domainFilter === "all" ? [] : [domainFilter],
        breakdown,
      }),
    [records, samples, range, fileTypeFilter, statusFilter, domainFilter, breakdown]
  );

  const exportCsv = () => {
    const blob = new Blob([snapshot.csv], { type: "text/csv;charset=utf-8;" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `winfetch-analytics-${new Date().toISOString().slice(0, 10)}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="dashboard-view">
      <div className="dashboard-header">
        <div>
          <h1>Analytics</h1>
          <p>Filtered breakdowns, period comparisons, and activity export</p>
        </div>
        <div className="toolbar-group">
          <select
            className="select"
            value={days}
            onChange={(e) => setDays(Number(e.target.value))}
          >
            <option value={1}>Today</option>
            <option value={7}>Last 7 days</option>
            <option value={30}>Last 30 days</option>
          </select>

          <select
            className="select"
            value={fileTypeFilter}
            onChange={(e) => setFileTypeFilter(e.target.value)}
          >
            <option value="all">All Types</option>
            {availableTypes.map((t) => (
              <option key={t} value={t}>
                {t}
              </option>
            ))}
          </select>

          <select
            className="select"
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value)}
          >
            <option value="all">All States</option>
            <option value="completed">Completed</option>
            <option value="failed">Failed</option>
            <option value="paused">Paused</option>
            <option value="cancelled">Cancelled</option>
          </select>

          <select
            className="select"
            value={domainFilter}
            onChange={(e) => setDomainFilter(e.target.value)}
          >
            <option value="all">All Domains</option>
            {availableDomains.map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </select>

          <button className="btn btn-primary" onClick={exportCsv}>
            <Download size={14} /> Export CSV
          </button>
        </div>
      </div>

      <div className="kpi-grid">
        <div className="kpi-card">
          <span>Completed</span>
          <strong>{snapshot.summary.completedCount}</strong>
          <small>{formatDelta(snapshot.deltas.downloads, (n) => `${Math.round(n)}`)} vs prior</small>
        </div>
        <div className="kpi-card">
          <span>Total Data</span>
          <strong>{formatBytes(snapshot.summary.totalBytes)}</strong>
          <small>{formatDelta(snapshot.deltas.data, formatBytes)} vs prior</small>
        </div>
        <div className="kpi-card">
          <span>Average Speed</span>
          <strong>
            {snapshot.summary.averageSpeed != null
              ? formatSpeed(snapshot.summary.averageSpeed)
              : "—"}
          </strong>
        </div>
        <div className="kpi-card">
          <span>Matching Records</span>
          <strong>{snapshot.records.length}</strong>
        </div>
      </div>

      <div className="chart-panel">
        <div className="chart-panel-header">
          <strong>Data Volume Breakdown</strong>
          <div className="segmented">
            <button
              className={breakdown === "fileType" ? "seg-btn active" : "seg-btn"}
              onClick={() => setBreakdown("fileType")}
            >
              File Type
            </button>
            <button
              className={breakdown === "sourceDomain" ? "seg-btn active" : "seg-btn"}
              onClick={() => setBreakdown("sourceDomain")}
            >
              Source Domain
            </button>
          </div>
        </div>

        <div style={{ width: "100%", height: 220 }}>
          <ResponsiveContainer>
            <BarChart data={snapshot.breakdown}>
              <CartesianGrid stroke="#222834" strokeDasharray="3 3" />
              <XAxis dataKey="label" tick={{ fill: "#94a3b8", fontSize: 11 }} />
              <YAxis
                width={68}
                tick={{ fill: "#94a3b8", fontSize: 11 }}
                tickFormatter={(v: number) => formatBytes(v)}
              />
              <Tooltip
                contentStyle={{
                  background: "#181c24",
                  border: "1px solid #2c3340",
                  borderRadius: 6,
                  fontSize: 12,
                }}
                formatter={(v: number) => [formatBytes(v), "Data"]}
              />
              <Bar dataKey="value" fill="#3b82f6" radius={[4, 4, 0, 0]} isAnimationActive={false} />
            </BarChart>
          </ResponsiveContainer>
        </div>
      </div>

      <div className="chart-panel">
        <div className="chart-panel-header">
          <strong>Filtered Activity ({snapshot.records.length})</strong>
        </div>
        <div className="table-wrap" style={{ maxHeight: 240 }}>
          <table className="dl-table">
            <thead>
              <tr>
                <th>Filename</th>
                <th>State</th>
                <th>Size</th>
                <th>Type</th>
                <th>Domain</th>
                <th>Created</th>
              </tr>
            </thead>
            <tbody>
              {snapshot.records.map((r) => (
                <tr key={r.id}>
                  <td>{r.fileName}</td>
                  <td>{r.state}</td>
                  <td>{formatBytes(r.totalBytes || r.downloadedBytes)}</td>
                  <td>{getFileType(r.fileName)}</td>
                  <td>{sourceDomain(r)}</td>
                  <td>{new Date(r.createdAt * 1000).toLocaleString()}</td>
                </tr>
              ))}
              {snapshot.records.length === 0 && (
                <tr>
                  <td colSpan={6} className="empty-state">
                    No activity in the selected filters.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
