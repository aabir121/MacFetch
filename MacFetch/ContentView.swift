import SwiftUI
import UniformTypeIdentifiers
import Charts
import AppKit

struct PendingRemoval {
    let records: [DownloadRecord]
}

struct ContentView: View {
    @EnvironmentObject private var manager: DownloadManager
    @State private var section = "All"
    @State private var showingAnalyticsRecord = false
    @State private var showingDownloadDetail = false
    @State private var selected: DownloadRecord?
    @State private var selectedIDs = Set<UUID>()
    @State private var showingAdd = false
    @State private var search = ""
    @State private var typeFilter = "All types"
    @State private var sortOption = "Newest first"
    @State private var showingCustomRateLimit = false
    @State private var pendingRemoval: PendingRemoval?
    private let filters = ["All", "Downloading", "Queued", "Paused", "Seeding", "Completed", "Failed", "Torrents"]

    var body: some View {
        NavigationSplitView {
            List(selection: $section) {
                Label("Overview", systemImage: "chart.xyaxis.line").tag("Overview")
                Label("Analytics", systemImage: "chart.bar.xaxis").tag("Analytics")
                Section("Downloads") {
                    ForEach(filters, id: \.self) { item in
                        Label(item, systemImage: icon(item))
                            .tag(item)
                            .badge(item == "Torrents" ? torrentCount : 0)
                    }
                }
            }
                .navigationTitle("MacFetch")
                .safeAreaInset(edge: .bottom) { VStack(alignment: .leading) { Text("Total speed").font(.caption).foregroundStyle(.secondary); Text(ByteCountFormatter.string(fromByteCount: Int64(manager.totalSpeed), countStyle: .file) + "/s").font(.headline) }.frame(maxWidth: .infinity, alignment: .leading).padding() }
        } detail: {
            if section == "Overview" {
                AnalyticsDashboardView(onAdd: { showingAdd = true })
                    .navigationTitle("Overview")
            } else if section == "Analytics" {
                AnalyticsWorkspaceView(onOpenRecord: { selected = $0; showingAnalyticsRecord = true }, onExport: exportCSV)
                    .navigationTitle("Analytics")
            } else {
                VStack(spacing: 0) {
                HStack {
                    Button { showingAdd = true } label: {
                        Image(systemName: "plus")
                    }
                    .keyboardShortcut("n")
                    .help("Add URL")
                    if !selectedIDs.isEmpty {
                        Text("\(selectedIDs.count)")
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .help("\(selectedIDs.count) selected")
                        Menu {
                            let selectedRecords = records(for: selectedIDs)
                            let pauseable = selectedRecords.filter(canPause)
                            let resumable = selectedRecords.filter(canResume)
                            let stoppable = selectedRecords.filter(canStop)
                            if !pauseable.isEmpty {
                                Button("Pause") { manager.pause(pauseable) }
                            }
                            if !resumable.isEmpty {
                                Button("Resume") { manager.resume(resumable) }
                            }
                            if !stoppable.isEmpty {
                                Button("Stop", role: .destructive) { manager.cancel(stoppable) }
                            }
                            if !selectedRecords.isEmpty {
                                Divider()
                                Button("Remove…", role: .destructive) {
                                    requestRemoval(selectedRecords)
                                }
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                        }
                        .menuStyle(.borderlessButton)
                        .help("Bulk actions for selected downloads")
                    }
                    Spacer()
                    Menu {
                        Button("All types") { typeFilter = "All types" }
                        ForEach(typeOptions, id: \.self) { type in
                            Button(type) { typeFilter = type }
                        }
                    } label: {
                        Image(systemName: "line.3.horizontal.decrease.circle")
                    }
                    .menuStyle(.borderlessButton)
                    .help("Filter by file type: \(typeFilter)")
                    Menu {
                        Button("Newest first") { sortOption = "Newest first" }
                        Button("Oldest first") { sortOption = "Oldest first" }
                        Button("Type A–Z") { sortOption = "Type A–Z" }
                        Button("Name A–Z") { sortOption = "Name A–Z" }
                    } label: {
                        Image(systemName: "arrow.up.arrow.down")
                    }
                    .menuStyle(.borderlessButton)
                    .help("Sort: \(sortOption)")
                    Menu {
                        Button("Unlimited") { manager.setRateLimit(.unlimited) }
                        Divider()
                        ForEach(DownloadRateLimit.presets) { limit in
                            Button(limit.title) { manager.setRateLimit(limit) }
                        }
                        Divider()
                        Button("Custom…") { showingCustomRateLimit = true }
                    } label: {
                        Label(manager.rateLimit.title, systemImage: "gauge.with.dots.needle.67percent")
                    }
                    .menuStyle(.borderlessButton)
                    .help("Transfer rate limit")
                    Menu {
                        ForEach([1, 4, 8, 16, 32], id: \.self) { count in
                            Button("\(count) connection\(count == 1 ? "" : "s")") { manager.setMaxConnections(count) }
                        }
                    } label: {
                        Label("\(manager.maxConnections) connections", systemImage: "network")
                    }
                    .menuStyle(.borderlessButton)
                    .help("Maximum parallel HTTP connections")
                    TextField("Search", text: $search)
                        .textFieldStyle(.roundedBorder)
                        .frame(minWidth: 80, idealWidth: 190, maxWidth: 220)
                }.padding()
                HStack(spacing: 0) {
                    Table(filtered, selection: $selectedIDs) {
                        TableColumn("State") { record in Text(record.state.label).foregroundStyle(stateColor(record)) }
                        TableColumn("Filename") { record in
                            HStack(spacing: 4) {
                                if record.isTorrent {
                                    Text("TORRENT")
                                        .font(.caption2.weight(.semibold))
                                        .foregroundStyle(.teal)
                                }
                                Text(record.fileName).lineLimit(1)
                            }
                        }
                        TableColumn("Progress") { record in ProgressView(value: record.progress).frame(minWidth: 90) }
                        TableColumn("Size") { record in Text(sizeText(record)) }
                        TableColumn("Speed") { record in Text(speedText(record)) }
                        TableColumn("Upload") { record in Text(uploadText(record)) }
                        TableColumn("Peers / Seeders") { record in Text(peersText(record)) }
                        TableColumn("Elapsed Time") { record in Text(elapsedText(record)) }
                        TableColumn("Estimated…") { record in Text(etaText(record)) }
                        TableColumn("Type") { record in Text(record.fileType).foregroundStyle(.secondary) }
                    }
                    .contextMenu(forSelectionType: UUID.self) { ids in
                        let selectedRecords = filtered.filter { ids.contains($0.id) }
                        let pauseable = selectedRecords.filter(canPause)
                        let resumable = selectedRecords.filter(canResume)
                        let stoppable = selectedRecords.filter(canStop)
                        let hasActionItems = !pauseable.isEmpty || !resumable.isEmpty || !stoppable.isEmpty
                        if selectedRecords.count == 1, let record = selectedRecords.first {
                            let fileExists = FileManager.default.fileExists(atPath: record.destinationURL.path)
                            Button("Show Details", systemImage: "chart.xyaxis.line") { selected = record; showingDownloadDetail = true }
                            Button("Open") { manager.open(record) }
                                .disabled(!fileExists)
                            Button("Show in Finder") { manager.reveal(record) }
                                .disabled(!fileExists)
                            if hasActionItems || record.isTorrent {
                                Divider()
                            }
                        }
                        if !pauseable.isEmpty {
                            Button("Pause") { manager.pause(pauseable) }
                        }
                        if !resumable.isEmpty {
                            Button("Resume") { manager.resume(resumable) }
                        }
                        if !stoppable.isEmpty {
                            Button("Stop", role: .destructive) { manager.cancel(stoppable) }
                        }
                        if !selectedRecords.isEmpty {
                            Divider()
                            Button("Remove…", role: .destructive) {
                                requestRemoval(selectedRecords)
                            }
                        }
                    }
                    if showingDownloadDetail, let selected {
                        Divider()
                        VStack(alignment: .leading, spacing: 0) {
                            HStack {
                                Text("Details").font(.headline)
                                Spacer()
                                Button("Remove…", systemImage: "trash") {
                                    requestRemoval([selected])
                                }
                                .buttonStyle(.borderless)
                                Button("Close", systemImage: "xmark") { showingDownloadDetail = false }.buttonStyle(.borderless)
                            }.padding()
                            DetailView(record: selected).environmentObject(manager)
                        }
                        .frame(width: 360)
                    }
                }
                }
                .frame(minWidth: 820, minHeight: 420)
                .navigationTitle(section)
            }
        }
        .sheet(isPresented: $showingAdd) { AddDownloadView() }
        .sheet(item: $manager.pendingTorrentFileSelection) { request in
            TorrentFileSelectView(request: request).environmentObject(manager)
        }
        .onDrop(of: [.url, .fileURL], isTargeted: nil) { providers in for provider in providers { _ = provider.loadObject(ofClass: URL.self) { url, _ in if let url { Task { @MainActor in manager.add(url: url, destinationFolder: Self.downloadsFolder) } } } }; return true }
        .sheet(isPresented: $showingAnalyticsRecord) { if let selected { DetailView(record: selected).environmentObject(manager).frame(width: 520, height: 520) } }
        .sheet(isPresented: $showingCustomRateLimit) { CustomRateLimitView(current: manager.rateLimit) { manager.setRateLimit($0); showingCustomRateLimit = false } }
        .alert(
            pendingRemoval.map { "Remove download\($0.records.count > 1 ? "s" : "")?" } ?? "Remove download?",
            isPresented: Binding(
                get: { pendingRemoval != nil },
                set: { if !$0 { pendingRemoval = nil } }
            ),
            presenting: pendingRemoval
        ) { request in
            Button("Remove from list") { performRemoval(request.records, deleteFiles: false) }
            Button("Remove and delete files", role: .destructive) { performRemoval(request.records, deleteFiles: true) }
            Button("Cancel", role: .cancel) { pendingRemoval = nil }
        } message: { request in
            Text(request.records.count == 1
                 ? "Remove “\(request.records[0].fileName)”? Files stay on disk unless you choose to delete them."
                 : "Remove \(request.records.count) downloads? Files stay on disk unless you choose to delete them.")
        }
    }
    private var torrentCount: Int { manager.records.filter(\.isTorrent).count }
    private var typeOptions: [String] { Array(Set(manager.records.map(\.fileType))).sorted() }
    private var filtered: [DownloadRecord] {
        let matching = manager.records.filter { record in
            matchesSection(record) &&
            (typeFilter == "All types" || record.fileType == typeFilter) &&
            (search.isEmpty || record.fileName.localizedCaseInsensitiveContains(search))
        }
        switch sortOption {
        case "Oldest first": return matching.sorted { $0.createdAt < $1.createdAt }
        case "Type A–Z": return matching.sorted { $0.fileType.localizedStandardCompare($1.fileType) == .orderedAscending }
        case "Name A–Z": return matching.sorted { $0.fileName.localizedStandardCompare($1.fileName) == .orderedAscending }
        default: return matching.sorted { $0.createdAt > $1.createdAt }
        }
    }
    private func matchesSection(_ record: DownloadRecord) -> Bool {
        if section == "All" { return true }
        if section == "Torrents" { return record.isTorrent }
        return record.state.label == section
    }
    private func records(for ids: Set<UUID>) -> [DownloadRecord] { manager.records.filter { ids.contains($0.id) } }
    private func requestRemoval(_ records: [DownloadRecord]) {
        guard !records.isEmpty else { return }
        pendingRemoval = PendingRemoval(records: records)
    }
    private func performRemoval(_ records: [DownloadRecord], deleteFiles: Bool) {
        let ids = Set(records.map(\.id))
        manager.remove(records, deleteFiles: deleteFiles)
        selectedIDs.subtract(ids)
        if let current = selected, ids.contains(current.id) {
            selected = nil
            showingDownloadDetail = false
        }
        pendingRemoval = nil
    }
    private func canPause(_ record: DownloadRecord) -> Bool {
        if record.isTorrent {
            return [.downloading, .metadata, .verifying, .seeding].contains(record.state)
        }
        return record.state == .downloading
    }
    private func canResume(_ record: DownloadRecord) -> Bool {
        record.state == .queued || record.state == .paused
    }
    private func canStop(_ record: DownloadRecord) -> Bool {
        if record.isTorrent {
            return [.queued, .metadata, .verifying, .downloading, .paused, .seeding].contains(record.state)
        }
        return [.downloading, .queued, .paused].contains(record.state)
    }
    private func stateColor(_ record: DownloadRecord) -> Color {
        switch record.state {
        case .completed: return .green
        case .failed: return .red
        case .paused: return .orange
        case .seeding: return .teal
        case .downloading: return .blue
        default: return .secondary
        }
    }
    private func sizeText(_ record: DownloadRecord) -> String { ByteCountFormatter.string(fromByteCount: max(record.totalBytes, record.downloadedBytes), countStyle: .file) }
    private func speedText(_ record: DownloadRecord) -> String {
        if record.isTorrent {
            guard let status = manager.torrentStatus(for: record),
                  let speed = status.downloadSpeed, speed > 0 else { return "—" }
            return ByteCountFormatter.string(fromByteCount: Int64(speed), countStyle: .file) + "/s"
        }
        guard let avg = manager.averageSpeeds[record.id], avg > 0 else { return "—" }
        return ByteCountFormatter.string(fromByteCount: Int64(avg), countStyle: .file) + "/s"
    }
    private func uploadText(_ record: DownloadRecord) -> String {
        guard record.isTorrent else { return "—" }
        let status = manager.torrentStatus(for: record)
        let speed: String
        if let value = status?.uploadSpeed, value > 0 {
            speed = ByteCountFormatter.string(fromByteCount: Int64(value), countStyle: .file) + "/s"
        } else {
            speed = "—"
        }
        let ratio = status?.ratio.map { String(format: "%.2f", $0) } ?? "—"
        return "\(speed) · \(ratio)"
    }
    private func peersText(_ record: DownloadRecord) -> String {
        guard record.isTorrent, let status = manager.torrentStatus(for: record) else { return "—" }
        let peers = status.peers.map(String.init) ?? "—"
        let seeders = status.seeders.map(String.init) ?? "—"
        return "\(peers) / \(seeders)"
    }
    private func elapsedText(_ record: DownloadRecord) -> String {
        if record.isTorrent {
            guard [.downloading, .verifying, .seeding, .completed].contains(record.state),
                  let start = record.startedAt else { return "—" }
            if let completedAt = record.completedAt, record.state == .seeding || record.state == .completed {
                return formatDuration(completedAt.timeIntervalSince(start))
            }
            return formatDuration(Date().timeIntervalSince(start))
        }
        guard record.state == .downloading, let start = record.startedAt else { return "—" }
        return formatDuration(Date().timeIntervalSince(start))
    }
    private func etaText(_ record: DownloadRecord) -> String {
        if record.isTorrent {
            guard record.state == .downloading,
                  record.totalBytes > record.downloadedBytes,
                  let speed = manager.torrentStatus(for: record)?.downloadSpeed,
                  speed > 0 else { return "—" }
            return formatDuration(Double(record.totalBytes - record.downloadedBytes) / speed)
        }
        guard record.state == .downloading else { return "—" }
        guard record.totalBytes > 0, record.downloadedBytes < record.totalBytes, let start = record.startedAt else { return "—" }
        let elapsed = max(0.1, Date().timeIntervalSince(start)); let speed = Double(record.downloadedBytes) / elapsed
        guard speed > 0 else { return "—" }
        return formatDuration(Double(record.totalBytes - record.downloadedBytes) / speed)
    }
    private func formatDuration(_ seconds: TimeInterval) -> String { seconds < 60 ? String(format: "%02d:%02d", Int(seconds) / 60, Int(seconds) % 60) : String(format: "%02d:%02d:%02d", Int(seconds) / 3600, (Int(seconds) / 60) % 60, Int(seconds) % 60) }
    private func icon(_ name: String) -> String { ["All":"tray.full", "Downloading":"arrow.down.circle", "Queued":"clock", "Paused":"pause.circle", "Seeding":"arrow.up.circle", "Completed":"checkmark.circle", "Failed":"exclamationmark.circle", "Torrents":"link.circle" ][name] ?? "tray" }
    static var downloadsFolder: URL { DownloadPreferences.downloadFolder }

    private func exportCSV(_ csv: String) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "macfetch-analytics.csv"
        panel.allowedContentTypes = [.commaSeparatedText]
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            try? csv.data(using: .utf8)?.write(to: url)
        }
    }
}

