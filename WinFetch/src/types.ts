export type DownloadState =
  | "queued"
  | "downloading"
  | "paused"
  | "completed"
  | "failed"
  | "cancelled";

export interface DownloadRecord {
  id: string;
  urlString: string;
  fileName: string;
  destinationPath: string;
  state: DownloadState;
  totalBytes: number;
  downloadedBytes: number;
  createdAt: number;
  startedAt: number | null;
  completedAt: number | null;
  peakSpeed: number | null;
  errorMessage: string | null;
}

export interface DownloadSample {
  id: string;
  recordId: string;
  timestamp: number;
  downloadedBytes: number;
  speed: number;
  state: DownloadState;
}

export interface DownloadPreferences {
  downloadLocationPath: string;
  rateLimitBps: number;
  maxConnections: number;
  askBeforeCapturedDownload: boolean;
}

export interface SegmentSnapshot {
  id: string;
  start: number;
  end: number;
  completed: number;
  active: boolean;
}

export interface DownloadConnectionSnapshot {
  activeConnections: number;
  targetConnections: number;
  segments: SegmentSnapshot[];
}

export interface ProgressEvent {
  id: string;
  downloadedBytes: number;
  totalBytes: number;
  speed: number;
}

export interface ConnectionsEvent {
  id: string;
  snapshot: DownloadConnectionSnapshot;
}

export interface CapturePayload {
  url: string;
  filename: string | null;
}

export const RATE_LIMIT_PRESETS: { label: string; bps: number }[] = [
  { label: "Unlimited", bps: 0 },
  { label: "500 KB/s", bps: 500_000 },
  { label: "750 KB/s", bps: 750_000 },
  { label: "1 MB/s", bps: 1_000_000 },
  { label: "2 MB/s", bps: 2_000_000 },
  { label: "5 MB/s", bps: 5_000_000 },
];

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "—";
  return `${formatBytes(bps)}/s`;
}

export function formatDuration(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return "—";
  const s = Math.floor(seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) return `${h}h ${m}m ${rem}s`;
  if (m > 0) return `${m}m ${rem}s`;
  return `${rem}s`;
}

export function getFileType(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  if (dot <= 0 || dot === fileName.length - 1) return "Other";
  return fileName.slice(dot + 1).toUpperCase();
}
