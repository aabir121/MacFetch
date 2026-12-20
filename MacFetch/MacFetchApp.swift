import SwiftUI
import SwiftData
import UniformTypeIdentifiers
import AppKit

enum TorrentHandlerRegistration {
    static func setEnabled(_ enabled: Bool) {
        UserDefaults.standard.set(enabled, forKey: DownloadPreferences.registerTorrentHandlerKey)
        guard enabled else { return }
        register()
    }

    static func register() {
        let appURL = Bundle.main.bundleURL
        let workspace = NSWorkspace.shared
        workspace.setDefaultApplication(at: appURL, toOpenURLsWithScheme: "magnet") { error in
            if let error {
                print("Failed to register magnet handler: \(error.localizedDescription)")
            }
        }
        let torrentType = UTType(filenameExtension: "torrent") ?? .data
        workspace.setDefaultApplication(at: appURL, toOpen: torrentType) { error in
            if let error {
                print("Failed to register .torrent handler: \(error.localizedDescription)")
            }
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillTerminate(_ notification: Notification) {
        TorrentClient.shared.terminateImmediately()
    }
}

@main struct MacFetchApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    private let container: ModelContainer
    @StateObject private var manager: DownloadManager
    @AppStorage("confirmCapturedDownloads") private var confirmCapturedDownloads = true
    @State private var pendingDownload: PendingDownload?
    @Environment(\.openWindow) private var openWindow

    init() { let schema = Schema([DownloadRecord.self, DownloadSample.self]); let container = try! ModelContainer(for: schema); self.container = container; _manager = StateObject(wrappedValue: DownloadManager(context: container.mainContext)) }

    var body: some Scene {
        WindowGroup("MacFetch", id: "main") {
            ContentView()
                .environmentObject(manager)
                .onOpenURL { handleIncomingURL($0) }
                .alert(item: $pendingDownload) { pending in
                    Alert(
                        title: Text("Confirm download"),
                        message: Text("MacFetch captured \(pending.fileName). Start downloading it?"),
                        primaryButton: .default(Text("Download")) {
                            manager.add(url: pending.url, destinationFolder: ContentView.downloadsFolder, fileName: pending.fileName)
                        },
                        secondaryButton: .cancel()
                    )
                }
        }.modelContainer(container)
        MenuBarExtra("MacFetch", systemImage: "arrow.down.circle") {
            MenuBarDownloadsView(manager: manager, openWindow: openWindow)
        }
        .menuBarExtraStyle(.window)
        .environmentObject(manager)
        Settings { SettingsView().environmentObject(manager) }
    }

    private func handleIncomingURL(_ url: URL) {
        // Direct magnet link (registered URL scheme or browser bridge).
        if url.scheme?.lowercased() == "magnet" {
            let fileName = magnetDisplayName(url.absoluteString) ?? "torrent"
            if confirmCapturedDownloads {
                pendingDownload = PendingDownload(url: url, fileName: fileName)
            } else {
                manager.add(url: url, destinationFolder: ContentView.downloadsFolder, fileName: fileName)
            }
            return
        }
        // Finder-opened `.torrent` document.
        if url.isFileURL && url.pathExtension.lowercased() == "torrent" {
            manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
            return
        }
        guard url.scheme == "macfetch", url.host == "add", let components = URLComponents(url: url, resolvingAgainstBaseURL: false), let value = components.queryItems?.first(where: { $0.name == "url" })?.value, let downloadURL = URL(string: value), let scheme = downloadURL.scheme?.lowercased(), ["http", "https", "magnet"].contains(scheme) else { return }
        let fileName = components.queryItems?.first(where: { $0.name == "filename" })?.value.flatMap { URL(fileURLWithPath: $0).lastPathComponent.nilIfEmpty }
            ?? magnetDisplayName(downloadURL.absoluteString)
            ?? downloadURL.lastPathComponent.nilIfEmpty
            ?? (scheme == "magnet" ? "torrent" : "download")
        if confirmCapturedDownloads {
            pendingDownload = PendingDownload(url: downloadURL, fileName: fileName)
        } else {
            manager.add(url: downloadURL, destinationFolder: ContentView.downloadsFolder, fileName: fileName)
        }
    }

    private func magnetDisplayName(_ magnet: String) -> String? {
        URLComponents(string: magnet)?.queryItems?.first(where: { $0.name == "dn" })?.value.flatMap { $0.nilIfEmpty }
    }
}

struct PendingDownload: Identifiable {
    let id = UUID()
    let url: URL
    let fileName: String
}

struct SettingsView: View {
    @EnvironmentObject private var manager: DownloadManager
    @AppStorage("confirmCapturedDownloads") private var confirmCapturedDownloads = true
    @AppStorage(DownloadPreferences.downloadLocationKey) private var downloadLocationPath = DownloadPreferences.defaultFolder.path
    @AppStorage(DownloadPreferences.uploadRateLimitKey) private var uploadRateLimitBps = 0.0
    @AppStorage(DownloadPreferences.seedStopPolicyKey) private var seedStopPolicy = "stop_on_complete"
    @AppStorage(DownloadPreferences.seedTargetRatioKey) private var seedTargetRatio = 1.0
    @AppStorage(DownloadPreferences.torrentListenPortKey) private var torrentListenPort = 0
    @AppStorage(DownloadPreferences.torrentDhtEnabledKey) private var torrentDhtEnabled = true
    @AppStorage(DownloadPreferences.torrentAskFileSelectionKey) private var torrentAskFileSelection = true
    @AppStorage(DownloadPreferences.registerTorrentHandlerKey) private var registerTorrentHandler = false
    @State private var showingFolderPicker = false