struct DownloadGroup: Identifiable {
    let title: String
    let records: [DownloadRecord]
    var id: String { title.isEmpty ? "all" : title }
}

struct DownloadRow: View {
    @EnvironmentObject private var manager: DownloadManager; let record: DownloadRecord; @Binding var selected: DownloadRecord?
    var body: some View { HStack { Image(systemName: record.state == .completed ? "doc.fill" : record.state == .failed ? "exclamationmark.circle" : "arrow.down.doc").font(.title2).foregroundStyle(record.state == .failed ? Color.red : Color.accentColor); VStack(alignment: .leading) { Text(record.fileName).lineLimit(1).help(record.fileName); if record.state == .downloading || record.state == .queued || record.state == .paused { ProgressView(value: record.progress) }; Text("\(Int(record.progress * 100))% • \(record.state.label)").font(.caption).foregroundStyle(record.state == .failed ? Color.red : Color.secondary); if let errorMessage = record.errorMessage, record.state == .failed { Text(errorMessage).font(.caption2).foregroundStyle(Color.red).lineLimit(2) } }; Spacer(); if record.state == .downloading { Button("Pause", systemImage: "pause.fill") { manager.pause(record) }.buttonStyle(.borderless) } else if record.state == .paused || record.state == .queued { Button("Start", systemImage: "play.fill") { manager.start(record) }.buttonStyle(.borderless) } else if record.state == .failed { Button("Retry", systemImage: "arrow.clockwise") { manager.retry(record) }.buttonStyle(.borderless) } }.padding(.vertical, 6).contentShape(Rectangle()).onTapGesture { selected = record }.contextMenu { Button("Open") { manager.open(record) }; Button("Show in Finder") { manager.reveal(record) }; if record.state == .failed || record.state == .paused { Button("Retry") { manager.retry(record) } }; if record.state == .downloading { Button("Cancel", role: .destructive) { manager.cancel(record) } }; Button("Remove from list", role: .destructive) { manager.remove(record) } } }
}

