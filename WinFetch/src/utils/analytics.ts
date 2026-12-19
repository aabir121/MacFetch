import { DownloadRecord, DownloadSample, getFileType } from "../types";

export type AnalyticsMetric = "downloads" | "data" | "speed";
export type AnalyticsBreakdown = "fileType" | "sourceDomain";

export type AnalyticsRange =
  | { kind: "today" }
  | { kind: "days"; count: number }
  | { kind: "custom"; start: Date; end: Date };

export interface AnalyticsPoint {
  ts: number;
  value: number;
  label: string;
}

export interface AnalyticsSummary {
  completedCount: number;
  startedCount: number;
  totalBytes: number;
  averageSpeed: number | null;
  peakSpeed: number | null;
  lowSpeed: number | null;
  successRate: number | null;
  averageDuration: number | null;
  mostActiveDate: number | null;
}

export interface AnalyticsDelta {
  absolute: number;
  percentage: number | null;
}

export interface AnalyticsBreakdownValue {
  label: string;
  value: number;
}

export interface AnalyticsWorkspaceFilter {
  range: AnalyticsRange;
  fileTypes: string[];
  statuses: string[];
  domains: string[];
  breakdown: AnalyticsBreakdown;
}

export interface AnalyticsWorkspaceSnapshot {
  records: DownloadRecord[];
  summary: AnalyticsSummary;
  previousSummary: AnalyticsSummary;
  deltas: Record<string, AnalyticsDelta>;
  breakdown: AnalyticsBreakdownValue[];
  csv: string;
}

function startOfDaySec(d: Date): number {
  const copy = new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0);
  return Math.floor(copy.getTime() / 1000);
}

function addDaysSec(dayStartSec: number, days: number): number {
  const d = new Date(dayStartSec * 1000);
  d.setDate(d.getDate() + days);
  return Math.floor(d.getTime() / 1000);
}

export function makeBounds(range: AnalyticsRange): { start: number; endExclusive: number } {
  const todayStart = startOfDaySec(new Date());
  if (range.kind === "today") {
    return { start: todayStart, endExclusive: addDaysSec(todayStart, 1) };
  }
  if (range.kind === "days") {
    const count = Math.max(1, range.count);
    return {
      start: addDaysSec(todayStart, -(count - 1)),
      endExclusive: addDaysSec(todayStart, 1),
    };
  }
  const s = startOfDaySec(range.start);
  const e = startOfDaySec(range.end);
  const minS = Math.min(s, e);
  const maxE = Math.max(s, e);
  return { start: minS, endExclusive: addDaysSec(maxE, 1) };
}

function previousRange(range: AnalyticsRange): AnalyticsRange {
  const { start, endExclusive } = makeBounds(range);
  const spanDays = Math.max(1, Math.round((endExclusive - start) / 86_400));
  const prevEnd = new Date((start - 86_400) * 1000);
  const prevStart = new Date((start - spanDays * 86_400) * 1000);
  return { kind: "custom", start: prevStart, end: prevEnd };
}

function recordDateSec(r: DownloadRecord): number {
  return r.completedAt ?? r.startedAt ?? r.createdAt;
}

function observedBytes(r: DownloadRecord): number {
  return r.state === "completed"
    ? Math.max(r.downloadedBytes, r.totalBytes)
    : Math.max(0, r.downloadedBytes);
}

export function sourceDomain(r: DownloadRecord): string {
  try {
    const u = new URL(r.urlString);
    return u.hostname ? u.hostname.toLowerCase() : "Local file";
  } catch {
    return "Local file";
  }
}

export function summarize(
  records: DownloadRecord[],
  samples: DownloadSample[],
  range: AnalyticsRange
): AnalyticsSummary {
  const { start, endExclusive } = makeBounds(range);

  const matching = records.filter((r) => {
    const d = recordDateSec(r);
    return start <= d && d < endExclusive;
  });

  const startedRecords = records.filter((r) => {
    if (r.startedAt == null && r.state !== "completed" && r.state !== "failed") return false;
    const d = r.startedAt ?? r.createdAt;
    return start <= d && d < endExclusive;
  });

  const startedCount = startedRecords.length;
  const completedCount = matching.filter((r) => r.state === "completed").length;
  const totalBytes = matching.reduce((acc, r) => acc + observedBytes(r), 0);

  const inRangeSamples = samples.filter(
    (s) => start <= s.timestamp && s.timestamp < endExclusive
  );
  const activeSpeeds = inRangeSamples.filter((s) => s.speed > 0).map((s) => s.speed);

  const byRecord = new Map<string, DownloadSample[]>();
  for (const s of inRangeSamples) {
    const arr = byRecord.get(s.recordId) ?? [];
    arr.push(s);
    byRecord.set(s.recordId, arr);
  }

  let obsBytes = 0;
  let obsTime = 0;
  for (const list of byRecord.values()) {
    list.sort((a, b) => a.timestamp - b.timestamp);
    for (let i = 1; i < list.length; i++) {
      const prev = list[i - 1];
      const cur = list[i];
      if (prev.speed <= 0 || cur.speed <= 0) continue;
      const dt = cur.timestamp - prev.timestamp;
      if (dt <= 0 || dt > 2.5) continue;
      const db = cur.downloadedBytes - prev.downloadedBytes;
      if (db < 0) continue;
      obsBytes += db;
      obsTime += dt;
    }
  }

  const durations: number[] = [];
  for (const r of matching) {
    if (r.startedAt != null && r.completedAt != null) {
      durations.push(Math.max(0, r.completedAt - r.startedAt));
    }
  }

  const dailyCounts = new Map<number, number>();
  for (const r of matching) {
    const day = startOfDaySec(new Date(recordDateSec(r) * 1000));
    dailyCounts.set(day, (dailyCounts.get(day) ?? 0) + 1);
  }
  let mostActiveDate: number | null = null;
  let maxDayCount = 0;
  for (const [day, count] of dailyCounts.entries()) {
    if (count > maxDayCount) {
      maxDayCount = count;
      mostActiveDate = day;
    }
  }

  const completedStarted = startedRecords.filter((r) => r.state === "completed").length;

  return {
    completedCount,
    startedCount,
    totalBytes,
    averageSpeed: obsTime > 0 ? obsBytes / obsTime : null,
    peakSpeed: activeSpeeds.length > 0 ? Math.max(...activeSpeeds) : null,
    lowSpeed: activeSpeeds.length > 0 ? Math.min(...activeSpeeds) : null,
    successRate: startedCount > 0 ? completedStarted / startedCount : null,
    averageDuration:
      durations.length > 0
        ? durations.reduce((a, b) => a + b, 0) / durations.length
        : null,
    mostActiveDate,
  };
}

