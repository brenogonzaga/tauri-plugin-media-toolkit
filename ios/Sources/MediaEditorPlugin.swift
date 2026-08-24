import AVFoundation
import AVKit
import MediaToolkitCore
import MobileCoreServices
import SwiftRs
import Tauri
import UIKit
import UniformTypeIdentifiers
import WebKit

// MARK: - Argument Classes

class GetMediaInfoArgs: Decodable {
    let filePath: String
}

class TrimConfig: Decodable {
    let inputPath: String
    let outputPath: String
    let startMs: Int64
    let endMs: Int64
    let format: String?
    let audioQuality: String?
    let videoQuality: String?
    let preserveQuality: Bool?
}

class ConvertConfig: Decodable {
    let inputPath: String
    let outputPath: String
    let format: String
    let audioQuality: String?
    let videoQuality: String?
}

class ExtractAudioConfig: Decodable {
    let inputPath: String
    let outputPath: String
    let format: String
    let audioQuality: String?
}

class PlayConfig: Decodable {
    let filePath: String
    let startMs: Int64?
    let volume: Float?
    let loopPlayback: Bool?
}

class SeekConfig: Decodable {
    let positionMs: Int64
}

class SetVolumeArgs: Decodable {
    let volume: Float
}

class CleanupCacheArgs: Decodable {
    let maxAgeHours: Int64?
}

class SetupEventRelayArgs: Decodable {
    let channel: Channel
}

// MARK: - Plugin Implementation

class MediaEditorPlugin: Plugin, UIDocumentPickerDelegate {
    private var audioPlayer: AVAudioPlayer?
    private var videoPlayer: AVPlayer?
    private var videoController: AVPlayerViewController?
    private var videoLooper: NSObjectProtocol?
    private var currentVolume: Float = 1.0
    private var isUsingVideoPlayer: Bool = false
    private var filePickerCompletion: ((URL?) -> Void)?
    private var eventChannel: Channel?

    /// Guards the player fields, which are touched from the IPC queue, the main
    /// queue (playback UI) and export completion handlers.
    private let stateLock = NSRecursiveLock()

    private struct ProgressRelayPayload: Encodable {
        let operation: String
        let progress: Int
    }

    override init() {
        super.init()
        NSLog("[MediaToolkit] plugin init (iOS \(UIDevice.current.systemVersion))")
    }

    @objc public func setupEventRelay(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(SetupEventRelayArgs.self)
        eventChannel = args.channel
        invoke.resolve()
    }

    // MARK: - Helpers

    private func withState<T>(_ body: () -> T) -> T {
        stateLock.lock()
        defer { stateLock.unlock() }
        return body()
    }

    private func onMain(_ body: @escaping () -> Void) {
        if Thread.isMainThread {
            body()
        } else {
            DispatchQueue.main.async(execute: body)
        }
    }

    /// A repeating progress ticker that does not need a run loop.
    ///
    /// Tauri runs plugin commands on a plain `DispatchQueue`, which has no run
    /// loop attached — so `Timer.scheduledTimer` was scheduled onto a run loop
    /// nobody spins and never fired once. Progress on iOS was silently dead.
    private func startProgressTimer(
        _ session: AVAssetExportSession,
        operation: String
    ) -> DispatchSourceTimer {
        let timer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
        timer.schedule(deadline: .now() + 0.1, repeating: 0.1)
        timer.setEventHandler { [weak self] in
            guard let self = self else { return }
            try? self.eventChannel?.send(
                ProgressRelayPayload(
                    operation: operation,
                    progress: Progress.percent(session.progress)
                )
            )
        }
        timer.resume()
        return timer
    }

    private func fileSize(at path: String) -> Int64 {
        (try? FileManager.default.attributesOfItem(atPath: path))?[.size] as? Int64 ?? 0
    }

    /// Where output goes when the caller gave a relative path.
    private var fallbackDirectory: String {
        cacheDirectory.path
    }

