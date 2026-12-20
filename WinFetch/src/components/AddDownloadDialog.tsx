import { FormEvent, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";

interface AddDownloadDialogProps {
  onClose: () => void;
  onAdd: (url: string, fileName?: string) => Promise<void>;
}

export function AddDownloadDialog({ onClose, onAdd }: AddDownloadDialogProps) {
  const [url, setUrl] = useState("");
  const [fileName, setFileName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const pickTorrentFile = async () => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "BitTorrent", extensions: ["torrent"] }],
      });
      if (typeof selected === "string" && selected) {
        setUrl(selected);
      }
    } catch {
      // Ignore if canceled or unavailable outside Tauri.
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = url.trim();
    if (!trimmed) return;
    setSubmitting(true);
    setError(null);
    try {
      await onAdd(trimmed, fileName.trim() || undefined);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <form
        className="modal"
        onClick={(e) => e.stopPropagation()}
        onSubmit={handleSubmit}
      >
        <h2>Add Download</h2>
        <label className="field">
          <span>URL or .torrent file</span>
          <div className="folder-row">
            <input
              type="text"
              autoFocus
              required
              placeholder="https://example.com/archive.zip or magnet:?xt=..."
              value={url}
              onChange={(e) => setUrl(e.target.value)}
            />
            <button type="button" className="btn" onClick={pickTorrentFile}>
              Choose .torrent…
            </button>
          </div>
        </label>
        <label className="field">
          <span>Filename (optional)</span>
          <input
            type="text"
            placeholder="Leave blank to use URL filename"
            value={fileName}
            onChange={(e) => setFileName(e.target.value)}
          />
        </label>
        {error && <div className="modal-error">{error}</div>}
        <div className="modal-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={submitting}>
            {submitting ? "Adding..." : "Download"}
          </button>
        </div>
      </form>
    </div>
  );
}