struct AddDownloadView: View {
    @EnvironmentObject private var manager: DownloadManager; @Environment(\.dismiss) private var dismiss; @State private var text = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Add download").font(.title2)
            TextField("https://example.com/file.zip or magnet:?xt=…", text: $text)
            Button("Choose .torrent file…") {
                let panel = NSOpenPanel()
                panel.allowedContentTypes = [UTType(filenameExtension: "torrent") ?? .data]
                panel.allowsMultipleSelection = false
                panel.canChooseDirectories = false
                if panel.runModal() == .OK, let url = panel.url {
                    manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
                    dismiss()
                }
            }
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                Button("Download") { submit() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(24)
        .frame(width: 440)
    }

    private func submit() {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        if let url = URL(string: trimmed), let scheme = url.scheme?.lowercased(), ["http", "https", "magnet"].contains(scheme) {
            manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
            dismiss()
        } else if trimmed.hasSuffix(".torrent") {
            let url = URL(fileURLWithPath: trimmed)
            if FileManager.default.fileExists(atPath: url.path) {
                manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
                dismiss()
            }
        }
    }
}

struct CustomRateLimitView: View {
    @Environment(\.dismiss) private var dismiss
    let current: DownloadRateLimit
    let onSave: (DownloadRateLimit) -> Void
    @State private var value: String
    @State private var unit = "MB/sec"

