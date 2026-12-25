import Foundation
import SwiftData

enum DownloadPreferences {
    static let downloadLocationKey = "downloadLocationPath"
    static let rateLimitKey = "downloadRateLimit"
    static let maxConnectionsKey = "downloadMaxConnections"
    static let uploadRateLimitKey = "torrentUploadRateLimit"
    static let seedStopPolicyKey = "torrentSeedStopPolicy"
    static let seedTargetRatioKey = "torrentSeedTargetRatio"
    static let torrentListenPortKey = "torrentListenPort"
    static let torrentDhtEnabledKey = "torrentDhtEnabled"
    static let torrentAskFileSelectionKey = "torrentAskFileSelection"
    static let registerTorrentHandlerKey = "registerTorrentHandler"

    static var defaultFolder: URL {
        FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask)[0]
    }

    static var downloadFolder: URL {
        guard let path = UserDefaults.standard.string(forKey: downloadLocationKey), !path.isEmpty else {
            return defaultFolder
        }
        return URL(fileURLWithPath: path, isDirectory: true)
    }

    static var uploadRateLimitBps: Double {
        UserDefaults.standard.double(forKey: uploadRateLimitKey)
    }

    static var seedStopPolicy: String {
        UserDefaults.standard.string(forKey: seedStopPolicyKey) ?? "stop_on_complete"
    }

    static var seedTargetRatio: Double {
        let stored = UserDefaults.standard.object(forKey: seedTargetRatioKey) as? Double
        return stored ?? 1.0
    }

    static var torrentListenPort: Int {
        UserDefaults.standard.integer(forKey: torrentListenPortKey)
    }

    static var torrentDhtEnabled: Bool {
        guard UserDefaults.standard.object(forKey: torrentDhtEnabledKey) != nil else { return true }
        return UserDefaults.standard.bool(forKey: torrentDhtEnabledKey)
    }

    static var torrentAskFileSelection: Bool {
        guard UserDefaults.standard.object(forKey: torrentAskFileSelectionKey) != nil else { return true }
        return UserDefaults.standard.bool(forKey: torrentAskFileSelectionKey)
    }
}

enum DownloadRateLimit: Identifiable {
    case unlimited
    case kilobytes(Double)
    case megabytes(Double)

    static let presets: [DownloadRateLimit] = [
        .kilobytes(500), .kilobytes(650), .kilobytes(700), .kilobytes(750), .kilobytes(800),
        .kilobytes(850), .kilobytes(900), .kilobytes(950), .megabytes(1), .megabytes(2), .megabytes(5)
    ]

    var id: String { title }
    var bytesPerSecond: Double? {
        switch self {
        case .unlimited: return nil
        case .kilobytes(let value): return Double(value) * 1_000
        case .megabytes(let value): return Double(value) * 1_000_000
        }
    }
    var title: String {
        switch self {
        case .unlimited: return "Unlimited"
        case .kilobytes(let value): return String(format: "%.0fKB/sec", value)
        case .megabytes(let value): return String(format: "%.2fMB/sec", value)
        }
    }
    var storedValue: Double { bytesPerSecond ?? 0 }

    init(storedValue: Double) {
        guard storedValue > 0 else { self = .unlimited; return }
        if storedValue >= 1_000_000 { self = .megabytes(max(0.01, storedValue / 1_000_000)) }
        else { self = .kilobytes(max(1, storedValue / 1_000)) }
    }
}

enum DownloadKind: String, Codable {
    case http, torrent, youtube
}

enum DownloadState: String, Codable, CaseIterable {
    case queued, metadata, verifying, downloading, paused, seeding, completed, failed, cancelled

    init(torrentState: String) {
        switch torrentState {
        case "metadata": self = .metadata
        case "verifying": self = .verifying
        case "queued": self = .queued
        case "downloading": self = .downloading
        case "paused": self = .paused
        case "seeding": self = .seeding
        case "completed": self = .completed
        case "failed": self = .failed
        case "cancelled": self = .cancelled
        default: self = .downloading
        }
    }

