import SwiftUI
import UniformTypeIdentifiers

struct AddDownloadView: View {
    let manager: DownloadManager
    @Environment(\.dismiss) private var dismiss

    @State private var text: String
    @State private var youtube: YouTubeVideoInfo?
    @State private var selectedFormatID: String?
    @State private var isAnalyzing = false
    @State private var isInstallingTool = false
    @State private var toolAvailable = YouTubeService.shared.isToolAvailable
    @State private var showingToolPrompt = false
    @State private var alert: DownloadAlert?
    @State private var analyzeTask: Task<Void, Never>?
    @State private var analysisToken = UUID()

    init(manager: DownloadManager, initialText: String = "") {
        self.manager = manager
        _text = State(initialValue: initialText)
    }

    private var trimmedText: String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var parsedURL: URL? {
        URL(string: trimmedText)
    }

    private var isYouTubeHost: Bool {
        parsedURL.map(YouTubeURLParser.isYouTubeURL) ?? false
    }

    private var isYouTubeVideo: Bool {
        parsedURL.flatMap(YouTubeURLParser.videoID) != nil
    }

    private var selectedFormat: YouTubeFormatOption? {
        guard let youtube else { return nil }
        return youtube.formats.first { $0.id == selectedFormatID } ?? youtube.defaultFormat
    }

    private var primaryButtonTitle: String {
        if youtube != nil, let selectedFormat { return "Download \(selectedFormat.title)" }
        if isYouTubeVideo { return "Analyze" }
        return "Download"
    }

    private var primaryDisabled: Bool {
        isAnalyzing || isInstallingTool || trimmedText.isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .firstTextBaseline) {
                Text("Add download").font(.title2.bold())
                Spacer()
                if youtube != nil {
                    Button("Change link") { resetYouTube() }
                        .buttonStyle(.link)
                }
            }

            HStack(spacing: 8) {
                TextField("Paste a URL, YouTube link, magnet link, or .torrent path", text: $text)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { primaryAction() }
                    .onChange(of: text) { _, newValue in scheduleAnalysis(for: newValue) }

                if isYouTubeVideo {
                    Button {
                        Task { await analyzeVideo() }
                    } label: {
                        if isAnalyzing {
                            ProgressView().controlSize(.small)
                        } else {
                            Text("Analyze")
                        }
                    }
                    .disabled(isAnalyzing || isInstallingTool || trimmedText.isEmpty)
                }
            }

