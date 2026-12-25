import Foundation
import SwiftData
import Combine
import AppKit

struct TorrentFileSelectionRequest: Identifiable {
    let id = UUID()
    let recordID: UUID
    let fileName: String
    var files: [TorrentFileInfo]
}

@MainActor
final class DownloadManager: ObservableObject {
    @Published var records: [DownloadRecord] = []
    @Published var samples: [DownloadSample] = []
    @Published var totalSpeed: Double = 0
    @Published var speedSamples: [Double] = []
    @Published var connectionStats: [UUID: DownloadConnectionSnapshot] = [:]
    @Published private(set) var averageSpeeds: [UUID: Double] = [:]
    @Published private(set) var rateLimit: DownloadRateLimit
    @Published private(set) var maxConnections: Int
    /// Latest torrent status keyed by info hash.
    @Published private(set) var torrentStatuses: [String: TorrentStatus] = [:]
    /// Pending optional multi-file selection prompt.
    @Published var pendingTorrentFileSelection: TorrentFileSelectionRequest?
    var maxConcurrentDownloads = 3
    private let context: ModelContext
    private let engine = SegmentDownloader()
    private let torrentClient = TorrentClient.shared
    private var jobs: [UUID: Task<Void, Never>] = [:]
    private var torrentIDs: [String: Int] = [:]
    private var promptedTorrentIDs: Set<UUID> = []
    private var torrentEventsTask: Task<Void, Never>?
    private var lastBytes: [UUID: Int64] = [:]
    private var speedSums: [UUID: Double] = [:]
    private var speedCounts: [UUID: Int] = [:]
    private var lastTick = Date()
    private var lastProgressUpdate = Date.distantPast
    var activeCount: Int { jobs.count }

    init(context: ModelContext) {
        self.context = context
        let storedConnections = UserDefaults.standard.integer(forKey: DownloadPreferences.maxConnectionsKey)
        self.maxConnections = [1, 4, 8, 16, 32].contains(storedConnections) ? storedConnections : 8
        self.rateLimit = DownloadRateLimit(storedValue: UserDefaults.standard.double(forKey: DownloadPreferences.rateLimitKey))
        refresh(loadSamples: true)
        resumeRecoverable()
        Task { await tick() }
        Task { [weak self] in await self?.bootstrapTorrents() }
    }

    func setRateLimit(_ limit: DownloadRateLimit) {
        rateLimit = limit
        UserDefaults.standard.set(limit.storedValue, forKey: DownloadPreferences.rateLimitKey)
        pushTorrentConfig()
    }

    func setMaxConnections(_ connections: Int) {
        maxConnections = min(32, max(1, connections))
        UserDefaults.standard.set(maxConnections, forKey: DownloadPreferences.maxConnectionsKey)
    }

    func applyTorrentPreferencesChanged() {
        pushTorrentConfig()
    }

    private func pushTorrentConfig() {
        let config = currentTorrentConfig()
        Task { try? await TorrentClient.shared.updateConfig(config) }
    }

    private func currentTorrentConfig() -> TorrentConfig {
        TorrentConfig(
            downloadLimitBps: Int64(rateLimit.bytesPerSecond ?? 0),
            uploadLimitBps: Int64(DownloadPreferences.uploadRateLimitBps),
            dhtEnabled: DownloadPreferences.torrentDhtEnabled,
            listenPort: DownloadPreferences.torrentListenPort,
            seedStopPolicy: DownloadPreferences.seedStopPolicy,
            seedTargetRatio: DownloadPreferences.seedTargetRatio,
            defaultOutputDir: DownloadPreferences.downloadFolder
        )
    }

    func refresh(loadSamples: Bool = false) {
        let fetched = (try? context.fetch(FetchDescriptor<DownloadRecord>(sortBy: [SortDescriptor(\DownloadRecord.createdAt)]))) ?? []
        if loadSamples {
            let fetchedSamples = (try? context.fetch(FetchDescriptor<DownloadSample>(sortBy: [SortDescriptor(\DownloadSample.timestamp)]))) ?? []
            samples = fetchedSamples
            var sums: [UUID: Double] = [:]
            var counts: [UUID: Int] = [:]
            for sample in fetchedSamples where sample.speed > 0 {
                sums[sample.recordID, default: 0] += sample.speed
                counts[sample.recordID, default: 0] += 1
            }
            speedSums = sums
            speedCounts = counts
            averageSpeeds = sums.reduce(into: [:]) { result, entry in
                if let count = counts[entry.key], count > 0 {
                    result[entry.key] = entry.value / Double(count)
                }
            }
        }
        var repaired = false
        for record in fetched where record.kind == .http && record.state == .failed && isCompleteOnDisk(record) {
            record.state = .completed
            record.errorMessage = nil
            repaired = true
        }
        if repaired { save() }
        records = fetched
    }