    var label: String {
        switch self {
        case .queued: return "Queued"
        case .metadata: return "Fetching metadata"
        case .verifying: return "Verifying"
        case .downloading: return "Downloading"
        case .paused: return "Paused"
        case .seeding: return "Seeding"
        case .completed: return "Completed"
        case .failed: return "Failed"
        case .cancelled: return "Cancelled"
        }
    }

    var isActiveTorrentState: Bool {
        switch self {
        case .queued, .metadata, .verifying, .downloading, .seeding: return true
        default: return false
        }
    }
}

@Model
final class DownloadRecord {
    @Attribute(.unique) var id: UUID
    var urlString: String
    var fileName: String
    var destinationPath: String
    var stateRaw: String
    var totalBytes: Int64
    var downloadedBytes: Int64
    var createdAt: Date
    var startedAt: Date?
    var completedAt: Date?
    var peakSpeed: Double?
    var errorMessage: String?
    // Torrent additions are optional for lightweight migration of existing SwiftData stores.
    var kindRaw: String?
    var infoHash: String?
    var uploadedBytesValue: Int64?
    var youtubeSpecData: Data?

    init(url: URL, destination: URL, fileName: String? = nil, kind: DownloadKind = .http, youtubeSpec: YouTubeDownloadSpec? = nil) {
        id = UUID(); urlString = url.absoluteString
        self.fileName = fileName ?? url.lastPathComponent.nilIfEmpty ?? "download"
        destinationPath = destination.path; stateRaw = DownloadState.queued.rawValue
        totalBytes = youtubeSpec?.estimatedBytes ?? 0; downloadedBytes = 0; createdAt = .now
        startedAt = nil; completedAt = nil; peakSpeed = nil
        kindRaw = kind.rawValue
        infoHash = nil
        uploadedBytesValue = 0
        youtubeSpecData = youtubeSpec.flatMap { try? JSONEncoder().encode($0) }
    }

    var url: URL? { URL(string: urlString) }
    var destinationURL: URL { URL(fileURLWithPath: destinationPath) }
    var state: DownloadState { get { DownloadState(rawValue: stateRaw) ?? .queued } set { stateRaw = newValue.rawValue } }
    var kind: DownloadKind { get { DownloadKind(rawValue: kindRaw ?? "http") ?? .http } set { kindRaw = newValue.rawValue } }
    var isTorrent: Bool { kind == .torrent }
    var isYouTube: Bool { kind == .youtube }
    var youtubeSpec: YouTubeDownloadSpec? {
        get { youtubeSpecData.flatMap { try? JSONDecoder().decode(YouTubeDownloadSpec.self, from: $0) } }
        set { youtubeSpecData = newValue.flatMap { try? JSONEncoder().encode($0) } }
    }
    var uploadedBytes: Int64 { get { uploadedBytesValue ?? 0 } set { uploadedBytesValue = newValue } }
    var progress: Double { totalBytes > 0 ? min(1, Double(downloadedBytes) / Double(totalBytes)) : 0 }
    var uploadRatio: Double { totalBytes > 0 ? Double(uploadedBytes) / Double(totalBytes) : 0 }
    var fileType: String {
        if isTorrent { return "TORRENT" }
        let extensionName = URL(fileURLWithPath: fileName).pathExtension
        return extensionName.isEmpty ? "Other" : extensionName.uppercased()
    }
}

@Model
final class DownloadSample {
    @Attribute(.unique) var id: UUID
    var recordID: UUID
    var timestamp: Date
    var downloadedBytes: Int64
    var speed: Double
    var stateRaw: String

    init(recordID: UUID, timestamp: Date = .now, downloadedBytes: Int64, speed: Double, state: DownloadState) {
        id = UUID()
        self.recordID = recordID
        self.timestamp = timestamp
        self.downloadedBytes = downloadedBytes
        self.speed = speed
        stateRaw = state.rawValue
    }
}

extension String { var nilIfEmpty: String? { isEmpty ? nil : self } }