    init(current: DownloadRateLimit, onSave: @escaping (DownloadRateLimit) -> Void) {
        self.current = current; self.onSave = onSave
        let bytes = current.bytesPerSecond ?? 1_000_000
        _value = State(initialValue: bytes >= 1_000_000 ? String(format: "%.2f", bytes / 1_000_000) : String(format: "%.0f", bytes / 1_000))
        _unit = State(initialValue: bytes >= 1_000_000 ? "MB/sec" : "KB/sec")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Custom rate limit").font(.title2.bold())
            HStack {
                TextField("1.00", text: $value).textFieldStyle(.roundedBorder)
                Picker("Unit", selection: $unit) { Text("KB/sec").tag("KB/sec"); Text("MB/sec").tag("MB/sec") }.labelsHidden()
            }
            HStack { Spacer(); Button("Cancel") { dismiss() }; Button("Save") { save() }.keyboardShortcut(.defaultAction) }
        }
        .padding(24)
        .frame(width: 320)
    }

    private func save() {
        guard let number = Double(value), number > 0 else { return }
        let limit = unit == "MB/sec" ? DownloadRateLimit.megabytes(max(0.01, number)) : DownloadRateLimit.kilobytes(max(1, number))
        onSave(limit); dismiss()
    }
}

struct DetailView: View {
    @EnvironmentObject private var manager: DownloadManager
    let record: DownloadRecord
    @State private var torrentFiles: [TorrentFileInfo] = []
    @State private var torrentFilesError: String?
    @State private var loadingTorrentFiles = false
    @State private var updatingTorrentFiles = false

