import { useMemo, useState } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { Plus } from "lucide-react";
import {
  DownloadRecord,
  DownloadSample,
  formatBytes,
  formatDuration,
  formatSpeed,
} from "../types";
import {
  AnalyticsMetric,
  AnalyticsRange,
  buildPoints,
  summarize,
} from "../utils/analytics";

interface OverviewDashboardProps {
  records: DownloadRecord[];
  samples: DownloadSample[];
  onOpenAdd: () => void;
}

type PresetRange = "today" | "7d" | "30d" | "custom";

export function OverviewDashboard({
  records,
  samples,
  onOpenAdd,
}: OverviewDashboardProps) {
  const [preset, setPreset] = useState<PresetRange>("7d");
  const [customStart, setCustomStart] = useState(() =>
    new Date(Date.now() - 6 * 86_400_000).toISOString().slice(0, 10)
  );
  const [customEnd, setCustomEnd] = useState(() =>
    new Date().toISOString().slice(0, 10)
  );
  const [metric, setMetric] = useState<AnalyticsMetric>("downloads");

  const range: AnalyticsRange = useMemo(() => {
    if (preset === "today") return { kind: "today" };
    if (preset === "7d") return { kind: "days", count: 7 };
    if (preset === "30d") return { kind: "days", count: 30 };
    return {
      kind: "custom",
      start: new Date(`${customStart}T00:00:00`),
      end: new Date(`${customEnd}T00:00:00`),
    };
  }, [preset, customStart, customEnd]);

  const summary = useMemo(
    () => summarize(records, samples, range),
    [records, samples, range]
  );

  const points = useMemo(
    () => buildPoints(records, samples, range, metric),
    [records, samples, range, metric]
  );

  const formatMetricValue = (v: number) => {
    if (metric === "downloads") return `${Math.round(v)}`;
    if (metric === "data") return formatBytes(v);
    return formatSpeed(v);
  };

  return (
    <div className="dashboard-view">
      <div className="dashboard-header">
        <div>
          <h1>Overview</h1>
          <p>Download activity, throughput, and transfer insights</p>
        </div>
        <div className="toolbar-group">
          <select
            className="select"
            value={preset}
            onChange={(e) => setPreset(e.target.value as PresetRange)}
          >
            <option value="today">Today</option>
            <option value="7d">Last 7 days</option>
            <option value="30d">Last 30 days</option>
            <option value="custom">Custom range</option>
          </select>

          {preset === "custom" && (
            <>
              <input
                type="date"
                className="select"
                value={customStart}
                onChange={(e) => setCustomStart(e.target.value)}
              />
              <input
                type="date"
                className="select"
                value={customEnd}
                onChange={(e) => setCustomEnd(e.target.value)}
              />
            </>
          )}

          <button className="btn btn-primary" onClick={onOpenAdd}>
            <Plus size={14} /> Add URL
          </button>
        </div>
      </div>

      <div className="kpi-grid">
        <div className="kpi-card">
          <span>Completed Downloads</span>
          <strong>{summary.completedCount}</strong>
        </div>
        <div className="kpi-card">
          <span>Total Data</span>
          <strong>{formatBytes(summary.totalBytes)}</strong>
        </div>
        <div className="kpi-card">
          <span>Average Speed</span>
          <strong>{summary.averageSpeed != null ? formatSpeed(summary.averageSpeed) : "—"}</strong>
        </div>
        <div className="kpi-card">
          <span>Peak Speed</span>
          <strong>{summary.peakSpeed != null ? formatSpeed(summary.peakSpeed) : "—"}</strong>
        </div>
        <div className="kpi-card">
          <span>Low Speed</span>
          <strong>{summary.lowSpeed != null ? formatSpeed(summary.lowSpeed) : "—"}</strong>
        </div>
        <div className="kpi-card">
          <span>Success Rate</span>
          <strong>
            {summary.successRate != null
              ? `${Math.round(summary.successRate * 100)}%`
              : "—"}
          </strong>
        </div>
        <div className="kpi-card">
          <span>Avg Duration</span>
          <strong>{formatDuration(summary.averageDuration)}</strong>
        </div>
        <div className="kpi-card">
          <span>Most Active Day</span>
          <strong>
            {summary.mostActiveDate != null
              ? new Date(summary.mostActiveDate * 1000).toLocaleDateString()
              : "—"}
          </strong>
        </div>
      </div>

      <div className="chart-panel">
        <div className="chart-panel-header">
          <strong>Activity Trend</strong>
          <div className="segmented">
            {(["downloads", "data", "speed"] as AnalyticsMetric[]).map((m) => (
              <button
                key={m}
                className={metric === m ? "seg-btn active" : "seg-btn"}
                onClick={() => setMetric(m)}
              >
                {m === "downloads" ? "Downloads" : m === "data" ? "Data" : "Speed"}
              </button>
            ))}
          </div>
        </div>

        <div style={{ width: "100%", height: 280 }}>
          <ResponsiveContainer>
            <AreaChart data={points}>
              <CartesianGrid stroke="#222834" strokeDasharray="3 3" />
              <XAxis dataKey="label" tick={{ fill: "#94a3b8", fontSize: 11 }} />
              <YAxis
                width={68}
                tick={{ fill: "#94a3b8", fontSize: 11 }}
                tickFormatter={formatMetricValue}
              />
              <Tooltip
                contentStyle={{
                  background: "#181c24",
                  border: "1px solid #2c3340",
                  borderRadius: 6,
                  fontSize: 12,
                }}
                formatter={(v: number) => [formatMetricValue(v), metric]}
              />
              <Area
                type="monotone"
                dataKey="value"
                stroke="#3b82f6"
                fill="#1d4ed8"
                fillOpacity={0.3}
                isAnimationActive={false}
              />
            </AreaChart>
          </ResponsiveContainer>
        </div>
      </div>
    </div>
  );
}
