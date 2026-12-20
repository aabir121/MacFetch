import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { DownloadPreferences, RATE_LIMIT_PRESETS } from "../types";

interface SettingsModalProps {
  preferences: DownloadPreferences;
  onClose: () => void;
  onSave: (next: DownloadPreferences) => Promise<void>;
}

const CONNECTION_OPTIONS = [1, 4, 8, 16, 32];

export function SettingsModal({
  preferences,
  onClose,
  onSave,
}: SettingsModalProps) {
  const [draft, setDraft] = useState<DownloadPreferences>(preferences);
  const [saving, setSaving] = useState(false);

  const pickFolder = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        defaultPath: draft.downloadLocationPath || undefined,
      });
      if (typeof selected === "string" && selected) {
        setDraft((d) => ({ ...d, downloadLocationPath: selected }));
      }
    } catch {
      // Ignore if canceled or unavailable outside Tauri.
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSave(draft);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>Settings</h2>

        <label className="field">
          <span>Download Folder</span>
          <div className="folder-row">
            <input
              type="text"
              value={draft.downloadLocationPath}
              onChange={(e) =>
                setDraft((d) => ({ ...d, downloadLocationPath: e.target.value }))
              }
            />
            <button type="button" className="btn" onClick={pickFolder}>
              Browse...
            </button>
          </div>
        </label>

        <label className="field">
          <span>Max Connections per Download</span>
          <select
            className="select"
            value={draft.maxConnections}
            onChange={(e) =>
              setDraft((d) => ({ ...d, maxConnections: Number(e.target.value) }))
            }
          >
            {CONNECTION_OPTIONS.map((n) => (
              <option key={n} value={n}>
                {n} {n === 1 ? "connection" : "connections"}
              </option>
            ))}
          </select>
        </label>

        <label className="field">
          <span>Transfer Rate Limit</span>
          <select
            className="select"
            value={draft.rateLimitBps}
            onChange={(e) =>
              setDraft((d) => ({ ...d, rateLimitBps: Number(e.target.value) }))
            }
          >
            {RATE_LIMIT_PRESETS.map((p) => (
              <option key={p.bps} value={p.bps}>
                {p.label}
              </option>
            ))}
          </select>
        </label>

        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={draft.askBeforeCapturedDownload}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                askBeforeCapturedDownload: e.target.checked,
              }))
            }
          />
          <span>Ask before downloading captured files from Chrome</span>
        </label>

        <div className="settings-section-title">BitTorrent</div>

        <label className="field">
          <span>Upload Rate Limit</span>
          <select
            className="select"
            value={draft.uploadRateLimitBps}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                uploadRateLimitBps: Number(e.target.value),
              }))
            }
          >
            {RATE_LIMIT_PRESETS.map((p) => (
              <option key={p.bps} value={p.bps}>
                {p.label}
              </option>
            ))}
          </select>
        </label>

        <label className="field">
          <span>Seeding Policy</span>
          <select
            className="select"
            value={draft.seedStopPolicy}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                seedStopPolicy: e.target.value as DownloadPreferences["seedStopPolicy"],
              }))
            }
          >
            <option value="stop_on_complete">Stop when download completes</option>
            <option value="ratio">Stop at target ratio</option>
            <option value="manual">Keep seeding until stopped manually</option>
          </select>
        </label>

        {draft.seedStopPolicy === "ratio" && (
          <label className="field">
            <span>Target Seed Ratio</span>
            <input
              type="number"
              min={0}
              step={0.1}
              value={draft.seedTargetRatio}
              onChange={(e) =>
                setDraft((d) => ({
                  ...d,
                  seedTargetRatio: Math.max(0, Number(e.target.value) || 0),
                }))
              }
            />
          </label>
        )}

        <label className="field">
          <span>Listen Port (0 = random)</span>
          <input
            type="number"
            min={0}
            max={65535}
            step={1}
            value={draft.torrentListenPort}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                torrentListenPort: Math.min(
                  65535,
                  Math.max(0, Math.round(Number(e.target.value) || 0))
                ),
              }))
            }
          />
        </label>

        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={draft.torrentDhtEnabled}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                torrentDhtEnabled: e.target.checked,
              }))
            }
          />
          <span>Enable DHT</span>
        </label>

        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={draft.torrentAskFileSelection}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                torrentAskFileSelection: e.target.checked,
              }))
            }
          />
          <span>Ask which files to download for multi-file torrents</span>
        </label>

        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={draft.torrentRegisterOsHandler}
            onChange={(e) =>
              setDraft((d) => ({
                ...d,
                torrentRegisterOsHandler: e.target.checked,
              }))
            }
          />
          <span>Register WinFetch for magnet links and .torrent files</span>
        </label>

        <div className="modal-actions">
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          <button
            className="btn btn-primary"
            onClick={handleSave}
            disabled={saving}
          >
            {saving ? "Saving..." : "Save"}
          </button>
        </div>
      </div>
    </div>
  );
}