    private var status: TorrentStatus? { manager.torrentStatus(for: record) }
    private var filesLoadKey: String { "\(record.id.uuidString)-\(record.stateRaw)-\(record.infoHash ?? "")" }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Label(record.fileName, systemImage: record.state == .failed ? "exclamationmark.circle" : record.isTorrent ? "link" : "arrow.down.doc").font(.title2)
            if record.state != .failed && record.state != .cancelled { ProgressView(value: record.progress) }
            HStack(alignment: .top) {
                metric("Progress", "\(Int(record.progress * 100))%")
                metric("Status", record.state.label)
                metric("Size", ByteCountFormatter.string(fromByteCount: max(record.totalBytes, record.downloadedBytes), countStyle: .file))
            }
            if record.isTorrent {
                VStack(alignment: .leading, spacing: 10) {
                    Text("BitTorrent").font(.headline)
                    HStack(alignment: .top) {
                        metric("Peers", optionalCount(status?.peers))
                        metric("Seeders", optionalCount(status?.seeders))
                        metric("Leechers", optionalCount(status?.leechers))
                    }
                    HStack(alignment: .top) {
                        metric("Upload Speed", uploadSpeedText(status))
                        metric("Ratio", status?.ratio.map { String(format: "%.2f", $0) } ?? "—")
                        metric("Uploaded", record.uploadedBytes > 0 ? ByteCountFormatter.string(fromByteCount: record.uploadedBytes, countStyle: .file) : "—")
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Info hash").font(.caption).foregroundStyle(.secondary)
                        Text(record.infoHash ?? "—").font(.caption.monospaced()).textSelection(.enabled)
                    }
                }
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Files").font(.headline)
                        Spacer()
                        if !torrentFiles.isEmpty {
                            Text("\(torrentFiles.filter(\.selected).count) / \(torrentFiles.count) selected")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    if loadingTorrentFiles { ProgressView().controlSize(.small) }
                    if let torrentFilesError {
                        Text(torrentFilesError).font(.caption).foregroundStyle(.red)
                    }
                    if !loadingTorrentFiles && torrentFilesError == nil && torrentFiles.isEmpty {
                        Text(record.infoHash == nil || record.state == .metadata || record.state == .queued
                             ? "Waiting for torrent metadata…"
                             : "No files available")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    ForEach(torrentFiles) { file in
                        Toggle(isOn: Binding(
                            get: { file.selected },
                            set: { newValue in updateTorrentFile(file, selected: newValue) }
                        )) {
                            HStack {
                                Text(file.path).font(.caption).lineLimit(1).help(file.path)
                                Spacer()
                                Text(ByteCountFormatter.string(fromByteCount: file.sizeBytes, countStyle: .file))
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .toggleStyle(.checkbox)
                        .disabled(updatingTorrentFiles || record.state == .failed || record.state == .cancelled)
                    }
                }
            }
            if let snapshot = manager.connectionStats[record.id], record.state == .downloading {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Connections").font(.headline)
                        Spacer()
                        Text("\(snapshot.activeConnections) active / \(snapshot.targetConnections) target").font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(snapshot.segments) { segment in
                        HStack(spacing: 8) {
                            ProgressView(value: segment.progress).frame(maxWidth: .infinity)
                            Text(ByteCountFormatter.string(fromByteCount: segment.completed, countStyle: .file)).font(.caption2).frame(width: 70, alignment: .trailing)
                            Circle().fill(segment.active ? .green : .secondary).frame(width: 6, height: 6)
                        }
                    }
                }
            }
            if let errorMessage = record.errorMessage, record.state == .failed { Text(errorMessage).font(.callout).foregroundStyle(.red).textSelection(.enabled) }
            Chart(Array(manager.speedSamples.enumerated()), id: \.offset) { item in LineMark(x: .value("Time", item.offset), y: .value("Speed", item.element)) }.frame(height: 180).chartYAxisLabel("Bytes/s")
            Spacer()
        }
        .padding()
        .task(id: filesLoadKey) { await loadTorrentFilesIfNeeded() }
    }