export function buildPoints(
  records: DownloadRecord[],
  samples: DownloadSample[],
  range: AnalyticsRange,
  metric: AnalyticsMetric
): AnalyticsPoint[] {
  const { start, endExclusive } = makeBounds(range);
  const span = endExclusive - start;
  const stepSec = span <= 2 * 86_400 ? 3600 : span <= 45 * 86_400 ? 86_400 : 7 * 86_400;

  const out: AnalyticsPoint[] = [];
  for (let bucket = start; bucket < endExclusive; bucket += stepSec) {
    const next = Math.min(bucket + stepSec, endExclusive);
    const labelDate = new Date(bucket * 1000);
    const label =
      stepSec === 3600
        ? labelDate.toLocaleTimeString([], { hour: "numeric" })
        : labelDate.toLocaleDateString([], { month: "short", day: "numeric" });

    const inBucket = records.filter((r) => {
      const d = recordDateSec(r);
      return start <= d && d < endExclusive && bucket <= d && d < next;
    });

    if (metric === "downloads") {
      out.push({ ts: bucket, value: inBucket.length, label });
    } else if (metric === "data") {
      const bytes = inBucket.reduce((acc, r) => acc + observedBytes(r), 0);
      out.push({ ts: bucket, value: bytes, label });
    } else {
      const vals = samples
        .filter((s) => bucket <= s.timestamp && s.timestamp < next && s.speed > 0)
        .map((s) => s.speed);
      if (vals.length > 0) {
        out.push({
          ts: bucket,
          value: vals.reduce((a, b) => a + b, 0) / vals.length,
          label,
        });
      }
    }
  }
  return out;
}

function delta(cur: number, prev: number): AnalyticsDelta {
  const abs = cur - prev;
  return {
    absolute: abs,
    percentage: prev > 0 ? abs / prev : null,
  };
}

function escapeCsv(val: string): string {
  if (/[",\n\r]/.test(val)) {
    return `"${val.replace(/"/g, '""')}"`;
  }
  return val;
}

export function buildWorkspaceSnapshot(
  records: DownloadRecord[],
  samples: DownloadSample[],
  filter: AnalyticsWorkspaceFilter
): AnalyticsWorkspaceSnapshot {
  const bounds = makeBounds(filter.range);
  const matches = (r: DownloadRecord, b: { start: number; endExclusive: number }) => {
    const d = recordDateSec(r);
    if (d < b.start || d >= b.endExclusive) return false;
    if (filter.fileTypes.length > 0 && !filter.fileTypes.includes(getFileType(r.fileName))) {
      return false;
    }
    if (filter.domains.length > 0 && !filter.domains.includes(sourceDomain(r))) {
      return false;
    }
    if (filter.statuses.length > 0 && !filter.statuses.includes(r.state)) {
      return false;
    }
    return true;
  };

  const filtered = records.filter((r) => matches(r, bounds));
  const filteredIds = new Set(filtered.map((r) => r.id));
  const summary = summarize(
    filtered,
    samples.filter((s) => filteredIds.has(s.recordId)),
    filter.range
  );

  const prior = previousRange(filter.range);
  const priorBounds = makeBounds(prior);
  const prevRecords = records.filter((r) => matches(r, priorBounds));
  const prevIds = new Set(prevRecords.map((r) => r.id));
  const previousSummary = summarize(
    prevRecords,
    samples.filter((s) => prevIds.has(s.recordId)),
    prior
  );

  const deltas: Record<string, AnalyticsDelta> = {
    downloads: delta(summary.completedCount, previousSummary.completedCount),
    data: delta(summary.totalBytes, previousSummary.totalBytes),
  };

  const breakdownMap = new Map<string, number>();
  for (const r of filtered) {
    const key =
      filter.breakdown === "fileType" ? getFileType(r.fileName) : sourceDomain(r);
    breakdownMap.set(key, (breakdownMap.get(key) ?? 0) + observedBytes(r));
  }
  const breakdown = Array.from(breakdownMap.entries())
    .map(([label, value]) => ({ label, value }))
    .sort((a, b) => b.value - a.value)
    .slice(0, 8);

  const header = "id,fileName,state,totalBytes,downloadedBytes,createdAt,domain,url";
  const rows = filtered.map((r) =>
    [
      r.id,
      r.fileName,
      r.state,
      String(r.totalBytes),
      String(r.downloadedBytes),
      new Date(r.createdAt * 1000).toISOString(),
      sourceDomain(r),
      r.urlString,
    ]
      .map(escapeCsv)
      .join(",")
  );
  const csv = [header, ...rows].join("\n");

  return {
    records: filtered,
    summary,
    previousSummary,
    deltas,
    breakdown,
    csv,
  };
}