    func add(url: URL, destinationFolder: URL, fileName: String? = nil) {
        let torrentNameHint = fileName?.lowercased().hasSuffix(".torrent") == true
        if isTorrentURL(url) || torrentNameHint {
            addTorrent(url: url, destinationFolder: destinationFolder, fileName: fileName)
            return
        }
        guard !records.contains(where: { $0.urlString == url.absoluteString && $0.state != .failed }) else { return }
        let resolvedFileName = fileName.flatMap { URL(fileURLWithPath: $0).lastPathComponent.nilIfEmpty } ?? url.lastPathComponent.nilIfEmpty ?? "download"
        let record = DownloadRecord(url: url, destination: destinationFolder.appendingPathComponent(resolvedFileName), fileName: resolvedFileName)
        context.insert(record); save(); refresh(); startQueued()
    }

    private func isTorrentURL(_ url: URL) -> Bool {
        if url.scheme?.lowercased() == "magnet" { return true }
        if url.isFileURL { return url.pathExtension.lowercased() == "torrent" }
        if let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme) {
            return url.pathExtension.lowercased() == "torrent"
        }
        return false
    }

    private func addTorrent(url: URL, destinationFolder: URL, fileName: String?) {
        let source = url.isFileURL ? url.path : url.absoluteString
        guard !records.contains(where: { $0.isTorrent && $0.urlString == source && $0.state != .failed }) else { return }
        let rawName = fileName.flatMap { URL(fileURLWithPath: $0).lastPathComponent.nilIfEmpty }
        let cleanedName = rawName.map { name -> String in
            if name.lowercased().hasSuffix(".torrent") {
                return URL(fileURLWithPath: name).deletingPathExtension().lastPathComponent.nilIfEmpty ?? "torrent"
            }
            return name
        }
        let resolvedName = cleanedName
            ?? magnetDisplayName(source)
            ?? (url.scheme?.lowercased() == "magnet" ? nil : url.deletingPathExtension().lastPathComponent.nilIfEmpty)
            ?? "torrent"
        try? FileManager.default.createDirectory(at: destinationFolder, withIntermediateDirectories: true)
        let record = DownloadRecord(url: url, destination: destinationFolder, fileName: resolvedName, kind: .torrent)
        record.urlString = source
        context.insert(record); save(); refresh()
        Task { [weak self] in await self?.startTorrent(record, paused: false) }
    }

    func start(_ record: DownloadRecord) {
        if record.isTorrent {
            resume([record])
            return
        }
        record.state = .queued; save(); startQueued()
    }

    func resume(_ records: [DownloadRecord]) {
        let resumable = records.filter { $0.state == .paused || $0.state == .queued }
        for record in resumable { record.state = .queued }
        save(); refresh()
        for record in resumable where record.isTorrent {
            if let torrentID = torrentID(for: record) {
                Task { [weak self] in
                    do { try await TorrentClient.shared.resume(torrentId: torrentID) }
                    catch {
                        record.state = .failed
                        record.errorMessage = error.localizedDescription
                        self?.save(); self?.refresh()
                    }
                }
            } else {
                Task { [weak self] in await self?.startTorrent(record, paused: false) }
            }
        }
        startQueued()
    }

    func pause(_ record: DownloadRecord) {
        if record.isTorrent {
            let torrentID = torrentID(for: record)
            record.state = .paused; save(); refresh()
            if let torrentID {
                Task { try? await TorrentClient.shared.pause(torrentId: torrentID) }
            }
            return
        }
        jobs[record.id]?.cancel(); jobs[record.id] = nil; connectionStats[record.id] = nil; record.state = .paused; save(); refresh(); startQueued()
    }

    func pause(_ records: [DownloadRecord]) {
        records.filter { $0.isTorrent ? $0.state.isActiveTorrentState : $0.state == .downloading }.forEach { pause($0) }
    }

    func cancel(_ record: DownloadRecord) {
        if record.isTorrent {
            let torrentID = torrentID(for: record)
            if let hash = record.infoHash {
                torrentIDs.removeValue(forKey: hash)
                torrentStatuses.removeValue(forKey: hash)
            }
            if pendingTorrentFileSelection?.recordID == record.id {
                pendingTorrentFileSelection = nil
            }
            record.state = .cancelled; save(); refresh()
            if let torrentID {
                Task { try? await TorrentClient.shared.remove(torrentId: torrentID, deleteFiles: false) }
            }
            return
        }
        jobs[record.id]?.cancel(); jobs[record.id] = nil; connectionStats[record.id] = nil; record.state = .cancelled; save(); refresh(); startQueued()
    }

    func cancel(_ records: [DownloadRecord]) {
        records.filter { $0.isTorrent ? ($0.state.isActiveTorrentState || $0.state == .paused) : ($0.state == .downloading || $0.state == .queued || $0.state == .paused) }.forEach { cancel($0) }
    }

    func retry(_ record: DownloadRecord) {
        if record.isTorrent {
            let oldTorrentID = torrentID(for: record)
            if let hash = record.infoHash {
                torrentIDs.removeValue(forKey: hash)
                torrentStatuses.removeValue(forKey: hash)
            }
            record.infoHash = nil
            record.state = .queued; record.errorMessage = nil; record.totalBytes = 0; record.downloadedBytes = 0; record.uploadedBytes = 0; record.startedAt = nil; record.completedAt = nil; record.peakSpeed = nil
            save(); refresh()
            Task { [weak self] in
                if let oldTorrentID {
                    try? await TorrentClient.shared.remove(torrentId: oldTorrentID, deleteFiles: false)
                }
                await self?.startTorrent(record, paused: false)
            }
            return
        }
        record.state = .queued; record.errorMessage = nil; record.totalBytes = 0; record.downloadedBytes = 0; record.startedAt = nil; record.completedAt = nil; record.peakSpeed = nil; save(); startQueued()
    }

    func remove(_ record: DownloadRecord, deleteFiles: Bool = false) {
        if record.isTorrent {
            let torrentID = torrentID(for: record)
            if let hash = record.infoHash {
                torrentIDs.removeValue(forKey: hash)
                torrentStatuses.removeValue(forKey: hash)
            }
            if pendingTorrentFileSelection?.recordID == record.id {
                pendingTorrentFileSelection = nil
            }
            context.delete(record); save(); refresh()
            if let torrentID {
                Task { try? await TorrentClient.shared.remove(torrentId: torrentID, deleteFiles: deleteFiles) }
            }
            return
        }
        jobs[record.id]?.cancel(); jobs[record.id] = nil
        if deleteFiles {
            try? FileManager.default.removeItem(at: record.destinationURL)
        }
        context.delete(record); save(); refresh(); startQueued()
    }

    func remove(_ records: [DownloadRecord], deleteFiles: Bool = false) {
        records.forEach { remove($0, deleteFiles: deleteFiles) }
    }

    func open(_ record: DownloadRecord) { NSWorkspace.shared.open(record.destinationURL) }
    func reveal(_ record: DownloadRecord) { NSWorkspace.shared.activateFileViewerSelecting([record.destinationURL]) }

    func torrentStatus(for record: DownloadRecord) -> TorrentStatus? {
        guard let hash = record.infoHash else { return nil }
        return torrentStatuses[hash]
    }

    func loadTorrentFiles(_ record: DownloadRecord) async throws -> [TorrentFileInfo] {
        guard let torrentID = torrentID(for: record) else {
            throw TorrentClient.EngineError(message: "Torrent metadata is not available yet")
        }
        return try await TorrentClient.shared.getFiles(torrentId: torrentID)
    }

    func setTorrentFiles(_ record: DownloadRecord, selectedIndices: [Int]) async throws {
        guard let torrentID = torrentID(for: record) else {
            throw TorrentClient.EngineError(message: "Torrent metadata is not available yet")
        }
        try await TorrentClient.shared.setFiles(torrentId: torrentID, selectedIndices: selectedIndices)
    }

    func applyTorrentFileSelection(recordID: UUID, selectedIndices: [Int]) async throws {
        guard let record = records.first(where: { $0.id == recordID }) else { return }
        try await setTorrentFiles(record, selectedIndices: selectedIndices)
        if pendingTorrentFileSelection?.recordID == recordID {
            pendingTorrentFileSelection = nil
        }
    }

    private func torrentID(for record: DownloadRecord) -> Int? {
        guard let hash = record.infoHash else { return nil }
        return torrentIDs[hash]
    }

    private func magnetDisplayName(_ magnet: String) -> String? {
        guard let components = URLComponents(string: magnet) else { return nil }
        return components.queryItems?.first(where: { $0.name == "dn" })?.value.flatMap { $0.nilIfEmpty }
    }

    private func bootstrapTorrents() async {
        let stream = await torrentClient.events()
        torrentEventsTask = Task { [weak self] in
            for await event in stream {
                guard let self else { break }
                await self.handleTorrentEvent(event)
            }
        }
        let config = currentTorrentConfig()
        do {
            try await torrentClient.start(config: config)
        } catch {
            print("fetch-torrentd unavailable: \(error.localizedDescription)")
            return
        }
        await restoreTorrents()
    }

    private func handleTorrentEvent(_ event: TorrentClientEvent) async {
        switch event {
        case .ready:
            break
        case .snapshot(let statuses):
            applyTorrentSnapshot(statuses)
        }
    }

    private func restoreTorrents() async {
        let recoverable = records.filter {
            $0.isTorrent && [.queued, .metadata, .verifying, .downloading, .paused, .seeding].contains($0.state)
        }
        for record in recoverable {
            await startTorrent(record, paused: record.state == .paused)
        }
    }

    private func startTorrent(_ record: DownloadRecord, paused: Bool) async {
        let outputDir = record.destinationPath
        do {
            let added: TorrentAdded
            if record.urlString.hasPrefix("magnet:") {
                added = try await torrentClient.addMagnet(uri: record.urlString, outputDir: outputDir, paused: paused)
            } else if record.urlString.hasPrefix("http://") || record.urlString.hasPrefix("https://") {
                guard let metadataURL = URL(string: record.urlString) else {
                    throw TorrentClient.EngineError(message: "Invalid torrent metadata URL")
                }
                let (data, response) = try await URLSession.shared.data(from: metadataURL)
                if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                    throw TorrentClient.EngineError(message: "Failed to download torrent metadata (HTTP \(http.statusCode))")
                }
                guard !data.isEmpty else {
                    throw TorrentClient.EngineError(message: "Downloaded torrent metadata is empty")
                }
                let cacheDir = FileManager.default.temporaryDirectory.appendingPathComponent("MacFetchTorrents", isDirectory: true)
                try FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)
                let metadataFile = cacheDir.appendingPathComponent("\(UUID().uuidString).torrent")
                try data.write(to: metadataFile, options: .atomic)
                defer { try? FileManager.default.removeItem(at: metadataFile) }
                added = try await torrentClient.addTorrentFile(path: metadataFile.path, outputDir: outputDir, paused: paused)
            } else {
                added = try await torrentClient.addTorrentFile(path: record.urlString, outputDir: outputDir, paused: paused)
            }
            record.infoHash = added.infoHash
            torrentIDs[added.infoHash] = added.torrentId
            if let name = added.name?.nilIfEmpty, record.fileName == "torrent" || record.fileName == added.infoHash {
                record.fileName = name
            }
            if paused {
                record.state = .paused
                try? await torrentClient.pause(torrentId: added.torrentId)
            } else if record.state == .queued {
                record.state = .downloading
                if record.startedAt == nil { record.startedAt = .now }
            }
            record.errorMessage = nil
            save(); refresh()
        } catch {
            if record.state != .paused && record.state != .cancelled {
                record.state = .failed
                record.errorMessage = error.localizedDescription
                save(); refresh()
            }
        }
    }

    private func applyTorrentSnapshot(_ statuses: [TorrentStatus]) {
        var didChange = false
        for status in statuses {
            torrentStatuses[status.infoHash] = status
            torrentIDs[status.infoHash] = status.torrentId
            guard let record = records.first(where: { $0.isTorrent && $0.infoHash == status.infoHash }) else {
                continue
            }
            let newState = DownloadState(torrentState: status.state)
            let resolvedName = status.name.isEmpty ? record.fileName : status.name
            let errorMessage: String? = newState == .failed
                ? (status.errorMessage ?? "Torrent failed")
                : status.errorMessage
            let changed = record.state != newState
                || record.totalBytes != status.totalBytes
                || record.downloadedBytes != status.downloadedBytes
                || record.uploadedBytes != status.uploadedBytes
                || record.fileName != resolvedName
                || record.errorMessage != errorMessage
                || (record.completedAt == nil && status.finished && (newState == .seeding || newState == .completed))
            if changed {
                record.state = newState
                record.totalBytes = status.totalBytes
                record.downloadedBytes = status.downloadedBytes
                record.uploadedBytes = status.uploadedBytes
                record.fileName = resolvedName
                record.errorMessage = errorMessage
                if record.startedAt == nil && (newState == .downloading || newState == .seeding) {
                    record.startedAt = .now
                }
                if status.finished && record.completedAt == nil && (newState == .seeding || newState == .completed) {
                    record.completedAt = .now
                }
                didChange = true
            }
            maybePromptTorrentFileSelection(record)
        }
        if didChange {
            save()
            refresh()
        }
    }

    private func maybePromptTorrentFileSelection(_ record: DownloadRecord) {
        guard DownloadPreferences.torrentAskFileSelection,
              record.isTorrent,
              !promptedTorrentIDs.contains(record.id),
              [.downloading, .verifying, .seeding, .completed, .paused].contains(record.state),
              let torrentID = torrentID(for: record) else { return }
        promptedTorrentIDs.insert(record.id)
        let recordID = record.id
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let files = try await TorrentClient.shared.getFiles(torrentId: torrentID)
                if files.count > 1 {
                    if self.pendingTorrentFileSelection != nil {
                        self.promptedTorrentIDs.remove(recordID)
                        return
                    }
                    if let current = self.records.first(where: { $0.id == recordID }) {
                        self.pendingTorrentFileSelection = TorrentFileSelectionRequest(
                            recordID: recordID,
                            fileName: current.fileName,
                            files: files
                        )
                    }
                }
            } catch {
                self.promptedTorrentIDs.remove(recordID)
            }
        }
    }

    @discardableResult
    func addYouTube(info: YouTubeVideoInfo, format: YouTubeFormatOption, destinationFolder: URL) -> DownloadRecord? {
        let baseName = info.title
            .replacingOccurrences(of: "/", with: "-")
            .replacingOccurrences(of: ":", with: "-")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let safeBase = baseName.isEmpty ? info.id : baseName
        let spec = format.spec(videoID: info.id, title: info.title, baseFileName: safeBase)
        let fileName = "\(safeBase).\(spec.fileExtension)"
        let destination = destinationFolder.appendingPathComponent(fileName)
        let record = DownloadRecord(url: info.webpageURL, destination: destination, fileName: destination.lastPathComponent, kind: .youtube, youtubeSpec: spec)
        context.insert(record)
        save()
        refresh()
        startQueued()
        return record
    }

    private func startQueued() {
        while jobs.count < maxConcurrentDownloads, let record = records.first(where: { ($0.kind == .http || $0.kind == .youtube) && $0.state == .queued && jobs[$0.id] == nil }) { run(record) }
    }

    private func run(_ record: DownloadRecord) {
        record.state = .downloading; record.startedAt = record.startedAt ?? .now; record.completedAt = nil; save(); refresh()
        if record.kind == .youtube, let spec = record.youtubeSpec {
            jobs[record.id] = Task { [weak self] in
                guard let self, let url = record.url else { return }
                do {
                    let savedURL = try await YouTubeService.shared.download(
                        pageURL: url,
                        destinationFolder: record.destinationURL.deletingLastPathComponent(),
                        spec: spec,
                        connections: self.maxConnections,
                        rateLimit: self.rateLimit.bytesPerSecond,
                        onProgress: { [weak self, weak record] downloaded, total in
                            Task { @MainActor in
                                guard let self, let record else { return }
                                if let total, total > 0 { record.totalBytes = total }
                                record.downloadedBytes = max(record.downloadedBytes, downloaded)
                                if Date().timeIntervalSince(self.lastProgressUpdate) > 0.25 {
                                    self.lastProgressUpdate = .now
                                    self.refresh()
                                }
                            }
                        }
                    )
                    record.destinationPath = savedURL.path
                    record.fileName = savedURL.lastPathComponent
                    if let attrs = try? FileManager.default.attributesOfItem(atPath: savedURL.path),
                       let size = (attrs[.size] as? NSNumber)?.int64Value {
                        record.totalBytes = size
                        record.downloadedBytes = size
                    }
                    record.state = .completed
                    record.errorMessage = nil
                    record.completedAt = .now
                } catch is CancellationError { return }
                catch {
                    record.state = .failed
                    record.errorMessage = error.localizedDescription
                    record.completedAt = .now
                }
                self.connectionStats[record.id] = nil
                self.save(); self.jobs[record.id] = nil; self.refresh(); self.startQueued()
            }
            return
        }
        jobs[record.id] = Task { [weak self] in
            guard let self, let url = record.url else { return }
            do {
                try await self.engine.download(url: url, destination: record.destinationURL, connections: self.maxConnections, rateLimit: self.rateLimit.bytesPerSecond, onStarted: { [weak self, weak record] size in await MainActor.run { guard let self, let record else { return }; record.totalBytes = size; self.save(); self.refresh() } }, onProgress: { [weak self] bytes in await MainActor.run { self?.record(record, bytes: bytes) } }, onConnections: { [weak self] snapshot in await MainActor.run { self?.connectionStats[record.id] = snapshot } })
                record.state = .completed; record.downloadedBytes = record.totalBytes; record.completedAt = .now
            } catch is CancellationError { return }
            catch {
                if self.isCompleteOnDisk(record) {
                    record.state = .completed
                    record.errorMessage = nil
                    record.completedAt = .now
                } else {
                    record.state = .failed
                    record.errorMessage = error.localizedDescription
                    record.completedAt = .now
                }
            }
            self.connectionStats[record.id] = nil
            self.save(); self.jobs[record.id] = nil; self.refresh(); self.startQueued()
        }
    }

    private func record(_ record: DownloadRecord, bytes: Int64) { record.downloadedBytes += bytes; if Date().timeIntervalSince(lastProgressUpdate) > 0.25 { lastProgressUpdate = .now; refresh() } }
    private func save() { try? context.save() }
    private func isCompleteOnDisk(_ record: DownloadRecord) -> Bool {
        guard record.totalBytes > 0, record.downloadedBytes >= record.totalBytes,
              let attributes = try? FileManager.default.attributesOfItem(atPath: record.destinationURL.path),
              let fileSize = attributes[.size] as? NSNumber else { return false }
        return fileSize.int64Value >= record.totalBytes
    }
    private func resumeRecoverable() { for record in records where record.state == .downloading { record.state = .queued }; startQueued() }
    private func tick() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(1))
            let now = Date()
            let elapsed = now.timeIntervalSince(lastTick)
            let hasActive = records.contains { $0.state == .downloading }
            if hasActive {
                let speedSum = elapsed > 0 ? Double(records.reduce(0) { $0 + max(0, $1.downloadedBytes - (lastBytes[$1.id] ?? $1.downloadedBytes)) }) / elapsed : 0
                totalSpeed = speedSum
                speedSamples.append(speedSum)
                if speedSamples.count > 30 { speedSamples.removeFirst() }
                for record in records {
                    let previous = lastBytes[record.id] ?? record.downloadedBytes
                    let delta = max(0, record.downloadedBytes - previous)
                    if record.state == .downloading {
                        let speed = elapsed > 0 ? Double(delta) / elapsed : 0
                        record.peakSpeed = max(record.peakSpeed ?? 0, speed)
                        let sample = DownloadSample(recordID: record.id, timestamp: now, downloadedBytes: record.downloadedBytes, speed: speed, state: record.state)
                        context.insert(sample)
                        samples.append(sample)
                        if speed > 0 {
                            speedSums[record.id, default: 0] += speed
                            speedCounts[record.id, default: 0] += 1
                            averageSpeeds[record.id] = speedSums[record.id, default: 0] / Double(speedCounts[record.id, default: 1])
                        }
                    }
                    lastBytes[record.id] = record.downloadedBytes
                }
                lastTick = now
                save()
                refresh()
            } else {
                if totalSpeed != 0 { totalSpeed = 0 }
                for record in records { lastBytes[record.id] = record.downloadedBytes }
                lastTick = now
            }
        }
    }
}
