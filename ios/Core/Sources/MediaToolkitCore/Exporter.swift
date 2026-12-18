import AVFoundation
import Foundation

/// Writes trimmed or converted copies of media files, one at a time.
public final class Exporter {
    public struct Job {
        public var operation: String
        public var input: String
        public var output: String
        /// Defaults to the format of the input.
        public var format: String?
        /// Milliseconds; nil keeps everything.
        public var range: (start: Int64, end: Int64)?
        public var videoQuality: String?
        public var preserveQuality = false
        public var audioOnly = false

        public init(operation: String, input: String, output: String, format: String?) {
            self.operation = operation
            self.input = input
            self.output = output
            self.format = format
        }
    }

    public struct Output: Encodable {
        public let success = true
        public let outputPath: String
        public let durationMs: Int64
        public let fileSize: Int64
        public let warning: String?
    }

    private final class Export {
        let operation: String
        var session: AVAssetExportSession?
        var isCancelled = false

        init(_ operation: String) { self.operation = operation }
    }

    private let onProgress: (_ operation: String, _ percent: Int) -> Void
    private let queue = DispatchQueue(label: "media-toolkit.export")
    private let progressQueue = DispatchQueue(label: "media-toolkit.progress")
    private let lock = NSLock()
    private var running: Export?

    public init(onProgress: @escaping (_ operation: String, _ percent: Int) -> Void) {
        self.onProgress = onProgress
    }

    public func run(_ job: Job, completion: @escaping (Result<Output, ToolkitError>) -> Void) {
        let export = Export(job.operation)
        let busyWith: String? = locked {
            guard running == nil else { return running?.operation }
            running = export
            return nil
        }
        if let busyWith = busyWith {
            let message = "Another operation (\(busyWith)) is already running; cancel it first"
            return completion(.failure(ToolkitError(ErrorCodes.exportFailed, message)))
        }
        queue.async {
            let result = Result { try self.write(job, export) }.mapError { ToolkitError($0) }
            self.locked { self.running = nil }
            completion(result)
        }
    }

    public func cancel() throws {
        try locked {
            guard let export = running else {
                throw ToolkitError(ErrorCodes.noMediaLoaded, "Nothing to cancel")
            }
            export.isCancelled = true
            export.session?.cancelExport()
        }
    }

    private func write(_ job: Job, _ export: Export) throws -> Output {
        let source = try MediaFile.open(job.input)
        let format = (job.format ?? source.url.pathExtension).lowercased()
        let plan = try ExportPlan(
            format: format, videoQuality: job.videoQuality, preserveQuality: job.preserveQuality)
        if let range = job.range {
            try TimeRange.check(
                startMs: range.start, endMs: range.end, durationMs: source.durationMs)
        }
        if (job.audioOnly || plan.isAudioOnly) && source.tracks(withMediaType: .audio).isEmpty {
            throw ToolkitError(ErrorCodes.noAudioTrack, "No audio track found in \(job.input)")
        }

        let asset = job.audioOnly ? try soundOf(source) : source
        guard let preset = plan.presets.first(where: { canExport(asset, $0, plan.fileType) }),
            let session = AVAssetExportSession(asset: asset, presetName: preset)
        else {
            let codecs = source.tracks.compactMap { $0.codec }.joined(separator: " and ")
            throw ToolkitError(
                ErrorCodes.unsupportedCodec,
                "iOS cannot write \(plan.fileExtension.uppercased()) from \(codecs)")
        }

        let output = URL(
            fileURLWithPath: OutputNaming.withExtension(
                job.output, requested: format, actual: plan.fileExtension))
        let partial = OutputNaming.partial(output)
        try FileManager.default.createDirectory(
            at: output.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? FileManager.default.removeItem(at: partial)
        defer { try? FileManager.default.removeItem(at: partial) }

        session.outputURL = partial
        session.outputFileType = plan.fileType
        if let range = job.range {
            session.timeRange = CMTimeRange(
                start: CMTime(value: range.start, timescale: 1000),
                end: CMTime(value: range.end, timescale: 1000))
        }
        try perform(session, for: export)

        // Takes the place of an existing file, which may well be the input.
        guard rename(partial.path, output.path) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        onProgress(job.operation, 100)

        let reencoded = preset != plan.presets.first
            ? "\(plan.fileExtension.uppercased()) cannot hold the source as it is, "
                + "so it was re-encoded."
            : nil
        let warnings = [plan.warning, reencoded].compactMap { $0 }
        return Output(
            outputPath: output.path,
            durationMs: AVURLAsset(url: output).durationMs,
            fileSize: MediaFile.size(output),
            warning: warnings.isEmpty ? nil : warnings.joined(separator: " "))
    }

    /// Runs the session to its end, however that comes about.
    private func perform(_ session: AVAssetExportSession, for export: Export) throws {
        var last = 0
        let timer = DispatchSource.makeTimerSource(queue: progressQueue)
        timer.schedule(deadline: .now() + 0.1, repeating: 0.1)
        timer.setEventHandler { [onProgress] in
            // 100 is for the file being in place.
            let percent = min(Int(session.progress * 100), 99)
            guard percent > last else { return }
            last = percent
            onProgress(export.operation, percent)
        }
        timer.resume()
        wait { done in
            locked {
                if export.isCancelled { return done() }
                export.session = session
                session.exportAsynchronously(completionHandler: done)
            }
        }
        progressQueue.sync { timer.cancel() }

        if locked({ export.isCancelled }) {
            throw ToolkitError(ErrorCodes.cancelled, "Export was cancelled")
        }
        if session.status != .completed {
            throw session.error
                ?? ToolkitError(ErrorCodes.exportFailed, "Export ended as \(session.status.rawValue)")
        }
    }

    /// Video containers would otherwise take the picture along.
    private func soundOf(_ source: AVAsset) throws -> AVAsset {
        let sound = AVMutableComposition()
        for track in source.tracks(withMediaType: .audio) {
            try sound.addMutableTrack(
                withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid
            )?.insertTimeRange(track.timeRange, of: track, at: track.timeRange.start)
        }
        return sound
    }

    private func canExport(_ asset: AVAsset, _ preset: String, _ type: AVFileType) -> Bool {
        var compatible = false
        wait { done in
            AVAssetExportSession.determineCompatibility(
                ofExportPreset: preset, with: asset, outputFileType: type
            ) {
                compatible = $0
                done()
            }
        }
        return compatible
    }

    private func wait(for start: (@escaping () -> Void) -> Void) {
        let done = DispatchSemaphore(value: 0)
        start { done.signal() }
        done.wait()
    }

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }
}
