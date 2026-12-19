use crate::models::{DownloadConnectionSnapshot, SegmentSnapshot};
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs::{self, OpenOptions};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSegment {
    id: String,
    start: i64,
    end: i64,
    completed: i64,
    active: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct SegmentLedger {
    size: i64,
    segments: Vec<PersistedSegment>,
}

struct CoordinatorState {
    total_size: i64,
    max_connections: usize,
    ledger_path: PathBuf,
    segments: Vec<PersistedSegment>,
    target_connections: usize,
    active_count: usize,
    speed_samples: Vec<f64>,
}

impl CoordinatorState {
    fn new(size: i64, max_connections: usize, ledger_path: PathBuf) -> Self {
        let max_conn = max_connections.clamp(1, 32);
        let target_connections = max_conn.min(8);

        let segments = std::fs::read(&ledger_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<SegmentLedger>(&bytes).ok())
            .filter(|saved| saved.size == size && !saved.segments.is_empty())
            .map(|saved| {
                saved
                    .segments
                    .into_iter()
                    .map(|mut s| {
                        s.active = false;
                        s
                    })
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![PersistedSegment {
                    id: Uuid::new_v4().to_string(),
                    start: 0,
                    end: size - 1,
                    completed: 0,
                    active: false,
                }]
            });

        Self {
            total_size: size,
            max_connections: max_conn,
            ledger_path,
            segments,
            target_connections,
            active_count: 0,
            speed_samples: Vec::new(),
        }
    }

    fn remaining(&self, idx: usize) -> i64 {
        let s = &self.segments[idx];
        (s.end - s.start + 1 - s.completed).max(0)
    }

    fn largest_unfinished_index(&self) -> Option<usize> {
        self.segments
            .iter()
            .enumerate()
            .filter(|(i, s)| !s.active && self.remaining(*i) > 0)
            .max_by_key(|(i, _)| self.remaining(*i))
            .map(|(i, _)| i)
    }

    fn is_complete(&self) -> bool {
        self.segments
            .iter()
            .all(|s| s.completed >= s.end - s.start + 1)
    }

    fn snapshot(&self) -> DownloadConnectionSnapshot {
        let mut sorted = self.segments.clone();
        sorted.sort_by_key(|s| s.start);
        DownloadConnectionSnapshot {
            active_connections: self.active_count,
            target_connections: self.target_connections,
            segments: sorted
                .into_iter()
                .map(|s| SegmentSnapshot {
                    id: s.id,
                    start: s.start,
                    end: s.end,
                    completed: s.completed,
                    active: s.active,
                })
                .collect(),
        }
    }

    fn persist(&self) -> Result<(), String> {
        let ledger = SegmentLedger {
            size: self.total_size,
            segments: self.segments.clone(),
        };
        let bytes = serde_json::to_vec(&ledger).map_err(|e| e.to_string())?;
        let tmp = self.ledger_path.with_extension("tmp");
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.ledger_path).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn claim(&mut self) -> Result<Option<PersistedSegment>, String> {
        if self.active_count >= self.target_connections {
            return Ok(None);
        }
        let Some(idx) = self.largest_unfinished_index() else {
            return Ok(None);
        };
        let length = self.remaining(idx);
        let min_split = (256 * 1024_i64).max(self.total_size / (self.max_connections as i64 * 16));
        if length > min_split * 2 {
            let orig_end = self.segments[idx].end;
            let next_start = self.segments[idx].start + self.segments[idx].completed;
            let split_len = min_split.max(length / 2);
            let split_end = next_start + split_len - 1;
            self.segments[idx].end = split_end;
            self.segments.push(PersistedSegment {
                id: Uuid::new_v4().to_string(),
                start: split_end + 1,
                end: orig_end,
                completed: 0,
                active: false,
            });
        }

        let Some(claim_idx) = self.largest_unfinished_index() else {
            return Ok(None);
        };
        self.segments[claim_idx].active = true;
        self.active_count += 1;
        self.persist()?;
        Ok(Some(self.segments[claim_idx].clone()))
    }

    fn progress(&mut self, id: &str, completed: i64) -> Result<DownloadConnectionSnapshot, String> {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == id) {
            let max_len = seg.end - seg.start + 1;
            seg.completed = completed.clamp(0, max_len);
        }
        self.persist()?;
        Ok(self.snapshot())
    }

    fn observe(&mut self, speed: f64, throttled: bool) {
        if !speed.is_finite() || speed <= 0.0 {
            return;
        }
        self.speed_samples.push(speed);
        if self.speed_samples.len() > 8 {
            self.speed_samples.remove(0);
        }
        if throttled {
            self.target_connections = self.target_connections.saturating_sub(2).max(1);
        } else if self.speed_samples.len() >= 4 {
            let prev: f64 = self.speed_samples[self.speed_samples.len() - 4..self.speed_samples.len() - 1]
                .iter()
                .sum::<f64>()
                / 3.0;
            if speed < prev * 0.65 {
                self.target_connections = self.target_connections.saturating_sub(1).max(1);
            } else if speed >= prev * 0.95 && self.target_connections < self.max_connections {
                self.target_connections += 1;
            }
        }
    }

    fn finish(
        &mut self,
        id: &str,
        speed: f64,
        throttled: bool,
    ) -> Result<DownloadConnectionSnapshot, String> {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == id) {
            seg.completed = seg.end - seg.start + 1;
            seg.active = false;
        }
        self.active_count = self.active_count.saturating_sub(1);
        self.observe(speed, throttled);
        self.persist()?;
        Ok(self.snapshot())
    }

    fn release(&mut self, id: &str, throttled: bool) -> Result<DownloadConnectionSnapshot, String> {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == id) {
            seg.active = false;
        }
        self.active_count = self.active_count.saturating_sub(1);
        if throttled {
            self.observe(1.0, true);
        }
        self.persist()?;
        Ok(self.snapshot())
    }
}

