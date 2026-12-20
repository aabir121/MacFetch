import Foundation

struct TorrentAdded: Decodable, Sendable {
    let torrentId: Int
    let infoHash: String
    let name: String?
}

struct TorrentStatus: Decodable, Sendable {
    let torrentId: Int
    let infoHash: String
    let name: String
    let state: String
    let outputDir: String
    let totalBytes: Int64
    let downloadedBytes: Int64
    let uploadedBytes: Int64
    let downloadSpeed: Double?
    let uploadSpeed: Double?
    let seeders: Int?
    let leechers: Int?
    let peers: Int?
    let ratio: Double?
    let finished: Bool
    let errorMessage: String?
}

struct TorrentFileInfo: Decodable, Sendable, Identifiable {
    let index: Int
    let path: String
    let sizeBytes: Int64
    let downloadedBytes: Int64
    let selected: Bool

    var id: Int { index }
}

struct TorrentConfig: Sendable {
    var downloadLimitBps: Int64 = 0
    var uploadLimitBps: Int64 = 0
    var dhtEnabled: Bool = true
    var listenPort: Int = 0
    var seedStopPolicy: String = "stop_on_complete"
    var seedTargetRatio: Double = 1.0
    var defaultOutputDir: URL
}

enum TorrentClientEvent: Sendable {
    case ready(version: String)
    case snapshot([TorrentStatus])
}

private struct TorrentSnapshotPayload: Decodable {
    let torrents: [TorrentStatus]
}

