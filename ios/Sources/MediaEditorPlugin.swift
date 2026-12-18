import MediaToolkitCore
import SwiftRs
import Tauri
import UIKit

private struct SetupEventRelayArgs: Decodable {
    let channel: Channel
}

private struct FileArgs: Decodable {
    let filePath: String
}

private struct ExportArgs: Decodable {
    let inputPath: String
    let outputPath: String
    let format: String?
    let videoQuality: String?
    // Only `trim` sends these.
    let startMs: Int64?
    let endMs: Int64?
    let preserveQuality: Bool?
}

private struct PlayArgs: Decodable {
    let filePath: String
    let startMs: Int64?
    let volume: Float?
    let loopPlayback: Bool?
}

private struct SeekArgs: Decodable {
    let positionMs: Int64
}

private struct SetVolumeArgs: Decodable {
    let volume: Float
}

private struct SelectMediaFileArgs: Decodable {
    let cacheDir: String
}

class MediaEditorPlugin: Plugin {
    private var relay: Channel?
    private let picker = MediaPicker()
    private lazy var exporter = Exporter { [weak self] operation, percent in
        self?.emit("progress", ["operation": operation, "progress": percent])
    }
    private lazy var playback = Playback { [weak self] source in
        self?.emit("playback-ended", ["filePath": source])
    }

    // MARK: - Events

    @objc public func setupEventRelay(_ invoke: Invoke) throws {
        relay = try invoke.parseArgs(SetupEventRelayArgs.self).channel
        invoke.resolve()
    }

    /// Rust turns this into the app event `media-toolkit://<event>`.
    private func emit(_ event: String, _ payload: JsonObject) {
        relay?.send(["event": event, "payload": payload])
    }

    // MARK: - Files

    @objc public func getMediaInfo(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(FileArgs.self)
        invoke.settle(Result { try MediaInfo(path: args.filePath) })
    }

    @objc public func trim(_ invoke: Invoke) throws {
        try export(invoke, "trim")
    }

    @objc public func convert(_ invoke: Invoke) throws {
        try export(invoke, "convert")
    }

    @objc public func extractAudio(_ invoke: Invoke) throws {
        try export(invoke, "extractAudio")
    }

    private func export(_ invoke: Invoke, _ operation: String) throws {
        let args = try invoke.parseArgs(ExportArgs.self)
        var job = Exporter.Job(
            operation: operation, input: args.inputPath, output: args.outputPath,
            format: args.format)
        if let start = args.startMs, let end = args.endMs {
            job.range = (start, end)
        }
        job.videoQuality = args.videoQuality
        job.preserveQuality = args.preserveQuality ?? false
        job.audioOnly = operation == "extractAudio"
        exporter.run(job) { invoke.settle($0) }
    }

    @objc public func cancel(_ invoke: Invoke) {
        invoke.settle(Result { try exporter.cancel() })
    }

    @objc public func selectMediaFile(_ invoke: Invoke) throws {
        let directory = try invoke.parseArgs(SelectMediaFileArgs.self).cacheDir
        DispatchQueue.main.async {
            self.picker.pick(into: URL(fileURLWithPath: directory)) { file in
                invoke.settle(file.map { PickedFile(filePath: $0.path) })
            }
        }
    }

    // MARK: - Playback

    @objc public func play(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(PlayArgs.self)
        DispatchQueue.main.async { [playback] in
            if let volume = args.volume { playback.volume = volume }
            playback.play(
                args.filePath, startMs: args.startMs ?? 0, looping: args.loopPlayback ?? false
            ) { invoke.settle($0) }
        }
    }

    @objc public func pause(_ invoke: Invoke) {
        onPlayback(invoke) { try $0.pause() }
    }

    @objc public func resume(_ invoke: Invoke) {
        onPlayback(invoke) { try $0.resume() }
    }

    @objc public func stop(_ invoke: Invoke) {
        onPlayback(invoke) { $0.stop() }
    }

    @objc public func seek(_ invoke: Invoke) throws {
        let position = try invoke.parseArgs(SeekArgs.self).positionMs
        DispatchQueue.main.async { [playback] in
            playback.seek(to: position) { invoke.settle($0) }
        }
    }

    @objc public func setVolume(_ invoke: Invoke) throws {
        let volume = try invoke.parseArgs(SetVolumeArgs.self).volume
        onPlayback(invoke) { $0.volume = volume }
    }

    @objc public func getPlaybackStatus(_ invoke: Invoke) {
        DispatchQueue.main.async { [playback] in invoke.resolve(playback.status) }
    }

    private func onPlayback(_ invoke: Invoke, _ body: @escaping (Playback) throws -> Void) {
        DispatchQueue.main.async { [playback] in
            invoke.settle(Result { try body(playback) })
        }
    }

    // MARK: - Permissions

    /// The document picker needs no authorization on iOS.
    @objc public func checkPermission(_ invoke: Invoke) {
        invoke.resolve(["granted": true, "canRequest": false])
    }

    @objc public func requestPermission(_ invoke: Invoke) {
        checkPermission(invoke)
    }
}

private struct PickedFile: Encodable {
    let success = true
    let filePath: String
}

extension Invoke {
    fileprivate func settle<T: Encodable, E: Error>(_ result: Result<T, E>) {
        switch result {
        case .success(let value): resolve(value)
        case .failure(let error): reject(error)
        }
    }

    fileprivate func settle<E: Error>(_ result: Result<Void, E>) {
        switch result {
        case .success: resolve()
        case .failure(let error): reject(error)
        }
    }

    private func reject(_ error: Error) {
        let error = ToolkitError(error)
        NSLog("[MediaToolkit] \(command) failed: \(error.code) \(error.message)")
        reject(error.message, code: error.code)
    }
}

@_cdecl("init_plugin_media_editor")
public func initPlugin() -> Plugin {
    return MediaEditorPlugin()
}
