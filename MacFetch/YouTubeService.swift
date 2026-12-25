import Foundation
import Darwin

enum YouTubeMediaKind: String, Codable, Sendable {
    case video
    case audio
}

/// Everything needed to start a YouTube download, persisted alongside the
/// normal download record so retries and resumes keep the same format choice.
struct YouTubeDownloadSpec: Codable, Hashable, Sendable {
    let videoID: String
    let title: String
    let formatID: String
    let formatLabel: String
    let selector: String
    let fileExtension: String
    let audioFormat: String?
    let mergeOutputFormat: String?
    let estimatedBytes: Int64?
    let baseFileName: String
}

struct YouTubeFormatOption: Identifiable, Hashable, Sendable {
    let id: String
    let kind: YouTubeMediaKind
    let title: String
    let subtitle: String
    let estimatedBytes: Int64?
    let formatSelector: String
    let fileExtension: String
    let audioFormat: String?
    let mergeOutputFormat: String?
    let requiresMuxing: Bool

    func spec(videoID: String, title: String, baseFileName: String) -> YouTubeDownloadSpec {
        YouTubeDownloadSpec(
            videoID: videoID,
            title: title,
            formatID: id,
            formatLabel: self.title,
            selector: formatSelector,
            fileExtension: fileExtension,
            audioFormat: audioFormat,
            mergeOutputFormat: mergeOutputFormat,
            estimatedBytes: estimatedBytes,
            baseFileName: baseFileName
        )
    }
}

struct YouTubeVideoInfo: Identifiable, Sendable {
    let id: String
    let webpageURL: URL
    let title: String
    let channel: String?
    let duration: Double?
    let thumbnailURL: URL?
    let formats: [YouTubeFormatOption]
    let notice: String?

    var videoFormats: [YouTubeFormatOption] { formats.filter { $0.kind == .video } }
    var audioFormats: [YouTubeFormatOption] { formats.filter { $0.kind == .audio } }
    var defaultFormat: YouTubeFormatOption? { videoFormats.first ?? audioFormats.first }
}

enum YouTubeError: LocalizedError {
    case invalidURL(String)
    case toolUnavailable
    case toolInstallFailed(String)
    case analysisFailed(String)
    case notDownloadable(String)
    case downloadFailed(String)

    var alertTitle: String {
        switch self {
        case .invalidURL: return "Invalid YouTube link"
        case .toolUnavailable, .toolInstallFailed: return "YouTube support unavailable"
        case .analysisFailed: return "Unable to read this video"
        case .notDownloadable: return "This video can't be downloaded"
        case .downloadFailed: return "YouTube download failed"
        }
    }

    var errorDescription: String? {
        switch self {
        case .invalidURL(let message), .analysisFailed(let message),
             .notDownloadable(let message), .downloadFailed(let message),
             .toolInstallFailed(let message):
            return message
        case .toolUnavailable:
            return "MacFetch uses yt-dlp to read and download YouTube videos, but it isn't installed. Install YouTube support and try again."
        }
    }
}

enum YouTubeURLParser {
    static func isYouTubeURL(_ url: URL) -> Bool {
        guard let host = url.host?.lowercased() else { return false }
        return host == "youtu.be"
            || host == "youtube.com"
            || host.hasSuffix(".youtube.com")
            || host == "youtube-nocookie.com"
            || host.hasSuffix(".youtube-nocookie.com")
    }

    static func videoID(from url: URL) -> String? {
        guard isYouTubeURL(url) else { return nil }
        let host = url.host?.lowercased() ?? ""
        let components = URLComponents(url: url, resolvingAgainstBaseURL: false)

        if host == "youtu.be" {
            return firstPathComponent(of: url.path)
        }

        if host.hasSuffix("youtube-nocookie.com") {
            let pieces = url.path.split(separator: "/").map(String.init)
            if pieces.count >= 2, pieces[0] == "embed" { return clean(pieces[1]) }
            return nil
        }

        if host == "youtube.com" || host.hasSuffix(".youtube.com") {
            let pieces = url.path.split(separator: "/").map(String.init)
            if pieces.first == "watch" {
                return clean(components?.queryItems?.first(where: { $0.name == "v" })?.value)
            }
            if pieces.count >= 2, ["shorts", "live", "embed", "v"].contains(pieces[0]) {
                return clean(pieces[1])
            }
        }

        return nil
    }

    private static func firstPathComponent(of path: String) -> String? {
        clean(path.split(separator: "/").first.map(String.init))
    }