pub struct RateLimiter {
    bytes_per_second: f64,
    next_available: Mutex<Instant>,
}

impl RateLimiter {
    pub fn new(bytes_per_second: f64) -> Self {
        Self {
            bytes_per_second: bytes_per_second.max(1.0),
            next_available: Mutex::new(Instant::now()),
        }
    }

    pub async fn acquire(&self, bytes: usize) {
        let dur = Duration::from_secs_f64(bytes as f64 / self.bytes_per_second);
        let wait_until = {
            let mut next = self.next_available.lock().await;
            let now = Instant::now();
            let start = if *next > now { *next } else { now };
            *next = start + dur;
            start
        };
        let now = Instant::now();
        if wait_until > now {
            tokio::time::sleep_until(wait_until).await;
        }
    }
}

pub struct ProbeInfo {
    pub size: i64,
    pub ranged: bool,
}

#[derive(Clone)]
pub struct SegmentDownloader {
    client: Client,
}

impl SegmentDownloader {
    pub fn new() -> Self {
        let client = Client::builder()
            .pool_max_idle_per_host(32)
            .connect_timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build reqwest client");
        Self { client }
    }

    pub async fn probe(&self, url: &str) -> Result<ProbeInfo, String> {
        let head_size = match self.client.head(url).send().await {
            Ok(resp) => resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(-1),
            Err(_) => -1,
        };

        let resp = self
            .client
            .get(url)
            .header(RANGE, "bytes=0-0")
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() && !resp.status().is_redirection() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }

