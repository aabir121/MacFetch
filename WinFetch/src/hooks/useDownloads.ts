import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openPath } from "@tauri-apps/plugin-opener";
import {
  CapturePayload,
  ConnectionsEvent,
  DownloadConnectionSnapshot,
  DownloadPreferences,
  DownloadRecord,
  DownloadSample,
  ProgressEvent,
  TorrentFileInfo,
  TorrentStatusEvent,
} from "../types";

export function useDownloads() {
  const [records, setRecords] = useState<DownloadRecord[]>([]);
  const [samples, setSamples] = useState<DownloadSample[]>([]);
  const [preferences, setPreferences] = useState<DownloadPreferences>({
    downloadLocationPath: "",
    rateLimitBps: 0,
    maxConnections: 8,
    askBeforeCapturedDownload: true,
    uploadRateLimitBps: 0,
    seedStopPolicy: "stop_on_complete",
    seedTargetRatio: 1.0,
    torrentListenPort: 0,
    torrentDhtEnabled: true,
    torrentAskFileSelection: true,
    torrentRegisterOsHandler: false,
  });
  const [speeds, setSpeeds] = useState<Record<string, number>>({});
  const [speedHistory, setSpeedHistory] = useState<Record<string, { t: number; speed: number }[]>>({});
  const [connections, setConnections] = useState<Record<string, DownloadConnectionSnapshot>>({});
  const [torrentStatuses, setTorrentStatuses] = useState<Record<string, TorrentStatusEvent>>({});
  const [pendingCapture, setPendingCapture] = useState<CapturePayload | null>(null);

  const refreshAll = useCallback(async () => {
    try {
      const [recs, samps, prefs] = await Promise.all([
        invoke<DownloadRecord[]>("list_downloads"),
        invoke<DownloadSample[]>("list_samples"),
        invoke<DownloadPreferences>("get_preferences"),
      ]);
      setRecords(recs);
      setSamples(samps);
      setPreferences(prefs);
    } catch {
      // Running in plain browser preview without Tauri backend.
    }
  }, []);

  useEffect(() => {
    refreshAll();

    const unsubs: Promise<() => void>[] = [];

    unsubs.push(
      listen<DownloadRecord>("download:updated", ({ payload }) => {
        setRecords((prev) => {
          const idx = prev.findIndex((r) => r.id === payload.id);
          if (idx === -1) return [...prev, payload];
          const next = [...prev];
          next[idx] = payload;
          return next;
        });
        if (payload.state !== "downloading") {
          setSpeeds((prev) => {
            const next = { ...prev };
            delete next[payload.id];
            return next;
          });
          setConnections((prev) => {
            const next = { ...prev };
            delete next[payload.id];
            return next;
          });
        }
      })
    );

    unsubs.push(
      listen<string[]>("download:removed", ({ payload }) => {
        const removed = new Set(payload);
        setRecords((prev) => prev.filter((r) => !removed.has(r.id)));
        setTorrentStatuses((prev) => {
          const next = { ...prev };
          for (const id of payload) delete next[id];
          return next;
        });
      })
    );

    unsubs.push(
      listen<TorrentStatusEvent>("torrent:status", ({ payload }) => {
        setTorrentStatuses((prev) => ({ ...prev, [payload.id]: payload }));
      })
    );

    unsubs.push(
      listen<ProgressEvent>("download:progress", ({ payload }) => {
        const now = Math.floor(Date.now() / 1000);
        setRecords((prev) =>
          prev.map((r) =>
            r.id === payload.id
              ? {
                  ...r,
                  downloadedBytes: payload.downloadedBytes,
                  totalBytes: payload.totalBytes || r.totalBytes,
                }
              : r
          )
        );
        setSpeeds((prev) => ({ ...prev, [payload.id]: payload.speed }));
        setSpeedHistory((prev) => {
          const list = prev[payload.id] ?? [];
          const next = [...list, { t: now, speed: payload.speed }].slice(-40);
          return { ...prev, [payload.id]: next };
        });
      })
    );

    unsubs.push(
      listen<ConnectionsEvent>("download:connections", ({ payload }) => {
        setConnections((prev) => ({ ...prev, [payload.id]: payload.snapshot }));
      })
    );

    unsubs.push(
      listen<CapturePayload>("capture:confirm", ({ payload }) => {
        setPendingCapture(payload);
      })
    );

    return () => {
      unsubs.forEach((p) => p.then((fn) => fn()));
    };
  }, [refreshAll]);

  const addDownload = useCallback(
    async (url: string, fileName?: string, destinationFolder?: string) => {
      return invoke<DownloadRecord>("add_download", {
        url,
        fileName: fileName || null,
        destinationFolder: destinationFolder || null,
      });
    },
    []
  );

  const addTorrentFile = useCallback(
    async (path: string, destinationFolder?: string) => {
      return invoke<DownloadRecord>("add_torrent_file", {
        path,
        destinationFolder: destinationFolder || null,
      });
    },
    []
  );

  const getTorrentFiles = useCallback(async (id: string) => {
    return invoke<TorrentFileInfo[]>("get_torrent_files", { id });
  }, []);

  const setTorrentFiles = useCallback(
    async (id: string, selectedIndices: number[]) => {
      await invoke("set_torrent_files", { id, selectedIndices });
    },
    []
  );

  const pauseDownloads = useCallback(async (ids: string[]) => {
    await invoke("pause_downloads", { ids });
  }, []);

  const resumeDownloads = useCallback(async (ids: string[]) => {
    await invoke("resume_downloads", { ids });
  }, []);

  const cancelDownloads = useCallback(async (ids: string[]) => {
    await invoke("cancel_downloads", { ids });
  }, []);

  const retryDownloads = useCallback(async (ids: string[]) => {
    await invoke("retry_downloads", { ids });
  }, []);

  const removeDownloads = useCallback(async (ids: string[], deleteFiles = false) => {
    await invoke("remove_downloads", { ids, deleteFiles });
  }, []);

  const updatePreferences = useCallback(async (next: DownloadPreferences) => {
    await invoke("update_preferences", { preferences: next });
    setPreferences(next);
  }, []);

  const openDownload = useCallback(async (path: string) => {
    await openPath(path);
  }, []);

  const revealDownload = useCallback(async (path: string) => {
    await invoke("reveal_download", { path });
  }, []);

  return {
    records,
    samples,
    preferences,
    speeds,
    speedHistory,
    connections,
    torrentStatuses,
    pendingCapture,
    setPendingCapture,
    refreshAll,
    addDownload,
    addTorrentFile,
    getTorrentFiles,
    setTorrentFiles,
    pauseDownloads,
    resumeDownloads,
    cancelDownloads,
    retryDownloads,
    removeDownloads,
    updatePreferences,
    openDownload,
    revealDownload,
  };
}