    private static func clean(_ value: String?) -> String? {
        guard let value = value?.trimmingCharacters(in: .whitespacesAndNewlines),
              !value.isEmpty,
              value.rangeOfCharacter(from: CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))) != nil else {
            return nil
        }
        return value
    }
}

struct YouTubeToolchain: Sendable {
    let toolURL: URL
    let ffmpegURL: URL?

    var supportsMuxing: Bool { ffmpegURL != nil }
}

final class YouTubeService: @unchecked Sendable {
    static let shared = YouTubeService()

    private let lock = NSLock()
    private var cachedToolchain: YouTubeToolchain?
    private var installTask: Task<YouTubeToolchain, Error>?

    var isToolAvailable: Bool {
        (try? toolchain()) != nil
    }

    /// Locates yt-dlp and ffmpeg. GUI apps receive a very small PATH, so the
    /// common Homebrew locations are checked explicitly.
    func toolchain() throws -> YouTubeToolchain {
        lock.lock()
        let cached = cachedToolchain
        lock.unlock()

        if let cached, FileManager.default.isExecutableFile(atPath: cached.toolURL.path) {
            return cached
        }

        let located = try Self.locateToolchain()
        lock.lock()
        cachedToolchain = located
        lock.unlock()
        return located
    }

    func installTool() async throws -> YouTubeToolchain {
        lock.lock()
        if let installTask {
            lock.unlock()
            return try await installTask.value
        }
        let task = Task<YouTubeToolchain, Error> { [weak self] in
            guard let self else {
                throw YouTubeError.toolInstallFailed("The YouTube installer stopped unexpectedly.")
            }
            return try await self.performInstall()
        }
        installTask = task
        lock.unlock()

        defer {
            lock.lock()
            installTask = nil
            lock.unlock()
        }
        return try await task.value
    }

    private func performInstall() async throws -> YouTubeToolchain {
        guard let downloadURL = URL(string: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos") else {
            throw YouTubeError.toolInstallFailed("The yt-dlp download URL is invalid.")
        }

        var request = URLRequest(url: downloadURL)
        request.timeoutInterval = 300
        request.setValue("MacFetch", forHTTPHeaderField: "User-Agent")

        let temporaryURL: URL
        let response: URLResponse
        do {
            (temporaryURL, response) = try await URLSession.shared.download(for: request)
        } catch {
            throw YouTubeError.toolInstallFailed("The download failed. Check your internet connection and try again. You can also install yt-dlp with Homebrew: brew install yt-dlp")
        }

        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw YouTubeError.toolInstallFailed("GitHub returned an unexpected response while downloading yt-dlp.")
        }

        let folder = try Self.supportFolder().appendingPathComponent("bin", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let destination = folder.appendingPathComponent("yt-dlp")

        do {
            try? FileManager.default.removeItem(at: destination)
            try FileManager.default.moveItem(at: temporaryURL, to: destination)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: destination.path)
            Self.removeQuarantine(at: destination)
        } catch {
            throw YouTubeError.toolInstallFailed("yt-dlp was downloaded but could not be installed: \(error.localizedDescription)")
        }

        let located = try Self.locateToolchain()
        lock.lock()
        cachedToolchain = located
        lock.unlock()
        return located
    }

    private static func supportFolder() throws -> URL {
        guard let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else {
            throw YouTubeError.toolInstallFailed("MacFetch could not find its Application Support folder.")
        }
        return base.appendingPathComponent("MacFetch", isDirectory: true)
    }

    private static func locateToolchain() throws -> YouTubeToolchain {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let toolCandidates = [
            Bundle.main.resourceURL?.appendingPathComponent("yt-dlp"),
            Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("yt-dlp"),
            try? supportFolder().appendingPathComponent("bin/yt-dlp"),
            URL(fileURLWithPath: "/opt/homebrew/bin/yt-dlp"),
            URL(fileURLWithPath: "/usr/local/bin/yt-dlp"),
            URL(fileURLWithPath: "\(home)/.local/bin/yt-dlp"),
            URL(fileURLWithPath: "\(home)/bin/yt-dlp")
        ].compactMap { $0 }

        guard let toolURL = firstExecutable(in: toolCandidates) else {
            throw YouTubeError.toolUnavailable
        }

        let ffmpegCandidates = [
            try? supportFolder().appendingPathComponent("bin/ffmpeg"),
            URL(fileURLWithPath: "/opt/homebrew/bin/ffmpeg"),
            URL(fileURLWithPath: "/usr/local/bin/ffmpeg"),
            URL(fileURLWithPath: "/usr/bin/ffmpeg"),
            URL(fileURLWithPath: "\(home)/.local/bin/ffmpeg"),
            URL(fileURLWithPath: "\(home)/bin/ffmpeg")
        ].compactMap { $0 }

        return YouTubeToolchain(toolURL: toolURL, ffmpegURL: firstExecutable(in: ffmpegCandidates))
    }

    private static func firstExecutable(in candidates: [URL]) -> URL? {
        candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    private static func removeQuarantine(at url: URL) {
        url.path.withCString { path in
            _ = removexattr(path, "com.apple.quarantine", 0)
        }
    }
}