    private func metric(_ title: String, _ value: String) -> some View { VStack(alignment: .leading) { Text(title).font(.caption).foregroundStyle(.secondary); Text(value).font(.headline) } }

    private func optionalCount(_ value: Int?) -> String {
        value.map(String.init) ?? "—"
    }

    private func uploadSpeedText(_ status: TorrentStatus?) -> String {
        guard let speed = status?.uploadSpeed, speed > 0 else { return "—" }
        return ByteCountFormatter.string(fromByteCount: Int64(speed), countStyle: .file) + "/s"
    }

    @MainActor
    private func loadTorrentFilesIfNeeded() async {
        guard record.isTorrent,
              [.downloading, .verifying, .seeding, .completed, .paused].contains(record.state) else {
            torrentFiles = []
            torrentFilesError = nil
            return
        }
        loadingTorrentFiles = true
        torrentFilesError = nil
        do {
            torrentFiles = try await manager.loadTorrentFiles(record)
        } catch {
            torrentFiles = []
            torrentFilesError = error.localizedDescription
        }
        loadingTorrentFiles = false
    }

    @MainActor
    private func updateTorrentFile(_ file: TorrentFileInfo, selected: Bool) {
        guard !updatingTorrentFiles else { return }
        var next = torrentFiles
        guard let index = next.firstIndex(where: { $0.index == file.index }) else { return }
        let old = next[index]
        next[index] = TorrentFileInfo(
            index: old.index,
            path: old.path,
            sizeBytes: old.sizeBytes,
            downloadedBytes: old.downloadedBytes,
            selected: selected
        )
        let selectedIndices = next.filter(\.selected).map(\.index)
        guard !selectedIndices.isEmpty else { return }
        torrentFiles = next
        updatingTorrentFiles = true
        torrentFilesError = nil
        Task { @MainActor in
            do {
                try await manager.setTorrentFiles(record, selectedIndices: selectedIndices)
                if let refreshed = try? await manager.loadTorrentFiles(record) {
                    torrentFiles = refreshed
                }
            } catch {
                torrentFilesError = error.localizedDescription
                if let refreshed = try? await manager.loadTorrentFiles(record) {
                    torrentFiles = refreshed
                } else {
                    torrentFiles = next.map { $0.index == old.index ? old : $0 }
                }
            }
            updatingTorrentFiles = false
        }
    }
}