    /// The directory `selectMediaFile` copies into and `cleanupCache` empties.
    ///
    /// These used to disagree — cleanup pointed at a `media_editor_cache`
    /// folder nothing ever wrote to, so it always reported zero files deleted
    /// while the real cache grew without bound.
    private var cacheDirectory: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let dir = base.appendingPathComponent("media-toolkit", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private func runExport(
        _ invoke: Invoke,
        asset: AVAsset,
        plan: ExportPlan,
        outputPath: String,
        timeRange: CMTimeRange?,
        operation: String,
        durationMs: Int64,
        extraWarning: String? = nil
    ) {
        let outputUrl = URL(fileURLWithPath: outputPath)
        try? FileManager.default.createDirectory(
            at: outputUrl.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? FileManager.default.removeItem(at: outputUrl)

        guard let session = AVAssetExportSession(asset: asset, presetName: plan.preset) else {
            invoke.reject(
                "Failed to create an export session for \(plan.fileExtension)",
                code: ErrorCodes.exportFailed)
            return
        }

        guard session.supportedFileTypes.contains(plan.fileType) else {
            // Reaching the export with a preset that cannot write the requested
            // container just yields `.failed` with no useful message; saying so
            // up front is what turns it into an actionable error.
            invoke.reject(
                "iOS cannot write \(plan.fileExtension.uppercased()) from this source "
                    + "(the \(plan.preset) preset supports "
                    + "\(session.supportedFileTypes.map { $0.rawValue }.joined(separator: ", ")))",
                code: ErrorCodes.unsupportedFormat)
            return
        }

        session.outputURL = outputUrl
        session.outputFileType = plan.fileType
        if let timeRange = timeRange {
            session.timeRange = timeRange
        }

        let timer = startProgressTimer(session, operation: operation)

        session.exportAsynchronously {
            timer.cancel()

            switch session.status {
            case .completed:
                let size = self.fileSize(at: outputPath)
                guard FileManager.default.fileExists(atPath: outputPath), size > 0 else {
                    try? FileManager.default.removeItem(atPath: outputPath)
                    invoke.reject(
                        "The export produced no output at \(outputPath)",
                        code: ErrorCodes.exportFailed)
                    return
                }

                try? self.eventChannel?.send(
                    ProgressRelayPayload(operation: operation, progress: 100))

                var response: JsonObject = [
                    "success": true,
                    "outputPath": outputPath,
                    "durationMs": durationMs,
                    "fileSize": size,
                ]
                let warnings = [plan.warning, extraWarning].compactMap { $0 }
                if !warnings.isEmpty {
                    response["warning"] = warnings.joined(separator: " ")
                }
                invoke.resolve(response)

            case .cancelled:
                try? FileManager.default.removeItem(atPath: outputPath)
                invoke.reject("Export was cancelled", code: ErrorCodes.cancelled)

            default:
                try? FileManager.default.removeItem(atPath: outputPath)
                let message = session.error?.localizedDescription ?? "unknown error"
                invoke.reject("Export failed: \(message)", code: self.code(for: session.error))
            }
        }
    }

    private func code(for error: Error?) -> String {
        guard let error = error as NSError? else { return ErrorCodes.exportFailed }
        switch error.code {
        case NSFileWriteOutOfSpaceError: return ErrorCodes.insufficientStorage
        case NSFileWriteNoPermissionError, NSFileReadNoPermissionError:
            return ErrorCodes.permissionDenied
        case NSFileNoSuchFileError, NSFileReadNoSuchFileError: return ErrorCodes.fileNotFound
        default:
            return error.domain == AVFoundationErrorDomain
                ? ErrorCodes.unsupportedCodec : ErrorCodes.exportFailed
        }
    }

    private func requirePlan(
        _ invoke: Invoke, format: String, audioQuality: String?, videoQuality: String?,
        preserveQuality: Bool = false
    ) -> ExportPlan? {
        guard
            let plan = ExportSupport.plan(
                format: format, audioQuality: audioQuality, videoQuality: videoQuality,
                preserveQuality: preserveQuality)
        else {
            invoke.reject(
                "iOS cannot write '\(format)'. Supported here: \(ExportSupport.supportedList).",
                code: ErrorCodes.unsupportedFormat)
            return nil
        }
        return plan
    }

    private func requireInput(_ invoke: Invoke, _ path: String) -> AVAsset? {
        guard FileManager.default.fileExists(atPath: path) else {
            invoke.reject("Input file not found: \(path)", code: ErrorCodes.fileNotFound)
            return nil
        }
        return AVAsset(url: URL(fileURLWithPath: path))
    }

    private func durationMs(of asset: AVAsset) -> Int64 {
        let seconds = CMTimeGetSeconds(asset.duration)
        guard seconds.isFinite, seconds >= 0 else { return 0 }
        return Int64(seconds * 1000)
    }

    // MARK: - Media info

    @objc public func getMediaInfo(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(GetMediaInfoArgs.self)
        guard let asset = requireInput(invoke, args.filePath) else { return }

        let url = URL(fileURLWithPath: args.filePath)
        let size = fileSize(at: args.filePath)

        var result: JsonObject = [
            "path": args.filePath,
            "durationMs": durationMs(of: asset),
            "fileSize": size,
            "format": url.pathExtension.lowercased(),
        ]

        var mediaType = "unknown"
        let audioTracks = asset.tracks(withMediaType: .audio)
        let videoTracks = asset.tracks(withMediaType: .video)

        result["hasAudio"] = !audioTracks.isEmpty
        result["hasVideo"] = !videoTracks.isEmpty

        if let audioTrack = audioTracks.first {
            mediaType = "audio"
            if let descriptions = audioTrack.formatDescriptions as? [CMFormatDescription],
                let description = descriptions.first
            {
                if let basic = CMAudioFormatDescriptionGetStreamBasicDescription(description)?
                    .pointee
                {
                    result["sampleRate"] = Int(basic.mSampleRate)
                    result["channels"] = Int(basic.mChannelsPerFrame)
                }
                result["audioCodec"] = fourCCToString(
                    CMFormatDescriptionGetMediaSubType(description))
            }
            result["audioBitrate"] = Int(audioTrack.estimatedDataRate)
        }

        if let videoTrack = videoTracks.first {
            mediaType = "video"
            let size = videoTrack.naturalSize
            result["width"] = Int(abs(size.width))
            result["height"] = Int(abs(size.height))
            result["frameRate"] = Double(videoTrack.nominalFrameRate)
            result["videoBitrate"] = Int(videoTrack.estimatedDataRate)
            if let descriptions = videoTrack.formatDescriptions as? [CMFormatDescription],
                let description = descriptions.first
            {
                result["videoCodec"] = fourCCToString(
                    CMFormatDescriptionGetMediaSubType(description))
            }
        }

        result["mediaType"] = mediaType
        invoke.resolve(result)
    }

    // MARK: - Editing

    @objc public func trim(_ invoke: Invoke) throws {
        let config = try invoke.parseArgs(TrimConfig.self)
        guard let asset = requireInput(invoke, config.inputPath) else { return }

        let total = durationMs(of: asset)
        guard total > 0 else {
            invoke.reject(
                "Invalid or corrupted media file: cannot determine duration",
                code: ErrorCodes.unsupportedFormat)
            return
        }

        if let reason = TimeRange.reject(
            startMs: config.startMs, endMs: config.endMs, durationMs: total)
        {
            invoke.reject(reason, code: ErrorCodes.invalidTimeRange)
            return
        }

        let requestedFormat =
            config.format ?? URL(fileURLWithPath: config.inputPath).pathExtension
        // preserveQuality means "do not re-encode", which is what the passthrough
        // preset does — for audio as well as video. It was previously parsed and
        // then ignored, so an audio trim always re-encoded through AppleM4A.
        guard
            let plan = requirePlan(
                invoke, format: requestedFormat, audioQuality: config.audioQuality,
                videoQuality: config.videoQuality,
                preserveQuality: config.preserveQuality == true)
        else { return }

        let outputPath = OutputPath.resolve(
            config.outputPath, fileExtension: plan.fileExtension,
            fallbackDirectory: fallbackDirectory)

        let range = CMTimeRange(
            start: CMTime(value: config.startMs, timescale: 1000),
            end: CMTime(value: config.endMs, timescale: 1000))

        runExport(
            invoke, asset: asset, plan: plan, outputPath: outputPath, timeRange: range,
            operation: "trim", durationMs: config.endMs - config.startMs)
    }

    @objc public func convert(_ invoke: Invoke) throws {
        let config = try invoke.parseArgs(ConvertConfig.self)
        guard let asset = requireInput(invoke, config.inputPath) else { return }
        guard
            let plan = requirePlan(
                invoke, format: config.format, audioQuality: config.audioQuality,
                videoQuality: config.videoQuality)
        else { return }

        if ExportSupport.plan(format: config.format)?.fileType == .m4a,
            asset.tracks(withMediaType: .audio).isEmpty
        {
            invoke.reject("No audio track found in input file", code: ErrorCodes.noAudioTrack)
            return
        }

        let outputPath = OutputPath.resolve(
            config.outputPath, fileExtension: plan.fileExtension,
            fallbackDirectory: fallbackDirectory)

        runExport(
            invoke, asset: asset, plan: plan, outputPath: outputPath, timeRange: nil,
            operation: "convert", durationMs: durationMs(of: asset))
    }

    @objc public func extractAudio(_ invoke: Invoke) throws {
        let config = try invoke.parseArgs(ExtractAudioConfig.self)
        guard let asset = requireInput(invoke, config.inputPath) else { return }

        guard !asset.tracks(withMediaType: .audio).isEmpty else {
            invoke.reject("No audio track found in input file", code: ErrorCodes.noAudioTrack)
            return
        }
        guard
            let plan = requirePlan(
                invoke, format: config.format, audioQuality: config.audioQuality,
                videoQuality: nil)
        else { return }

        let outputPath = OutputPath.resolve(
            config.outputPath, fileExtension: plan.fileExtension,
            fallbackDirectory: fallbackDirectory)

        runExport(
            invoke, asset: asset, plan: plan, outputPath: outputPath, timeRange: nil,
            operation: "extractAudio", durationMs: durationMs(of: asset))
    }

    // MARK: - Playback

    @objc public func play(_ invoke: Invoke) throws {
        let config = try invoke.parseArgs(PlayConfig.self)

        guard FileManager.default.fileExists(atPath: config.filePath) else {
            invoke.reject("File not found: \(config.filePath)", code: ErrorCodes.fileNotFound)
            return
        }

        let url = URL(fileURLWithPath: config.filePath)
        let asset = AVAsset(url: url)
        let hasVideo = !asset.tracks(withMediaType: .video).isEmpty
        let volume = (config.volume ?? currentVolume).clampedVolume
        let startSeconds = Double(max(config.startMs ?? 0, 0)) / 1000.0
        let loop = config.loopPlayback == true

        // Without an active playback session the audio is silenced by the ring
        // switch, which looks exactly like a broken plugin.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default)
        try? AVAudioSession.sharedInstance().setActive(true)

        stopPlayback()

        if hasVideo {
            onMain { [weak self] in
                guard let self = self else { return }
                let player = AVPlayer(url: url)
                player.volume = volume
                if startSeconds > 0 {
                    player.seek(to: CMTime(seconds: startSeconds, preferredTimescale: 1000))
                }

                // An AVPlayer with no layer decodes audio only, so video
                // playback looked silently broken. AVPlayerViewController gives
                // it a surface and the standard transport controls.
                let controller = AVPlayerViewController()
                controller.player = player

                if loop {
                    self.videoLooper = NotificationCenter.default.addObserver(
                        forName: .AVPlayerItemDidPlayToEndTime,
                        object: player.currentItem, queue: .main
                    ) { [weak player] _ in
                        player?.seek(to: .zero)
                        player?.play()
                    }
                }

                self.withState {
                    self.videoPlayer = player
                    self.videoController = controller
                    self.isUsingVideoPlayer = true
                    self.currentVolume = volume
                }

                if let host = Self.topViewController() {
                    host.present(controller, animated: true) { player.play() }
                } else {
                    player.play()
                }
                invoke.resolve()
            }
            return
        }

        do {
            let player = try AVAudioPlayer(contentsOf: url)
            player.volume = volume
            player.numberOfLoops = loop ? -1 : 0
            if startSeconds > 0 {
                player.currentTime = min(startSeconds, player.duration)
            }
            player.play()
            withState {
                audioPlayer = player
                isUsingVideoPlayer = false
                currentVolume = volume
            }
            invoke.resolve()
        } catch {
            invoke.reject(
                "Failed to play audio: \(error.localizedDescription)",
                code: ErrorCodes.playbackError)
        }
    }

    @objc public func pause(_ invoke: Invoke) throws {
        let handled = withState { () -> Bool in
            if isUsingVideoPlayer, let player = videoPlayer {
                player.pause()
                return true
            }
            if let player = audioPlayer {
                player.pause()
                return true
            }
            return false
        }
        guard handled else {
            invoke.reject("Nothing is playing", code: ErrorCodes.noMediaLoaded)
            return
        }
        invoke.resolve()
    }

    @objc public func resume(_ invoke: Invoke) throws {
        let handled = withState { () -> Bool in
            if isUsingVideoPlayer, let player = videoPlayer {
                player.play()
                return true
            }
            if let player = audioPlayer {
                player.play()
                return true
            }
            return false
        }
        guard handled else {
            invoke.reject("Nothing is playing", code: ErrorCodes.noMediaLoaded)
            return
        }
        invoke.resolve()
    }

    @objc public func stop(_ invoke: Invoke) throws {
        stopPlayback()
        invoke.resolve()
    }

    @objc public func seek(_ invoke: Invoke) throws {
        let config = try invoke.parseArgs(SeekConfig.self)
        let position = max(config.positionMs, 0)

        let handled = withState { () -> Bool in
            if isUsingVideoPlayer, let player = videoPlayer {
                player.seek(to: CMTime(value: position, timescale: 1000))
                return true
            }
            if let player = audioPlayer {
                player.currentTime = min(Double(position) / 1000.0, player.duration)
                return true
            }
            return false
        }
        guard handled else {
            invoke.reject("Nothing is playing", code: ErrorCodes.noMediaLoaded)
            return
        }
        invoke.resolve()
    }

    @objc public func getPlaybackStatus(_ invoke: Invoke) throws {
        let payload = withState { () -> JsonObject in
            var isPlaying = false
            var isPaused = false
            var positionMs: Int64 = 0
            var totalMs: Int64 = 0
            var filePath: String?

            if isUsingVideoPlayer, let player = videoPlayer {
                isPlaying = player.rate > 0
                let current = CMTimeGetSeconds(player.currentTime())
                if current.isFinite, current >= 0 { positionMs = Int64(current * 1000) }
                if let duration = player.currentItem?.duration {
                    let seconds = CMTimeGetSeconds(duration)
                    if seconds.isFinite, seconds >= 0 { totalMs = Int64(seconds * 1000) }
                }
                isPaused = !isPlaying && positionMs > 0
                filePath = (player.currentItem?.asset as? AVURLAsset)?.url.path
            } else if let player = audioPlayer {
                isPlaying = player.isPlaying
                if player.currentTime.isFinite, player.currentTime >= 0 {
                    positionMs = Int64(player.currentTime * 1000)
                }
                if player.duration.isFinite, player.duration >= 0 {
                    totalMs = Int64(player.duration * 1000)
                }
                isPaused = !isPlaying && positionMs > 0
                filePath = player.url?.path
            }

            var payload: JsonObject = [
                "isPlaying": isPlaying,
                "isPaused": isPaused,
                "currentPositionMs": positionMs,
                "durationMs": totalMs,
                "volume": currentVolume,
            ]
            if let filePath = filePath { payload["filePath"] = filePath }
            return payload
        }
        invoke.resolve(payload)
    }

    @objc public func setVolume(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(SetVolumeArgs.self)
        withState {
            currentVolume = args.volume.clampedVolume
            if isUsingVideoPlayer {
                videoPlayer?.volume = currentVolume
            } else {
                audioPlayer?.volume = currentVolume
            }
        }
        invoke.resolve()
    }

    private func stopPlayback() {
        let controller: AVPlayerViewController? = withState {
            audioPlayer?.stop()
            audioPlayer = nil
            videoPlayer?.pause()
            videoPlayer = nil
            if let looper = videoLooper {
                NotificationCenter.default.removeObserver(looper)
                videoLooper = nil
            }
            // Leaving this set made every later pause/resume/seek take the
            // video branch and silently no-op after a stop.
            isUsingVideoPlayer = false
            let controller = videoController
            videoController = nil
            return controller
        }

        if let controller = controller {
            onMain { controller.dismiss(animated: true) }
        }
    }

    // MARK: - Helper Methods

    private static func topViewController() -> UIViewController? {
        var root: UIViewController?
        if #available(iOS 15.0, *) {
            root =
                UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .flatMap { $0.windows }
                .first { $0.isKeyWindow }?
                .rootViewController
        } else {
            root = UIApplication.shared.windows.first?.rootViewController
        }
        guard var top = root else { return nil }
        while let presented = top.presentedViewController {
            top = presented
        }
        return top
    }

    private func fourCCToString(_ fourCC: FourCharCode) -> String {
        let bytes = [
            UInt8((fourCC >> 24) & 0xFF), UInt8((fourCC >> 16) & 0xFF),
            UInt8((fourCC >> 8) & 0xFF), UInt8(fourCC & 0xFF),
        ]
        return String(decoding: bytes, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: - Native File Picker

    @objc public func selectMediaFile(_ invoke: Invoke) throws {
        onMain { [weak self] in
            guard let self = self else {
                invoke.reject("Plugin instance not available", code: ErrorCodes.playbackError)
                return
            }

            let picker: UIDocumentPickerViewController
            if #available(iOS 14.0, *) {
                picker = UIDocumentPickerViewController(forOpeningContentTypes: [
                    .movie, .audio, .video,
                ])
            } else {
                picker = UIDocumentPickerViewController(
                    documentTypes: [
                        kUTTypeMovie as String, kUTTypeAudio as String, kUTTypeVideo as String,
                    ], in: .import)
            }

            picker.delegate = self
            picker.allowsMultipleSelection = false

            self.filePickerCompletion = { [weak self] url in
                defer { self?.filePickerCompletion = nil }
                guard let self = self, let url = url else {
                    invoke.reject("File selection cancelled", code: ErrorCodes.fileNotFound)
                    return
                }

                // Copying can take a while for a large video, so it must not
                // sit on the main queue that is dismissing the picker.
                DispatchQueue.global(qos: .userInitiated).async {
                    let accessing = url.startAccessingSecurityScopedResource()
                    defer { if accessing { url.stopAccessingSecurityScopedResource() } }

                    // The name is qualified so two picks with the same display
                    // name do not overwrite each other in the cache.
                    let unique = String(abs(url.absoluteString.hashValue), radix: 16)
                    let base = url.deletingPathExtension().lastPathComponent
                    let ext = url.pathExtension
                    let name = ext.isEmpty ? "\(base)_\(unique)" : "\(base)_\(unique).\(ext)"
                    let destination = self.cacheDirectory.appendingPathComponent(name)

                    do {
                        if FileManager.default.fileExists(atPath: destination.path) {
                            try FileManager.default.removeItem(at: destination)
                        }
                        try FileManager.default.copyItem(at: url, to: destination)
                        invoke.resolve(["success": true, "filePath": destination.path])
                    } catch {
                        invoke.reject(
                            "Failed to copy file: \(error.localizedDescription)",
                            code: self.code(for: error))
                    }
                }
            }

            guard let host = Self.topViewController() else {
                invoke.reject("No root view controller available", code: ErrorCodes.playbackError)
                return
            }
            host.present(picker, animated: true)
        }
    }

    public func documentPicker(
        _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
    ) {
        filePickerCompletion?(urls.first)
    }

    public func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        filePickerCompletion?(nil)
    }

    // MARK: - Permissions

    @objc public func checkPermission(_ invoke: Invoke) throws {
        // Document-picker access needs no authorization on iOS.
        invoke.resolve(["granted": true, "canRequest": false])
    }

    @objc public func requestPermission(_ invoke: Invoke) throws {
        invoke.resolve(["granted": true, "canRequest": false])
    }

    // MARK: - Cache Management

    @objc public func cleanupCache(_ invoke: Invoke) throws {
        let args = try? invoke.parseArgs(CleanupCacheArgs.self)
        // Same retention semantics as desktop, rather than wiping everything:
        // a file the caller just picked must survive a cleanup call.
        let maxAge = TimeInterval(max(args?.maxAgeHours ?? 24, 0) * 3600)
        let cutoff = Date().addingTimeInterval(-maxAge)

        let directory = cacheDirectory
        var filesDeleted = 0
        var bytesFreed: Int64 = 0

        let contents =
            (try? FileManager.default.contentsOfDirectory(
                at: directory, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []

        for file in contents {
            let modified = (try? file.resourceValues(forKeys: [.contentModificationDateKey]))?
                .contentModificationDate ?? .distantPast
            guard modified < cutoff else { continue }

            let size = fileSize(at: file.path)
            if (try? FileManager.default.removeItem(at: file)) != nil {
                filesDeleted += 1
                bytesFreed += size
            }
        }

        invoke.resolve([
            "success": true,
            "filesDeleted": filesDeleted,
            "bytesFreed": bytesFreed,
        ])
    }
}

extension Float {
    fileprivate var clampedVolume: Float { min(max(self, 0), 1) }
}

@_cdecl("init_plugin_media_editor")
func initPlugin() -> Plugin {
    return MediaEditorPlugin()
}