// MARK: - Process plumbing

private struct ProcessResult: Sendable {
    let status: Int32
    let stdout: String
    let stderr: String
}

private final class OutputCollector: @unchecked Sendable {
    private let lock = NSLock()
    private var stdout = Data()
    private var stderr = Data()
    private let onStdoutLine: (@Sendable (String) -> Void)?
    private let onStderrLine: (@Sendable (String) -> Void)?

    init(
        onStdoutLine: (@Sendable (String) -> Void)?,
        onStderrLine: (@Sendable (String) -> Void)?
    ) {
        self.onStdoutLine = onStdoutLine
        self.onStderrLine = onStderrLine
    }

    func consume(_ handle: FileHandle, isStdout: Bool) {
        var pending = Data()
        let callback = isStdout ? onStdoutLine : onStderrLine

        while true {
            let chunk: Data
            do {
                guard let read = try handle.read(upToCount: 64 * 1024), !read.isEmpty else { break }
                chunk = read
            } catch {
                break
            }

            lock.lock()
            if isStdout { stdout.append(chunk) } else { stderr.append(chunk) }
            lock.unlock()

            pending.append(chunk)
            while let newline = pending.firstIndex(of: 0x0A) {
                let lineData = pending[..<newline]
                pending.removeSubrange(pending.startIndex...newline)
                let line = String(decoding: lineData, as: UTF8.self)
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                if !line.isEmpty { callback?(line) }
            }
        }

        if !pending.isEmpty {
            let line = String(decoding: pending, as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if !line.isEmpty { callback?(line) }
        }
    }

    func result(status: Int32) -> ProcessResult {
        lock.lock()
        defer { lock.unlock() }
        return ProcessResult(
            status: status,
            stdout: String(decoding: stdout, as: UTF8.self),
            stderr: String(decoding: stderr, as: UTF8.self)
        )
    }
}

private enum ProcessRunner {
    static func run(
        executable: URL,
        arguments: [String],
        environment: [String: String],
        onStdoutLine: (@Sendable (String) -> Void)? = nil,
        onStderrLine: (@Sendable (String) -> Void)? = nil
    ) async throws -> ProcessResult {
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.environment = environment

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        try process.run()
        try? stdoutPipe.fileHandleForWriting.close()
        try? stderrPipe.fileHandleForWriting.close()

        let collector = OutputCollector(onStdoutLine: onStdoutLine, onStderrLine: onStderrLine)
        let readers = DispatchGroup()

        readers.enter()
        DispatchQueue.global(qos: .utility).async {
            collector.consume(stdoutPipe.fileHandleForReading, isStdout: true)
            readers.leave()
        }
        readers.enter()
        DispatchQueue.global(qos: .utility).async {
            collector.consume(stderrPipe.fileHandleForReading, isStdout: false)
            readers.leave()
        }

        let status: Int32 = await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                DispatchQueue.global(qos: .utility).async {
                    process.waitUntilExit()
                    readers.wait()
                    continuation.resume(returning: process.terminationStatus)
                }
            }
        } onCancel: {
            if process.isRunning { process.interrupt() }
            DispatchQueue.global().asyncAfter(deadline: .now() + 2) {
                if process.isRunning { process.terminate() }
            }
        }

        if Task.isCancelled {
            throw CancellationError()
        }
        return collector.result(status: status)
    }
}

// MARK: - YouTube analysis and download

extension YouTubeService {
    func fetchInfo(for url: URL) async throws -> YouTubeVideoInfo {
        guard let videoID = YouTubeURLParser.videoID(from: url) else {
            throw YouTubeError.invalidURL("This YouTube link doesn't point to a single video. Use a watch, Shorts, live, or youtu.be link.")
        }

        let tool = try toolchain()
        let result = try await ProcessRunner.run(
            executable: tool.toolURL,
            arguments: [
                "--dump-single-json",
                "--no-playlist",
                "--no-warnings",
                "--socket-timeout", "30",
                url.absoluteString
            ],
            environment: Self.processEnvironment(for: tool)
        )

        guard result.status == 0 else {
            throw Self.mapError(output: result.stdout + "\n" + result.stderr, download: false)
        }
        return try Self.parseInfo(
            data: Data(result.stdout.utf8),
            requestedURL: url,
            videoID: videoID,
            tool: tool
        )
    }

