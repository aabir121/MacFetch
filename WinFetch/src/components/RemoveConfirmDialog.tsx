import { DownloadRecord } from "../types";

interface RemoveConfirmDialogProps {
  records: DownloadRecord[];
  onCancel: () => void;
  onConfirm: (deleteFiles: boolean) => void;
}

export function RemoveConfirmDialog({
  records,
  onCancel,
  onConfirm,
}: RemoveConfirmDialogProps) {
  const single = records.length === 1 ? records[0] : null;
  return (
    <div className="modal-backdrop" onClick={onCancel}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>Remove download{records.length > 1 ? "s" : ""}?</h2>
        <p className="modal-sub">
          {single
            ? `Remove “${single.fileName}” from WinFetch?`
            : `Remove ${records.length} downloads from WinFetch?`}
        </p>
        <p className="modal-sub">
          Removing from the list keeps any files already downloaded on disk. Deleting files
          permanently removes the downloaded data.
        </p>
        <div className="modal-actions modal-actions-spread">
          <button type="button" className="btn" onClick={onCancel}>
            Cancel
          </button>
          <div className="toolbar-group">
            <button type="button" className="btn" onClick={() => onConfirm(false)}>
              Remove from list
            </button>
            <button
              type="button"
              className="btn btn-danger"
              onClick={() => onConfirm(true)}
            >
              Remove and delete files
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