/// Owns the bundled `fetch-torrentd` sidecar and speaks line-delimited JSON-RPC over stdio.
actor TorrentClient {
    static let shared = TorrentClient()

    struct EngineError: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    private final class ProcessBox: @unchecked Sendable {
        private let lock = NSLock()
        private var process: Process?
        private var stdin: FileHandle?

        func store(process: Process, stdin: FileHandle) {
            lock.lock()
            self.process = process
            self.stdin = stdin
            lock.unlock()
        }

        func clear() {
            lock.lock()
            process = nil
            stdin = nil
            lock.unlock()
        }

        /// Best-effort synchronous cleanup from `applicationWillTerminate`.
        func terminateImmediately() {
            lock.lock()
            let runningProcess = process
            let input = stdin
            process = nil
            stdin = nil
            lock.unlock()

            if let input {
                let line = Data("{\"id\":\"shutdown\",\"method\":\"shutdown\"}\n".utf8)
                try? input.write(contentsOf: line)
                try? input.close()
            }
            DispatchQueue.global().asyncAfter(deadline: .now() + 0.75) {
                if let runningProcess, runningProcess.isRunning {
                    runningProcess.terminate()
                }
            }
        }
    }

    private nonisolated let processBox = ProcessBox()
    private var process: Process?
    private var stdinHandle: FileHandle?
    private var stdoutHandle: FileHandle?
    private var stderrHandle: FileHandle?
    private var stdoutBuffer = Data()
    private var pending: [String: CheckedContinuation<Data, Error>] = [:]
    private var eventContinuations: [UUID: AsyncStream<TorrentClientEvent>.Continuation] = [:]
    private var nextId = 0
    private var isRunning = false
    private(set) var latestSnapshot: [TorrentStatus] = []

    func events() -> AsyncStream<TorrentClientEvent> {
        let (stream, continuation) = AsyncStream<TorrentClientEvent>.makeStream()
        let id = UUID()
        eventContinuations[id] = continuation
        continuation.onTermination = { [weak self] _ in
            Task { await self?.removeContinuation(id) }
        }
        return stream
    }

    private func removeContinuation(_ id: UUID) {
        eventContinuations.removeValue(forKey: id)
    }

    func start(config: TorrentConfig) throws {
        guard process == nil else { return }
        let executable = try Self.resolveBinary()
        let stateDir = Self.stateDirectory()
        try FileManager.default.createDirectory(at: stateDir, withIntermediateDirectories: true)
        if !config.defaultOutputDir.path.isEmpty {
            try? FileManager.default.createDirectory(at: config.defaultOutputDir, withIntermediateDirectories: true)
        }

        var arguments = [
            "--state-dir", stateDir.path,
            "--output-dir", config.defaultOutputDir.path,
        ]
        if !config.dhtEnabled { arguments.append("--no-dht") }
        if config.listenPort > 0 { arguments += ["--listen-port", String(config.listenPort)] }

        let process = Process()
        process.executableURL = executable
        process.arguments = arguments

        let stdinPipe = Pipe()
        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardInput = stdinPipe
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        try process.run()
        self.process = process
        stdinHandle = stdinPipe.fileHandleForWriting
        stdoutHandle = stdoutPipe.fileHandleForReading
        stderrHandle = stderrPipe.fileHandleForReading
        stdoutBuffer.removeAll(keepingCapacity: true)
        isRunning = true
        processBox.store(process: process, stdin: stdinPipe.fileHandleForWriting)

        stdoutPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                Task { await self?.handleEOF() }
                return
            }
            Task { await self?.consume(data) }
        }
        stderrPipe.fileHandleForReading.readabilityHandler = { handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            if let text = String(data: data, encoding: .utf8), !text.isEmpty {
                fputs("fetch-torrentd: \(text)", stderr)
            }
        }
        process.terminationHandler = { [weak self] _ in
            Task { await self?.handleEOF() }
        }
    }

    func isEngineRunning() -> Bool { isRunning }

    private func consume(_ data: Data) {
        stdoutBuffer.append(data)
        while let newline = stdoutBuffer.firstIndex(of: 0x0A) {
            let line = stdoutBuffer.subdata(in: stdoutBuffer.startIndex..<newline)
            stdoutBuffer.removeSubrange(stdoutBuffer.startIndex...newline)
            handleLine(line)
        }
    }

    private func handleLine(_ data: Data) {
        guard !data.isEmpty,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let kind = object["kind"] as? String else { return }

        switch kind {
        case "response":
            guard let id = object["id"] as? String,
                  let continuation = pending.removeValue(forKey: id) else { return }
            let ok = object["ok"] as? Bool ?? false
            if ok {
                let result = object["result"] ?? NSNull()
                if let resultData = try? JSONSerialization.data(withJSONObject: result, options: [.fragmentsAllowed]) {
                    continuation.resume(returning: resultData)
                } else {
                    continuation.resume(throwing: EngineError(message: "Invalid torrent engine response"))
                }
            } else {
                let message = object["error"] as? String ?? "Torrent engine error"
                continuation.resume(throwing: EngineError(message: message))
            }
        case "event":
            guard let event = object["event"] as? String else { return }
            if event == "ready" {
                let version = (object["payload"] as? [String: Any])?["version"] as? String ?? ""
                yield(.ready(version: version))
            } else if event == "torrents_snapshot", let payload = object["payload"] {
                guard let payloadData = try? JSONSerialization.data(withJSONObject: payload),
                      let decoded = try? JSONDecoder().decode(TorrentSnapshotPayload.self, from: payloadData) else { return }
                latestSnapshot = decoded.torrents
                yield(.snapshot(decoded.torrents))
            }
        default:
            break
        }
    }

    private func yield(_ event: TorrentClientEvent) {
        for continuation in eventContinuations.values {
            continuation.yield(event)
        }
    }

    private func handleEOF() {
        guard isRunning else { return }
        isRunning = false
        stdoutHandle?.readabilityHandler = nil
        stderrHandle?.readabilityHandler = nil
        try? stdinHandle?.close()
        stdinHandle = nil
        stdoutHandle = nil
        stderrHandle = nil
        process = nil
        processBox.clear()

        let error = EngineError(message: "Torrent engine stopped")
        let continuations = pending.values
        pending.removeAll()
        for continuation in continuations {
            continuation.resume(throwing: error)
        }
    }

    private func send(method: String, params: [String: Any]? = nil) async throws -> Data {
        guard isRunning, let stdin = stdinHandle else {
            throw EngineError(message: "Torrent engine is not running")
        }
        nextId += 1
        let id = String(nextId)
        var payload: [String: Any] = ["id": id, "method": method]
        if let params { payload["params"] = params }
        var data = try JSONSerialization.data(withJSONObject: payload)
        data.append(0x0A)

        return try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Data, Error>) in
            pending[id] = continuation
            do {
                try stdin.write(contentsOf: data)
            } catch {
                pending.removeValue(forKey: id)
                continuation.resume(throwing: error)
            }
        }
    }

    private func request<T: Decodable>(_ type: T.Type, method: String, params: [String: Any]? = nil) async throws -> T {
        let data = try await send(method: method, params: params)
        return try JSONDecoder().decode(T.self, from: data)
    }

    func ping() async throws -> Bool {
        struct Pong: Decodable { let pong: Bool }
        let pong = try await request(Pong.self, method: "ping")
        return pong.pong
    }

    func addMagnet(uri: String, outputDir: String, paused: Bool) async throws -> TorrentAdded {
        try await request(
            TorrentAdded.self,
            method: "add_magnet",
            params: ["uri": uri, "output_dir": outputDir, "paused": paused]
        )
    }

    func addTorrentFile(path: String, outputDir: String, selectedFiles: [Int]? = nil, paused: Bool) async throws -> TorrentAdded {
        var params: [String: Any] = ["path": path, "output_dir": outputDir, "paused": paused]
        if let selectedFiles { params["selected_files"] = selectedFiles }
        return try await request(TorrentAdded.self, method: "add_torrent_file", params: params)
    }

    func listTorrents() async throws -> [TorrentStatus] {
        try await request([TorrentStatus].self, method: "list_torrents")
    }

    func getFiles(torrentId: Int) async throws -> [TorrentFileInfo] {
        try await request(
            [TorrentFileInfo].self,
            method: "get_files",
            params: ["torrent_id": torrentId]
        )
    }

    func setFiles(torrentId: Int, selectedIndices: [Int]) async throws {
        _ = try await send(
            method: "set_files",
            params: ["torrent_id": torrentId, "selected_indices": selectedIndices]
        )
    }

    func pause(torrentId: Int) async throws {
        _ = try await send(method: "pause", params: ["torrent_id": torrentId])
    }

    func resume(torrentId: Int) async throws {
        _ = try await send(method: "resume", params: ["torrent_id": torrentId])
    }

    func remove(torrentId: Int, deleteFiles: Bool = false) async throws {
        _ = try await send(
            method: "remove",
            params: ["torrent_id": torrentId, "delete_files": deleteFiles]
        )
    }

    func updateConfig(_ config: TorrentConfig) async throws {
        let policy: String
        switch config.seedStopPolicy {
        case "ratio", "manual": policy = config.seedStopPolicy
        default: policy = "stop_on_complete"
        }
        _ = try await send(
            method: "update_config",
            params: [
                "download_limit_bps": config.downloadLimitBps,
                "upload_limit_bps": config.uploadLimitBps,
                "dht_enabled": config.dhtEnabled,
                "listen_port": config.listenPort,
                "seed_stop_policy": policy,
                "seed_target_ratio": max(0, config.seedTargetRatio),
            ]
        )
    }

    func shutdown() async {
        if isRunning {
            _ = try? await send(method: "shutdown")
        }
        closeAndTerminate()
    }

    private func closeAndTerminate() {
        isRunning = false
        stdoutHandle?.readabilityHandler = nil
        stderrHandle?.readabilityHandler = nil
        try? stdinHandle?.close()
        stdinHandle = nil
        stdoutHandle = nil
        stderrHandle = nil
        if let process = process {
            if process.isRunning { process.terminate() }
            self.process = nil
        }
        processBox.clear()
        let error = EngineError(message: "Torrent engine shut down")
        let continuations = pending.values
        pending.removeAll()
        for continuation in continuations {
            continuation.resume(throwing: error)
        }
    }

    /// Called synchronously from `applicationWillTerminate` so no orphaned sidecar survives.
    nonisolated func terminateImmediately() {
        processBox.terminateImmediately()
    }

    static func stateDirectory() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base
            .appendingPathComponent("MacFetch", isDirectory: true)
            .appendingPathComponent("torrents", isDirectory: true)
    }

    static func resolveBinary() throws -> URL {
        let name = "fetch-torrentd"
        let fileManager = FileManager.default

        if let bundled = Bundle.main.url(forResource: name, withExtension: nil) {
            return bundled
        }
        let bundleResource = Bundle.main.bundleURL
            .appendingPathComponent("Contents", isDirectory: true)
            .appendingPathComponent("Resources", isDirectory: true)
            .appendingPathComponent(name)
        if fileManager.isExecutableFile(atPath: bundleResource.path) {
            return bundleResource
        }

        // Development fallback: build output of the shared TorrentEngine crate.
        let repoRoot = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let candidates = [
            repoRoot.appendingPathComponent("TorrentEngine/target/release/\(name)"),
            repoRoot.appendingPathComponent("TorrentEngine/target/debug/\(name)"),
            URL(fileURLWithPath: fileManager.currentDirectoryPath).appendingPathComponent("TorrentEngine/target/release/\(name)"),
        ]
        for candidate in candidates where fileManager.isExecutableFile(atPath: candidate.path) {
            return candidate
        }

        throw EngineError(
            message: "fetch-torrentd helper is missing. Bundle it in MacFetch.app/Contents/Resources or build TorrentEngine."
        )
    }
}