    func download(
        pageURL: URL,
        destinationFolder: URL,
        spec: YouTubeDownloadSpec,
        connections: Int,
        rateLimit: Double?,
        onProgress: @escaping @Sendable (Int64, Int64?) -> Void
    ) async throws -> URL {
        let tool = try toolchain()
        let folder = destinationFolder
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)

        let escapedBase = spec.baseFileName.replacingOccurrences(of: "%", with: "%%")
        let outputTemplate = folder.appendingPathComponent("\(escapedBase).%(ext)s").path
        let printFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("macfetch-ytdlp-\(UUID().uuidString).txt")

        var arguments = [
            "--no-playlist",
            "--newline",
            "--no-quiet",
            "--no-simulate",
            "--socket-timeout", "30",
            "--retries", "10",
            "--concurrent-fragments", "\(min(16, max(1, connections)))",
            "--progress-template",
            "download:MACFETCH %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(info.format_id)s",
            "--print-to-file", "after_move:filepath", printFile.path,
            "-o", outputTemplate,
            "-f", spec.selector
        ]

        if let merge = spec.mergeOutputFormat {
            arguments.insert(contentsOf: ["--merge-output-format", merge], at: 0)
        }
        if let audioFormat = spec.audioFormat {
            let quality = audioFormat == "mp3" ? "320K" : "0"
            arguments.insert(contentsOf: ["-x", "--audio-format", audioFormat, "--audio-quality", quality], at: 0)
        }
        if let ffmpeg = tool.ffmpegURL {
            arguments.insert(contentsOf: ["--ffmpeg-location", ffmpeg.path], at: 0)
        }
        if let rateLimit, rateLimit > 0 {
            arguments.insert(contentsOf: ["--limit-rate", String(format: "%.0f", rateLimit)], at: 0)
        }
        arguments.append(pageURL.absoluteString)

        let progressLock = NSLock()
        var completedFormatBytes: Int64 = 0
        var currentFormatID: String?
        var previousFormatDownloaded: Int64 = 0

        let result = try await ProcessRunner.run(
            executable: tool.toolURL,
            arguments: arguments,
            environment: Self.processEnvironment(for: tool),
            onStdoutLine: { line in
                guard line.hasPrefix("MACFETCH ") else { return }
                let parts = line.split(separator: " ", omittingEmptySubsequences: true)
                guard parts.count >= 4, let downloaded = Int64(parts[1]) else { return }
                let reportedTotal = Int64(parts[2]) ?? Int64(parts[3])
                let formatID = parts.count >= 5 ? String(parts[4]) : nil

                progressLock.lock()
                if let formatID, formatID != currentFormatID {
                    if currentFormatID != nil {
                        completedFormatBytes += previousFormatDownloaded
                    }
                    currentFormatID = formatID
                }
                previousFormatDownloaded = downloaded
                let overall = completedFormatBytes + downloaded
                progressLock.unlock()

                // Converted audio (MP3) is measured against the source stream.
                // Scale it to the output estimate so the progress bar reaches
                // 100% as the source finishes downloading.
                var reportedProgress = overall
                if let audioFormat = spec.audioFormat, audioFormat != "m4a",
                   let reportedTotal, reportedTotal > 0,
                   let expected = spec.estimatedBytes, expected > 0 {
                    reportedProgress = Int64(Double(downloaded) / Double(reportedTotal) * Double(expected))
                }

                let estimatedTotal = spec.estimatedBytes ?? reportedTotal.map { completedFormatBytes + $0 }
                onProgress(reportedProgress, estimatedTotal)
            }
        )

        defer { try? FileManager.default.removeItem(at: printFile) }

        guard !Task.isCancelled else { throw CancellationError() }
        guard result.status == 0 else {
            throw Self.mapError(output: result.stdout + "\n" + result.stderr, download: true)
        }

        if let path = Self.readPrintedPath(from: printFile), FileManager.default.fileExists(atPath: path) {
            return URL(fileURLWithPath: path)
        }
        if let found = Self.findOutput(folder: folder, base: spec.baseFileName, expectedExtension: spec.fileExtension) {
            return found
        }