            if youtube == nil {
                HStack(spacing: 10) {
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
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Text("Supports direct files, YouTube videos, magnet links, and .torrent files.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }

            if isYouTubeHost && !toolAvailable {
                toolBanner
            }

            if isInstallingTool {
                statusRow("Installing YouTube support (about 30 MB)…")
            }

            if isAnalyzing && youtube == nil {
                statusRow("Reading video information…")
            }

            if let youtube {
                YouTubeInfoView(info: youtube, selectedFormatID: $selectedFormatID)
            } else if isYouTubeVideo && !isAnalyzing && toolAvailable {
                Text("Paste a YouTube link to see its available resolutions and audio-only options.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }

            HStack(alignment: .center) {
                if let selectedFormat, youtube != nil {
                    Text("\(selectedFormat.title) • \(selectedFormat.subtitle)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                } else {
                    Text("Saves to \(ContentView.downloadsFolder.path)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer()
                Button("Cancel") { dismiss() }
                Button(primaryButtonTitle) { primaryAction() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(primaryDisabled)
            }
        }
        .padding(24)
        .frame(width: youtube == nil ? 580 : 700)
        .onAppear {
            toolAvailable = YouTubeService.shared.isToolAvailable
            if isYouTubeVideo && youtube == nil {
                scheduleAnalysis(for: text, delay: 200)
            }
        }
        .onDisappear { analyzeTask?.cancel() }
        .alert("YouTube support needed", isPresented: $showingToolPrompt) {
            Button("Install YouTube Support") { installTool() }
            Button("Cancel", role: .cancel) { }
        } message: {
            Text("MacFetch uses yt-dlp, a small open-source tool, to read and download YouTube videos. It will be downloaded from GitHub once (about 30 MB) and stored in Application Support.")
        }
        .alert(item: $alert) { alert in
            Alert(
                title: Text(alert.title),
                message: Text(alert.message),
                dismissButton: .default(Text("OK"))
            )
        }
    }

    private var toolBanner: some View {
        HStack(spacing: 12) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            VStack(alignment: .leading, spacing: 2) {
                Text("YouTube support isn't installed")
                    .font(.callout.weight(.medium))
                Text("MacFetch uses yt-dlp (open source) to read YouTube links. It downloads from GitHub once, about 30 MB.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button("Install…") { showingToolPrompt = true }
                .disabled(isInstallingTool)
        }
        .padding(10)
        .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
    }

    private func statusRow(_ message: String) -> some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(message)
                .font(.callout)
                .foregroundStyle(.secondary)
        }
    }

    private func primaryAction() {
        if youtube != nil, let selectedFormat, let youtube {
            guard manager.addYouTube(info: youtube, format: selectedFormat, destinationFolder: ContentView.downloadsFolder) != nil else {
                alert = DownloadAlert(
                    title: "Already in the download list",
                    message: "This video is already being downloaded in \(selectedFormat.title). Choose a different resolution or remove the existing download first."
                )
                return
            }
            dismiss()
            return
        }

        if isYouTubeHost {
            guard isYouTubeVideo else {
                showInvalidYouTubeLink()
                return
            }
            toolAvailable = YouTubeService.shared.isToolAvailable
            guard toolAvailable else {
                showingToolPrompt = true
                return
            }
            Task { await analyzeVideo() }
            return
        }

        if let url = parsedURL, url.scheme?.lowercased() == "magnet" {
            manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
            dismiss()
            return
        }

        if trimmedText.lowercased().hasSuffix(".torrent") {
            let localURL = URL(fileURLWithPath: trimmedText)
            if FileManager.default.fileExists(atPath: localURL.path) {
                manager.add(url: localURL, destinationFolder: ContentView.downloadsFolder)
                dismiss()
                return
            }
        }

        guard let url = parsedURL,
              let scheme = url.scheme?.lowercased(),
              ["http", "https"].contains(scheme),
              url.host != nil else {
            alert = DownloadAlert(
                title: "Invalid link",
                message: "Enter a valid http(s) URL, YouTube video link, magnet link, or .torrent file path."
            )
            return
        }
        manager.add(url: url, destinationFolder: ContentView.downloadsFolder)
        dismiss()
    }

    private func scheduleAnalysis(for value: String, delay: Int = 450) {
        analyzeTask?.cancel()
        analysisToken = UUID()

        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if let youtube, youtube.webpageURL.absoluteString != trimmed {
            resetYouTube()
        }

        guard let url = URL(string: trimmed), YouTubeURLParser.videoID(from: url) != nil else { return }
        guard toolAvailable else { return }

        analyzeTask = Task {
            try? await Task.sleep(for: .milliseconds(delay))
            guard !Task.isCancelled else { return }
            await analyzeVideo()
        }
    }

    @MainActor
    private func analyzeVideo() async {
        guard !isInstallingTool else { return }
        guard let url = parsedURL else { return }
        guard YouTubeURLParser.isYouTubeURL(url) else {
            alert = DownloadAlert(title: "Invalid YouTube link", message: "Enter a YouTube watch, Shorts, live, or youtu.be link.")
            return
        }
        guard YouTubeURLParser.videoID(from: url) != nil else {
            showInvalidYouTubeLink()
            return
        }
        toolAvailable = YouTubeService.shared.isToolAvailable
        guard toolAvailable else {
            showingToolPrompt = true
            return
        }

        let token = UUID()
        analysisToken = token
        isAnalyzing = true
        defer {
            if analysisToken == token { isAnalyzing = false }
        }

        do {
            let info = try await YouTubeService.shared.fetchInfo(for: url)
            guard !Task.isCancelled, analysisToken == token else { return }
            youtube = info
            selectedFormatID = info.defaultFormat?.id
            toolAvailable = true
        } catch is CancellationError {
            return
        } catch let error as YouTubeError {
            guard !Task.isCancelled, analysisToken == token else { return }
            if case .toolUnavailable = error {
                toolAvailable = false
                showingToolPrompt = true
            } else {
                alert = DownloadAlert(error)
            }
        } catch {
            guard !Task.isCancelled, analysisToken == token else { return }
            alert = DownloadAlert(title: "Unable to read this video", message: error.localizedDescription)
        }
    }

    private func installTool() {
        guard !isInstallingTool else { return }
        isInstallingTool = true

        Task {
            do {
                _ = try await YouTubeService.shared.installTool()
                toolAvailable = true
                isInstallingTool = false
                await analyzeVideo()
            } catch let error as YouTubeError {
                isInstallingTool = false
                alert = DownloadAlert(error)
            } catch {
                isInstallingTool = false
                alert = DownloadAlert(title: "YouTube support unavailable", message: error.localizedDescription)
            }
        }
    }

    private func resetYouTube() {
        youtube = nil
        selectedFormatID = nil
    }

    private func showInvalidYouTubeLink() {
        alert = DownloadAlert(
            title: "Invalid YouTube link",
            message: "This link doesn't point to a single video. Paste a watch, Shorts, live, or youtu.be link."
        )
    }
}

private struct YouTubeInfoView: View {
    let info: YouTubeVideoInfo
    @Binding var selectedFormatID: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                AsyncImage(url: info.thumbnailURL) { phase in
                    switch phase {
                    case .success(let image):
                        image.resizable().aspectRatio(contentMode: .fill)
                    default:
                        ZStack {
                            Color.secondary.opacity(0.12)
                            Image(systemName: "play.rectangle")
                                .font(.title2)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .frame(width: 150, height: 84)
                .clipShape(RoundedRectangle(cornerRadius: 8))

                VStack(alignment: .leading, spacing: 4) {
                    Text(info.title)
                        .font(.headline)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 6) {
                        Label("YouTube", systemImage: "play.rectangle.fill")
                        if let channel = info.channel {
                            Text("•")
                            Text(channel).lineLimit(1)
                        }
                        if let duration = info.duration {
                            Text("•")
                            Text(formatDuration(duration))
                        }
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    Text("\(info.videoFormats.count) video • \(info.audioFormats.count) audio options")
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }
            }

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if !info.videoFormats.isEmpty {
                        sectionHeader("Video")
                        ForEach(info.videoFormats) { format in
                            formatButton(format)
                        }
                    }
                    if !info.audioFormats.isEmpty {
                        sectionHeader("Audio only")
                        ForEach(info.audioFormats) { format in
                            formatButton(format)
                        }
                    }
                }
                .padding(4)
            }
            .frame(height: 220)
            .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.separator))

            if let notice = info.notice {
                Label(notice, systemImage: "info.circle")
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func sectionHeader(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.caption2.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 8)
            .padding(.top, 8)
            .padding(.bottom, 3)
    }

    private func formatButton(_ format: YouTubeFormatOption) -> some View {
        let isSelected = selectedFormatID == format.id
        return Button {
            selectedFormatID = format.id
        } label: {
            HStack(spacing: 10) {
                Image(systemName: isSelected ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(isSelected ? Color.accentColor : Color.secondary)
                VStack(alignment: .leading, spacing: 1) {
                    Text(format.title)
                        .fontWeight(.medium)
                    Text(format.subtitle)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if let size = format.estimatedBytes {
                    Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
            .background(
                isSelected ? Color.accentColor.opacity(0.12) : Color.clear,
                in: RoundedRectangle(cornerRadius: 6)
            )
        }
        .buttonStyle(.plain)
    }

    private func formatDuration(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded()))
        let hours = total / 3600
        let minutes = (total % 3600) / 60
        let secs = total % 60
        if hours > 0 {
            return String(format: "%d:%02d:%02d", hours, minutes, secs)
        }
        return String(format: "%d:%02d", minutes, secs)
    }
}

private struct DownloadAlert: Identifiable {
    let id = UUID()
    let title: String
    let message: String

    init(title: String, message: String) {
        self.title = title
        self.message = message
    }

    init(_ error: YouTubeError) {
        title = error.alertTitle
        message = error.localizedDescription
    }
}
