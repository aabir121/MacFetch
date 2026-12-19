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