struct TorrentFileSelectView: View {
    @EnvironmentObject private var manager: DownloadManager
    @Environment(\.dismiss) private var dismiss
    let request: TorrentFileSelectionRequest
    @State private var files: [TorrentFileInfo]
    @State private var saving = false
    @State private var error: String?

    init(request: TorrentFileSelectionRequest) {
        self.request = request
        _files = State(initialValue: request.files)
    }

    private var selectedIndices: [Int] { files.filter(\.selected).map(\.index) }
    private var selectedSize: Int64 { files.reduce(0) { $0 + ($1.selected ? $1.sizeBytes : 0) } }
    private var totalSize: Int64 { files.reduce(0) { $0 + $1.sizeBytes } }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Select files").font(.title2.bold())
            Text("Choose which files to download for \(request.fileName).")
                .font(.callout)
                .foregroundStyle(.secondary)
            HStack {
                Text("\(files.filter(\.selected).count) of \(files.count) selected · \(ByteCountFormatter.string(fromByteCount: selectedSize, countStyle: .file)) of \(ByteCountFormatter.string(fromByteCount: totalSize, countStyle: .file))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("All") { files = files.map { clone($0, selected: true) } }
                Button("None") { files = files.map { clone($0, selected: false) } }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(files) { file in
                        Toggle(isOn: Binding(
                            get: { file.selected },
                            set: { newValue in toggle(file.index, selected: newValue) }
                        )) {
                            HStack {
                                Text(file.path).lineLimit(1).help(file.path)
                                Spacer()
                                Text(ByteCountFormatter.string(fromByteCount: file.sizeBytes, countStyle: .file))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .toggleStyle(.checkbox)
                    }
                }
                .padding(8)
            }
            .frame(minHeight: 220, maxHeight: 320)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
            if selectedIndices.isEmpty {
                Text("Select at least one file to download.").font(.caption).foregroundStyle(.orange)
            }
            if let error {
                Text(error).font(.caption).foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button("Cancel") {
                    manager.pendingTorrentFileSelection = nil
                    dismiss()
                }
                .disabled(saving)
                Button(saving ? "Saving…" : "Download Selected") { save() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(saving || selectedIndices.isEmpty)
            }
        }
        .padding(20)
        .frame(width: 520)
    }

    private func clone(_ file: TorrentFileInfo, selected: Bool) -> TorrentFileInfo {
        TorrentFileInfo(
            index: file.index,
            path: file.path,
            sizeBytes: file.sizeBytes,
            downloadedBytes: file.downloadedBytes,
            selected: selected
        )
    }

    private func toggle(_ index: Int, selected: Bool) {
        files = files.map { $0.index == index ? clone($0, selected: selected) : $0 }
    }

    private func save() {
        saving = true
        error = nil
        Task { @MainActor in
            do {
                try await manager.applyTorrentFileSelection(recordID: request.recordID, selectedIndices: selectedIndices)
                manager.pendingTorrentFileSelection = nil
                dismiss()
            } catch {
                self.error = error.localizedDescription
            }
            saving = false
        }
    }
}