    private let uploadLimitPresets: [(label: String, bps: Double)] = [
        ("Unlimited", 0),
        ("100 KB/s", 100_000),
        ("500 KB/s", 500_000),
        ("1 MB/s", 1_000_000),
        ("2 MB/s", 2_000_000),
        ("5 MB/s", 5_000_000)
    ]

    var body: some View {
        Form {
            Section("Chrome capture") {
                Toggle("Ask before downloading captured files", isOn: $confirmCapturedDownloads)
                Text("When enabled, MacFetch asks for confirmation after Chrome hands it a download URL. Disable this to start captured downloads automatically.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section("Downloads") {
                HStack {
                    Text("Location")
                    Spacer()
                    Text(downloadLocationPath)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                HStack {
                    Button("Choose Folder…") { showingFolderPicker = true }
                    Button("Reset") { downloadLocationPath = DownloadPreferences.defaultFolder.path }
                }
                Text("New downloads will be saved here. Existing downloads keep their current destination.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section("BitTorrent") {
                Picker("Upload limit", selection: $uploadRateLimitBps) {
                    ForEach(uploadLimitPresets, id: \.bps) { preset in
                        Text(preset.label).tag(preset.bps)
                    }
                }
                Picker("Seeding policy", selection: $seedStopPolicy) {
                    Text("Stop when download completes").tag("stop_on_complete")
                    Text("Stop at target ratio").tag("ratio")
                    Text("Keep seeding until stopped manually").tag("manual")
                }
                if seedStopPolicy == "ratio" {
                    HStack {
                        Text("Target seed ratio")
                        Spacer()
                        TextField("1.0", value: $seedTargetRatio, format: .number)
                            .frame(width: 80)
                            .multilineTextAlignment(.trailing)
                        Stepper("", value: $seedTargetRatio, in: 0...100, step: 0.1)
                            .labelsHidden()
                    }
                }
                HStack {
                    Text("Listen port (0 = random)")
                    Spacer()
                    TextField("0", value: $torrentListenPort, format: .number)
                        .frame(width: 80)
                        .multilineTextAlignment(.trailing)
                        .onChange(of: torrentListenPort) { _, newValue in
                            let clamped = min(65535, max(0, newValue))
                            if clamped != newValue { torrentListenPort = clamped }
                        }
                }
                Toggle("Enable DHT", isOn: $torrentDhtEnabled)
                Toggle("Ask which files to download when a torrent has multiple files", isOn: $torrentAskFileSelection)
                Toggle("Register MacFetch for magnet links and .torrent files", isOn: $registerTorrentHandler)
                    .onChange(of: registerTorrentHandler) { _, enabled in
                        TorrentHandlerRegistration.setEnabled(enabled)
                    }
                Text("Torrent settings apply to active and new torrents. Upload speed is limited in bytes per second. Registering as the system torrent handler is optional and can be changed later in System Settings.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .padding(20)
        .frame(width: 500)
        .fileImporter(isPresented: $showingFolderPicker, allowedContentTypes: [.folder], allowsMultipleSelection: false) { result in
            if case .success(let urls) = result, let folder = urls.first {
                downloadLocationPath = folder.path
            }
        }
        .onChange(of: downloadLocationPath) { _, _ in manager.applyTorrentPreferencesChanged() }
        .onChange(of: uploadRateLimitBps) { _, _ in manager.applyTorrentPreferencesChanged() }
        .onChange(of: seedStopPolicy) { _, _ in manager.applyTorrentPreferencesChanged() }
        .onChange(of: seedTargetRatio) { _, _ in manager.applyTorrentPreferencesChanged() }
        .onChange(of: torrentListenPort) { _, _ in manager.applyTorrentPreferencesChanged() }
        .onChange(of: torrentDhtEnabled) { _, _ in manager.applyTorrentPreferencesChanged() }
    }
}

struct MenuBarDownloadsView: View {
    @ObservedObject var manager: DownloadManager
    let openWindow: OpenWindowAction

    private var activeRecords: [DownloadRecord] {
        manager.records.filter { [.downloading, .queued, .paused, .metadata, .verifying, .seeding].contains($0.state) }
    }

    private func canPause(_ record: DownloadRecord) -> Bool {
        if record.isTorrent {
            return [.downloading, .metadata, .verifying, .seeding].contains(record.state)
        }
        return record.state == .downloading
    }

    private func canResume(_ record: DownloadRecord) -> Bool {
        record.state == .paused || record.state == .queued
    }

    private func canStop(_ record: DownloadRecord) -> Bool {
        if record.isTorrent {
            return [.queued, .metadata, .verifying, .downloading, .paused, .seeding].contains(record.state)
        }
        return [.downloading, .queued, .paused].contains(record.state)
    }

    private func torrentLine(_ record: DownloadRecord) -> String? {
        guard record.isTorrent, let status = manager.torrentStatus(for: record) else { return nil }
        var parts: [String] = []
        if let speed = status.uploadSpeed, speed > 0 {
            parts.append("↑ \(ByteCountFormatter.string(fromByteCount: Int64(speed), countStyle: .file))/s")
        }
        if let ratio = status.ratio {
            parts.append(String(format: "Ratio %.2f", ratio))
        }
        let peers = status.peers.map(String.init) ?? "—"
        let seeders = status.seeders.map(String.init) ?? "—"
        parts.append("Peers \(peers) / Seeders \(seeders)")
        return parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
        Button("Open MacFetch") { NSApp.activate(ignoringOtherApps: true); openWindow(id: "main") }
        Divider()

        if activeRecords.isEmpty {
            Text("No active downloads")
        } else {
            Text("Active downloads (\(activeRecords.count))")
                .font(.headline)
            ForEach(activeRecords) { record in
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Image(systemName: record.isTorrent ? (record.state == .seeding ? "arrow.up.circle.fill" : "link.circle.fill") : "arrow.down.circle.fill")
                            .foregroundStyle(record.isTorrent ? .teal : .accentColor)
                        Text(record.fileName)
                            .lineLimit(2)
                            .truncationMode(.middle)
                            .fixedSize(horizontal: false, vertical: true)
                            .help(record.fileName)
                        Spacer()
                        Text(record.state.label)
                            .font(.caption)
                            .foregroundStyle(record.state == .seeding ? .teal : .secondary)
                    }
                    ProgressView(value: record.progress)
                        .progressViewStyle(.linear)
                        .tint(record.state == .seeding ? .teal : .accentColor)
                        .frame(width: 300)
                    if let line = torrentLine(record) {
                        Text(line)
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .help(line)
                    }
                    HStack {
                        Text("\(Int(record.progress * 100))%")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Spacer()
                        if canPause(record) {
                            Button { manager.pause(record) } label: {
                                Image(systemName: "pause.circle.fill")
                            }
                            .buttonStyle(.borderless)
                            .help(record.isTorrent ? "Pause torrent" : "Pause download")
                        } else if canResume(record) {
                            Button { manager.start(record) } label: {
                                Image(systemName: "play.circle.fill")
                            }
                            .buttonStyle(.borderless)
                            .help(record.isTorrent ? "Resume torrent" : "Resume download")
                        }
                        if canStop(record) {
                            Button(role: .destructive) { manager.cancel(record) } label: {
                                Image(systemName: "stop.circle.fill")
                            }
                            .buttonStyle(.borderless)
                            .help(record.isTorrent ? "Stop torrent" : "Stop download")
                        }
                    }
                }
                .padding(7)
                .frame(width: 320, alignment: .leading)
                .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 8))
            }
        }

        Divider()
        Text("Speed: \(ByteCountFormatter.string(fromByteCount: Int64(manager.totalSpeed), countStyle: .file))/s")
            .foregroundStyle(.secondary)
        Button("Open Downloads") { NSWorkspace.shared.open(ContentView.downloadsFolder) }
        Divider()
        Button("Quit MacFetch") { NSApp.terminate(nil) }
        }
    .frame(width: 340)
    .padding(12)
    }
}
