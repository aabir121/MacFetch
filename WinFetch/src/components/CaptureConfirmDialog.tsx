import { CapturePayload } from "../types";

interface CaptureConfirmDialogProps {
  capture: CapturePayload;
  onCancel: () => void;
  onConfirm: () => void;
}

export function CaptureConfirmDialog({
  capture,
  onCancel,
  onConfirm,
}: CaptureConfirmDialogProps) {
  return (
    <div className="modal-backdrop" onClick={onCancel}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>Download Captured from Chrome</h2>
        <p className="modal-sub">
          Start downloading this file with WinFetch?
        </p>
        <div className="capture-box">
          {capture.filename && (
            <div>
              <strong>Filename:</strong> {capture.filename}
            </div>
          )}
          <div className="mono-wrap">
            <strong>URL:</strong> {capture.url}
          </div>
        </div>
        <div className="modal-actions">
          <button className="btn" onClick={onCancel}>
            Ignore
          </button>
          <button className="btn btn-primary" onClick={onConfirm}>
            Download
          </button>
        </div>
      </div>
    </div>
  );
}