        throw YouTubeError.downloadFailed("The download finished, but MacFetch couldn't find the saved file in \(folder.path).")
    }

    private static func readPrintedPath(from file: URL) -> String? {
        guard let contents = try? String(contentsOf: file, encoding: .utf8) else { return nil }
        return contents
            .split(separator: "\n")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .last { !$0.isEmpty }
    }

    private static func findOutput(folder: URL, base: String, expectedExtension: String) -> URL? {
        guard let contents = try? FileManager.default.contentsOfDirectory(
            at: folder,
            includingPropertiesForKeys: [.contentModificationDateKey, .fileSizeKey],
            options: [.skipsHiddenFiles]
        ) else { return nil }

        let matches = contents.filter { candidate in
            let name = candidate.lastPathComponent
            guard name.hasPrefix(base + ".") else { return false }
            let ext = candidate.pathExtension.lowercased()
            guard !["part", "ytdl", "temp"].contains(ext) else { return false }
            if !expectedExtension.isEmpty, ext != expectedExtension.lowercased() { return false }
            let size = (try? candidate.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            return size > 0
        }

        return matches.max { lhs, rhs in
            let left = (try? lhs.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let right = (try? rhs.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return left < right
        }
    }

    static func processEnvironment(for tool: YouTubeToolchain) -> [String: String] {
        var environment = ProcessInfo.processInfo.environment
        var paths: [String] = [
            tool.toolURL.deletingLastPathComponent().path,
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin"
        ]
        if let ffmpeg = tool.ffmpegURL?.deletingLastPathComponent().path { paths.append(ffmpeg) }
        if let existing = environment["PATH"] { paths.append(existing) }

        var seen = Set<String>()
        environment["PATH"] = paths
            .filter { !$0.isEmpty && seen.insert($0).inserted }
            .joined(separator: ":")
        environment["PYTHONIOENCODING"] = "utf-8"
        environment["LC_ALL"] = "en_US.UTF-8"
        return environment
    }

    // MARK: Info parsing

    private struct RawFormat {
        let id: String
        let ext: String
        let vcodec: String
        let acodec: String
        let width: Int?
        let height: Int?
        let fps: Double?
        let tbr: Double?
        let abr: Double?
        let filesize: Int64?
        let hasDRM: Bool
        let note: String

        var isVideoOnly: Bool { !vcodec.isEmpty && vcodec != "none" && (acodec.isEmpty || acodec == "none") }
        var isAudioOnly: Bool { !acodec.isEmpty && acodec != "none" && (vcodec.isEmpty || vcodec == "none") }
        var isProgressive: Bool {
            !vcodec.isEmpty && vcodec != "none" && !acodec.isEmpty && acodec != "none"
        }
    }

    private static func parseInfo(
        data: Data,
        requestedURL: URL,
        videoID: String,
        tool: YouTubeToolchain
    ) throws -> YouTubeVideoInfo {
        guard var object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            throw YouTubeError.analysisFailed("YouTube returned an unexpected response. Try again in a moment.")
        }

        if object["_type"] as? String == "playlist",
           let entries = object["entries"] as? [[String: Any]],
           let first = entries.first(where: { ($0["_type"] as? String) != "url" }) {
            object = first
        }

        if let availability = (object["availability"] as? String)?.lowercased() {
            switch availability {
            case "private":
                throw YouTubeError.notDownloadable("This video is private. Only its owner can download it.")
            case "premium_only", "subscriber_only":
                throw YouTubeError.notDownloadable("This video is available only to channel members.")
            case "needs_auth":
                throw YouTubeError.notDownloadable("This video requires a signed-in YouTube account, which MacFetch doesn't support.")
            case "unavailable":
                throw YouTubeError.notDownloadable("YouTube says this video is unavailable. It may have been removed or blocked in your region.")
            default:
                break
            }
        }

        if (object["is_live"] as? Bool) == true {
            throw YouTubeError.notDownloadable("This stream is live. MacFetch can download it after the stream ends.")
        }
        if let liveStatus = object["live_status"] as? String, liveStatus == "is_upcoming" {
            throw YouTubeError.notDownloadable("This video hasn't premiered yet. Try again after it starts.")
        }

        let title = ((object["title"] as? String) ?? "YouTube video")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let channel = (object["channel"] as? String) ?? (object["uploader"] as? String)
        let duration = (object["duration"] as? NSNumber)?.doubleValue
        let thumbnailURL = (object["thumbnail"] as? String).flatMap(URL.init(string:))
        let ageLimit = (object["age_limit"] as? NSNumber)?.intValue ?? 0

        guard let rawFormats = object["formats"] as? [[String: Any]], !rawFormats.isEmpty else {
            if ageLimit > 0 {
                throw YouTubeError.notDownloadable("This video is age-restricted and YouTube didn't provide downloadable formats.")
            }
            throw YouTubeError.notDownloadable("YouTube didn't return any downloadable formats. The video may be region-restricted, age-restricted, or no longer available.")
        }

        let formats = rawFormats.compactMap(parseRawFormat)
        let usable = formats.filter { !$0.hasDRM && !$0.note.lowercased().contains("storyboard") && $0.ext != "mhtml" }

        let videoOnly = usable.filter(\.isVideoOnly).filter { ($0.height ?? 0) > 0 }
        let progressive = usable.filter(\.isProgressive).filter { ($0.height ?? 0) > 0 }
        let audioOnly = usable.filter(\.isAudioOnly)

        if videoOnly.isEmpty && progressive.isEmpty && audioOnly.isEmpty {
            if usable.isEmpty && formats.contains(where: \.hasDRM) {
                throw YouTubeError.notDownloadable("This video is DRM-protected, so MacFetch can't download it.")
            }
            throw YouTubeError.notDownloadable("No downloadable video or audio formats are available for this video.")
        }

        let bestAudio = audioOnly.max { audioRank($0) < audioRank($1) }
        let m4aAudio = audioOnly.filter { $0.ext == "m4a" }.max { audioRank($0) < audioRank($1) }

        var options: [YouTubeFormatOption] = []

        let heights = Set(videoOnly.compactMap(\.height) + progressive.compactMap(\.height))
            .filter { $0 > 0 }
            .sorted(by: >)

        for height in heights {
            let bestVideo = videoOnly
                .filter { $0.height == height }
                .max { videoRank($0) < videoRank($1) }
            let bestProgressive = progressive
                .filter { $0.height == height }
                .max { videoRank($0) < videoRank($1) }

            guard let option = makeVideoOption(
                height: height,
                video: tool.supportsMuxing ? bestVideo : nil,
                audio: tool.supportsMuxing ? bestAudio : nil,
                progressive: bestProgressive,
                duration: duration
            ) else { continue }
            options.append(option)
        }

        if let m4aAudio {
            let size = estimateBytes(filesize: m4aAudio.filesize, tbr: m4aAudio.abr ?? m4aAudio.tbr, duration: duration)
            options.append(YouTubeFormatOption(
                id: "audio:m4a:\(m4aAudio.id)",
                kind: .audio,
                title: "Audio only (M4A)",
                subtitle: detailText(
                    container: "M4A",
                    resolution: nil,
                    fps: nil,
                    extra: m4aAudio.abr.map { String(format: "%.0f kbps • AAC", $0) }
                ),
                estimatedBytes: size,
                formatSelector: m4aAudio.id,
                fileExtension: "m4a",
                audioFormat: nil,
                mergeOutputFormat: nil,
                requiresMuxing: false
            ))
        } else if let bestAudio {
            let size = estimateBytes(filesize: bestAudio.filesize, tbr: bestAudio.abr ?? bestAudio.tbr, duration: duration)
            let ext = bestAudio.ext.isEmpty ? "m4a" : bestAudio.ext
            options.append(YouTubeFormatOption(
                id: "audio:original:\(bestAudio.id)",
                kind: .audio,
                title: "Audio only (\(ext.uppercased()))",
                subtitle: detailText(container: ext.uppercased(), resolution: nil, fps: nil, extra: nil),
                estimatedBytes: size,
                formatSelector: bestAudio.id,
                fileExtension: ext,
                audioFormat: nil,
                mergeOutputFormat: nil,
                requiresMuxing: false
            ))
        }

        if tool.supportsMuxing, let bestAudio {
            let size: Int64?
            if let duration, duration > 0 {
                size = Int64(320_000 / 8 * duration)
            } else {
                size = bestAudio.filesize
            }
            options.append(YouTubeFormatOption(
                id: "audio:mp3",
                kind: .audio,
                title: "Audio only (MP3)",
                subtitle: detailText(container: "MP3", resolution: nil, fps: nil, extra: "320 kbps"),
                estimatedBytes: size,
                formatSelector: bestAudio.id,
                fileExtension: "mp3",
                audioFormat: "mp3",
                mergeOutputFormat: nil,
                requiresMuxing: false
            ))
        }

        var notice: String?
        if !tool.supportsMuxing && !videoOnly.isEmpty {
            notice = "ffmpeg wasn't found, so only resolutions that don't require merging are shown. Install ffmpeg to unlock higher resolutions."
        } else if options.contains(where: { $0.kind == .video && $0.fileExtension != "mp4" }) {
            notice = "Some high resolutions aren't offered as MP4 by YouTube and will be saved as \(options.first(where: { $0.kind == .video && $0.fileExtension != "mp4" })?.fileExtension.uppercased() ?? "MKV")."
        }

        guard !options.isEmpty else {
            throw YouTubeError.notDownloadable("No downloadable formats are available for this video right now.")
        }

        let sortedVideo = options.filter { $0.kind == .video }
        let sortedAudio = options.filter { $0.kind == .audio }
        return YouTubeVideoInfo(
            id: videoID,
            webpageURL: requestedURL,
            title: title,
            channel: channel,
            duration: duration,
            thumbnailURL: thumbnailURL,
            formats: sortedVideo + sortedAudio,
            notice: notice
        )
    }

    private static func parseRawFormat(_ dictionary: [String: Any]) -> RawFormat? {
        guard let id = dictionary["format_id"] as? String, !id.isEmpty else { return nil }
        func string(_ key: String) -> String { (dictionary[key] as? String) ?? "" }
        func number(_ key: String) -> Double? { (dictionary[key] as? NSNumber)?.doubleValue }
        let filesize = (dictionary["filesize"] as? NSNumber)?.int64Value
            ?? (dictionary["filesize_approx"] as? NSNumber)?.int64Value

        return RawFormat(
            id: id,
            ext: string("ext"),
            vcodec: string("vcodec"),
            acodec: string("acodec"),
            width: (dictionary["width"] as? NSNumber)?.intValue,
            height: (dictionary["height"] as? NSNumber)?.intValue,
            fps: number("fps"),
            tbr: number("tbr"),
            abr: number("abr"),
            filesize: filesize,
            hasDRM: (dictionary["has_drm"] as? Bool) ?? false,
            note: string("format_note")
        )
    }

    private static func makeVideoOption(
        height: Int,
        video: RawFormat?,
        audio: RawFormat?,
        progressive: RawFormat?,
        duration: Double?
    ) -> YouTubeFormatOption? {
        if let video, let audio {
            let container = mergedExtension(video: video, audio: audio)
            let selector = "\(video.id)+\(audio.id)" + (progressive.map { "/\($0.id)" } ?? "")
            let videoBytes = estimateBytes(filesize: video.filesize, tbr: video.tbr, duration: duration)
            let audioBytes = estimateBytes(filesize: audio.filesize, tbr: audio.abr ?? audio.tbr, duration: duration)
            let size: Int64?
            if let videoBytes, let audioBytes {
                size = videoBytes + audioBytes
            } else {
                size = videoBytes ?? audioBytes
            }
            let fps = video.fps ?? progressive?.fps
            return YouTubeFormatOption(
                id: "video:\(height):\(container)",
                kind: .video,
                title: resolutionLabel(height: height, fps: fps),
                subtitle: detailText(
                    container: container.uppercased(),
                    resolution: resolutionText(width: video.width, height: height),
                    fps: fps,
                    extra: codecLabel(video.vcodec)
                ),
                estimatedBytes: size,
                formatSelector: selector,
                fileExtension: container,
                audioFormat: nil,
                mergeOutputFormat: container == "mp4" || container == "webm" ? container : "mkv",
                requiresMuxing: true
            )
        }

        if let progressive {
            let ext = progressive.ext.isEmpty ? "mp4" : progressive.ext
            let size = estimateBytes(filesize: progressive.filesize, tbr: progressive.tbr, duration: duration)
            return YouTubeFormatOption(
                id: "video:\(height):progressive:\(ext)",
                kind: .video,
                title: resolutionLabel(height: height, fps: progressive.fps),
                subtitle: detailText(
                    container: ext.uppercased(),
                    resolution: resolutionText(width: progressive.width, height: height),
                    fps: progressive.fps,
                    extra: codecLabel(progressive.vcodec)
                ),
                estimatedBytes: size,
                formatSelector: progressive.id,
                fileExtension: ext,
                audioFormat: nil,
                mergeOutputFormat: nil,
                requiresMuxing: false
            )
        }

        return nil
    }

    private static func mergedExtension(video: RawFormat, audio: RawFormat) -> String {
        if video.ext == "mp4", audio.ext == "m4a" { return "mp4" }
        if video.ext == "webm", audio.ext == "webm" { return "webm" }
        return "mkv"
    }

    private static func videoRank(_ format: RawFormat) -> Int {
        var score = 0
        if format.vcodec.hasPrefix("avc") || format.vcodec.hasPrefix("h264") { score += 100 }
        else if format.vcodec.hasPrefix("hev") || format.vcodec.hasPrefix("hvc") { score += 70 }
        else if format.vcodec.hasPrefix("vp9") || format.vcodec.hasPrefix("vp09") { score += 40 }
        else if format.vcodec.hasPrefix("av01") { score += 30 }
        if format.ext == "mp4" { score += 20 }
        return score
    }

    private static func audioRank(_ format: RawFormat) -> Double {
        var score: Double = format.abr ?? format.tbr ?? 0
        if format.ext == "m4a" { score += 10_000 }
        if format.acodec.hasPrefix("mp4a") { score += 5_000 }
        return score
    }

    private static func resolutionLabel(height: Int, fps: Double?) -> String {
        if let fps, fps >= 50 { return "\(height)p\(Int(fps.rounded()))" }
        return "\(height)p"
    }

    private static func resolutionText(width: Int?, height: Int?) -> String? {
        guard let height else { return nil }
        guard let width, width > 0 else { return "\(height)p" }
        return "\(width)×\(height)"
    }

    private static func codecLabel(_ codec: String) -> String? {
        if codec.hasPrefix("avc") || codec.hasPrefix("h264") { return "H.264" }
        if codec.hasPrefix("hev") || codec.hasPrefix("hvc") { return "H.265" }
        if codec.hasPrefix("vp9") || codec.hasPrefix("vp09") { return "VP9" }
        if codec.hasPrefix("av01") { return "AV1" }
        return nil
    }

    private static func detailText(
        container: String,
        resolution: String?,
        fps: Double?,
        extra: String?
    ) -> String {
        var pieces = [container]
        if let resolution { pieces.append(resolution) }
        if let fps, fps > 0 { pieces.append("\(Int(fps.rounded())) fps") }
        if let extra { pieces.append(extra) }
        return pieces.joined(separator: " • ")
    }

    private static func estimateBytes(filesize: Int64?, tbr: Double?, duration: Double?) -> Int64? {
        if let filesize, filesize > 0 { return filesize }
        guard let tbr, tbr > 0, let duration, duration > 0 else { return nil }
        return Int64(tbr * 1_000 / 8 * duration)
    }

    // MARK: Error mapping

    static func mapError(output: String, download: Bool) -> YouTubeError {
        let clean = output
            .replacingOccurrences(of: "\u{001B}\\[[0-9;]*[A-Za-z]", with: "", options: .regularExpression)
            .replacingOccurrences(of: "\r", with: "\n")
        let lower = clean.lowercased()

        if lower.contains("private video") || lower.contains("this video is private") {
            return .notDownloadable("This video is private. Only its owner can download it.")
        }
        if lower.contains("age-restricted") || lower.contains("sign in to confirm your age") {
            return .notDownloadable("This video is age-restricted. YouTube requires a signed-in account, which MacFetch doesn't support.")
        }
        if lower.contains("members-only") || lower.contains("channel's members") {
            return .notDownloadable("This video is available only to channel members.")
        }
        if lower.contains("this live event will begin") || lower.contains("is live") || lower.contains("live stream") {
            return .notDownloadable("Live streams can't be downloaded while they're live. Try again after the stream ends.")
        }
        if lower.contains("not available in your country") || lower.contains("geo restricted") || lower.contains("geo-restricted") {
            return .notDownloadable("This video isn't available in your region.")
        }
        if lower.contains("drm") && (lower.contains("protected") || lower.contains("encrypted")) {
            return .notDownloadable("This video is DRM-protected, so MacFetch can't download it.")
        }
        if lower.contains("unsupported url") {
            return .invalidURL("This link isn't a supported YouTube video URL.")
        }
        if lower.contains("http error 429") || lower.contains("too many requests") {
            return .analysisFailed("YouTube is temporarily rate-limiting requests. Wait a few minutes and try again.")
        }
        if lower.contains("video unavailable") || lower.contains("this video is unavailable") {
            return .notDownloadable("YouTube says this video is unavailable. It may have been removed or blocked.")
        }
        if lower.contains("timed out") || lower.contains("network is unreachable") || lower.contains("failed to resolve") || lower.contains("connection refused") {
            return .analysisFailed("MacFetch couldn't reach YouTube. Check your internet connection and try again.")
        }

        let lines = clean
            .split(separator: "\n")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        let detail = lines.last(where: { $0.uppercased().contains("ERROR:") })
            ?? lines.last
            ?? "No details were returned."
        let message = detail.replacingOccurrences(of: "ERROR: ", with: "", options: .caseInsensitive)

        return download
            ? .downloadFailed(message)
            : .analysisFailed(message)
    }
}