        let status = resp.status();
        if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(total_str) = cr.rsplit('/').next() {
                if let Ok(total) = total_str.parse::<i64>() {
                    return Ok(ProbeInfo {
                        size: total,
                        ranged: status == StatusCode::PARTIAL_CONTENT,
                    });
                }
            }
        }

        let fallback_size = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(-1);

        Ok(ProbeInfo {
            size: if head_size > 0 { head_size } else { fallback_size },
            ranged: false,
        })
    }

    pub async fn download<FStarted, FProgress, FConn>(
        &self,
        url: &str,
        destination: &Path,
        connections: usize,
        rate_limit: Option<f64>,
        cancel: CancellationToken,
        on_started: FStarted,
        on_progress: FProgress,
        on_connections: FConn,
    ) -> Result<(), String>
    where
        FStarted: Fn(i64) + Send + Sync + 'static,
        FProgress: Fn(i64) + Send + Sync + 'static,
        FConn: Fn(DownloadConnectionSnapshot) + Send + Sync + 'static,
    {
        let info = self.probe(url).await?;
        on_started(info.size);

        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).await.map_err(|e| e.to_string())?;
        }

        let limiter = rate_limit.filter(|&v| v > 0.0).map(|v| Arc::new(RateLimiter::new(v)));

        if !info.ranged || info.size <= 0 || connections <= 1 {
            self.stream_single(url, destination, info.size, limiter, cancel, &on_progress)
                .await?;
            return Ok(());
        }

        let ledger_path = PathBuf::from(format!("{}.winfetch.json", destination.display()));
        let coordinator = Arc::new(Mutex::new(CoordinatorState::new(
            info.size,
            connections,
            ledger_path.clone(),
        )));

        // Pre-allocate destination file without truncating existing resumed data.
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .open(destination)
            .await
            .map_err(|e| e.to_string())?;
        file.set_len(info.size as u64)
            .await
            .map_err(|e| e.to_string())?;
        drop(file);

        {
            let guard = coordinator.lock().await;
            on_connections(guard.snapshot());
        }

        let on_progress = Arc::new(on_progress);
        let on_connections = Arc::new(on_connections);
        let worker_count = connections.clamp(1, 32);
        let mut set = JoinSet::new();

        for _ in 0..worker_count {
            let client = self.client.clone();
            let url = url.to_string();
            let dest = destination.to_path_buf();
            let coord = Arc::clone(&coordinator);
            let limiter = limiter.clone();
            let cancel = cancel.clone();
            let on_progress = Arc::clone(&on_progress);
            let on_connections = Arc::clone(&on_connections);

            set.spawn(async move {
                loop {
                    if cancel.is_cancelled() {
                        return Err("cancelled".to_string());
                    }

                    let segment = {
                        let mut guard = coord.lock().await;
                        match guard.claim()? {
                            Some(seg) => seg,
                            None => {
                                if guard.is_complete() {
                                    return Ok(());
                                }
                                drop(guard);
                                tokio::select! {
                                    _ = cancel.cancelled() => return Err("cancelled".to_string()),
                                    _ = tokio::time::sleep(Duration::from_millis(80)) => continue,
                                }
                            }
                        }
                    };

                    let remaining_start = segment.start + segment.completed;
                    let expected = segment.end - remaining_start + 1;
                    let started = Instant::now();

                    match stream_range(
                        &client,
                        &url,
                        &dest,
                        remaining_start,
                        segment.end,
                        expected,
                        segment.completed,
                        &segment.id,
                        &coord,
                        limiter.as_deref(),
                        &cancel,
                        &*on_progress,
                        &*on_connections,
                    )
                    .await
                    {
                        Ok(received) => {
                            let elapsed = started.elapsed().as_secs_f64().max(0.001);
                            let snap = {
                                let mut guard = coord.lock().await;
                                guard.finish(&segment.id, received as f64 / elapsed, false)?
                            };
                            on_connections(snap);
                        }
                        Err(StreamError::Cancelled) => {
                            let mut guard = coord.lock().await;
                            let _ = guard.release(&segment.id, false);
                            return Err("cancelled".to_string());
                        }
                        Err(StreamError::Throttled) => {
                            let snap = {
                                let mut guard = coord.lock().await;
                                guard.release(&segment.id, true)?
                            };
                            on_connections(snap);
                            tokio::select! {
                                _ = cancel.cancelled() => return Err("cancelled".to_string()),
                                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                            }
                        }
                        Err(StreamError::Fatal(msg)) => {
                            let mut guard = coord.lock().await;
                            let _ = guard.release(&segment.id, false);
                            return Err(msg);
                        }
                    }
                }
            });
        }

        while let Some(res) = set.join_next().await {
            match res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    set.abort_all();
                    return Err(e);
                }
                Err(e) => {
                    set.abort_all();
                    return Err(e.to_string());
                }
            }
        }

        let complete = coordinator.lock().await.is_complete();
        if !complete {
            return Err("download incomplete".to_string());
        }
        let _ = fs::remove_file(&ledger_path).await;
        Ok(())
    }

    async fn stream_single<FProgress>(
        &self,
        url: &str,
        destination: &Path,
        expected_bytes: i64,
        limiter: Option<Arc<RateLimiter>>,
        cancel: CancellationToken,
        on_progress: &FProgress,
    ) -> Result<i64, String>
    where
        FProgress: Fn(i64) + Send + Sync,
    {
        let mut resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(destination)
            .await
            .map_err(|e| e.to_string())?;

        let mut received: i64 = 0;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return Err("cancelled".to_string()),
                chunk_res = resp.chunk() => {
                    let chunk = chunk_res.map_err(|e| e.to_string())?;
                    let Some(bytes) = chunk else { break };
                    if let Some(ref lim) = limiter {
                        lim.acquire(bytes.len()).await;
                    }
                    file.write_all(&bytes).await.map_err(|e| e.to_string())?;
                    let len = bytes.len() as i64;
                    received += len;
                    on_progress(len);
                }
            }
        }

        file.flush().await.map_err(|e| e.to_string())?;
        if expected_bytes > 0 && received != expected_bytes {
            return Err(format!(
                "size mismatch: expected {expected_bytes} bytes, got {received}"
            ));
        }
        Ok(received)
    }
}

