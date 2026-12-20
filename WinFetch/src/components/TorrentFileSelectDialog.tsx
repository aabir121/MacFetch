import { useMemo, useState } from "react";
import { DownloadRecord, TorrentFileInfo, formatBytes } from "../types";

interface TorrentFileSelectDialogProps {
  record: DownloadRecord;
  files: TorrentFileInfo[];
  onClose: () => void;
  onSave: (selectedIndices: number[]) => Promise<void>;
}

export function TorrentFileSelectDialog({
  record,
  files,
  onClose,
  onSave,
}: TorrentFileSelectDialogProps) {
  const [selected, setSelected] = useState<Set<number>>(
    () => new Set(files.filter((f) => f.selected).map((f) => f.index))
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const selectedSize = useMemo(
    () =>
      files.reduce(
        (sum, f) => sum + (selected.has(f.index) ? f.sizeBytes : 0),
        0
      ),
    [files, selected]
  );
  const totalSize = useMemo(
    () => files.reduce((sum, f) => sum + f.sizeBytes, 0),
    [files]
  );

  const toggle = (index: number) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  };

  const selectAll = () => setSelected(new Set(files.map((f) => f.index)));
  const selectNone = () => setSelected(new Set());

  const handleSave = async () => {
    if (selected.size === 0) return;
    setSaving(true);
    setError(null);
    try {
      const indices = files
        .filter((f) => selected.has(f.index))
        .map((f) => f.index);
      await onSave(indices);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={() => !saving && onClose()}>
      <div className="modal modal-wide" onClick={(e) => e.stopPropagation()}>
        <h2>Select files</h2>
        <p className="modal-sub">
          Choose which files to download for <strong>{record.fileName}</strong>.
        </p>

        <div className="torrent-file-toolbar">
          <span>
            {selected.size} of {files.length} selected · {formatBytes(selectedSize)} of{" "}
            {formatBytes(totalSize)}
          </span>
          <div className="toolbar-group">
            <button type="button" className="btn" onClick={selectAll}>
              All
            </button>
            <button type="button" className="btn" onClick={selectNone}>
              None
            </button>
          </div>
        </div>

        <div className="torrent-file-list">
          {files.map((file) => (
            <label key={file.index} className="torrent-file-row">
              <input
                type="checkbox"
                checked={selected.has(file.index)}
                onChange={() => toggle(file.index)}
              />
              <span className="torrent-file-path" title={file.path}>
                {file.path}
              </span>
              <span className="torrent-file-size">{formatBytes(file.sizeBytes)}</span>
            </label>
          ))}
          {files.length === 0 && (
            <div className="placeholder-view">No file metadata available yet.</div>
          )}
        </div>

        {selected.size === 0 && (
          <div className="modal-error">Select at least one file to download.</div>
        )}
        {error && <div className="modal-error">{error}</div>}

        <div className="modal-actions">
          <button type="button" className="btn" onClick={onClose} disabled={saving}>
            Cancel
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={handleSave}
            disabled={saving || selected.size === 0}
          >
            {saving ? "Saving..." : "Download Selected"}
          </button>
        </div>
      </div>
    </div>
  );
}