enum StreamError {
    Cancelled,
    Throttled,
    Fatal(String),
}

#[allow(clippy::too_many_arguments)]
async fn stream_range<FProgress, FConn>(
    client: &Client,
    url: &str,
    destination: &Path,
    start: i64,
    end: i64,
    expected_bytes: i64,
    initial_completed: i64,
    segment_id: &str,
    coordinator: &Arc<Mutex<CoordinatorState>>,
    limiter: Option<&RateLimiter>,
    cancel: &CancellationToken,
    on_progress: &FProgress,
    on_connections: &FConn,
) -> Result<i64, StreamError>
where
    FProgress: Fn(i64) + Send + Sync,
    FConn: Fn(DownloadConnectionSnapshot) + Send + Sync,
{
    let mut resp = tokio::select! {
        _ = cancel.cancelled() => return Err(StreamError::Cancelled),
        r = client.get(url).header(RANGE, format!("bytes={start}-{end}")).send() => {
            r.map_err(|e| {
                if e.is_timeout() || e.is_connect() {
                    StreamError::Throttled
                } else {
                    StreamError::Fatal(e.to_string())
                }
            })?
        }
    };

    let code = resp.status().as_u16();
    if matches!(code, 408 | 429 | 502 | 503 | 504) {
        return Err(StreamError::Throttled);
    }
    if resp.status() != StatusCode::PARTIAL_CONTENT {
        return Err(StreamError::Fatal(format!("Expected 206 Partial Content, got {code}")));
    }

    let mut file = OpenOptions::new()
        .write(true)
        .open(destination)
        .await
        .map_err(|e| StreamError::Fatal(e.to_string()))?;
    file.seek(std::io::SeekFrom::Start(start as u64))
        .await
        .map_err(|e| StreamError::Fatal(e.to_string()))?;

    let mut received: i64 = 0;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(StreamError::Cancelled),
            chunk_res = resp.chunk() => {
                let chunk = chunk_res.map_err(|e| StreamError::Fatal(e.to_string()))?;
                let Some(bytes) = chunk else { break };
                if let Some(lim) = limiter {
                    lim.acquire(bytes.len()).await;
                }
                file.write_all(&bytes).await.map_err(|e| StreamError::Fatal(e.to_string()))?;
                let len = bytes.len() as i64;
                received += len;
                on_progress(len);

                let snap = {
                    let mut guard = coordinator.lock().await;
                    guard.progress(segment_id, initial_completed + received)
                        .map_err(StreamError::Fatal)?
                };
                on_connections(snap);
            }
        }
    }

    file.flush()
        .await
        .map_err(|e| StreamError::Fatal(e.to_string()))?;

    if received != expected_bytes {
        return Err(StreamError::Fatal(format!(
            "segment size mismatch: expected {expected_bytes}, got {received}"
        )));
    }
    Ok(received)
}
