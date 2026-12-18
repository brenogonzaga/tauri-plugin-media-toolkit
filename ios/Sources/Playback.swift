import AVKit
import MediaToolkitCore
import UIKit

/// Plays one file at a time. Everything here happens on the main queue.
final class Playback: NSObject, AVPlayerViewControllerDelegate {
    typealias Completion = (Result<Void, ToolkitError>) -> Void

    struct Status: Encodable {
        let isPlaying: Bool
        let isPaused: Bool
        let currentPositionMs: Int64
        let durationMs: Int64
        let volume: Float
        let filePath: String?
    }

    private final class Track {
        let source: String
        let player: AVPlayer
        /// Settles the `play()` still waiting for the file to be ready.
        var onStarted: Completion?
        var readiness: NSKeyValueObservation?
        var ending: [NSObjectProtocol] = []

        init(_ source: String, _ player: AVPlayer, _ onStarted: @escaping Completion) {
            self.source = source
            self.player = player
            self.onStarted = onStarted
        }

        func started(_ result: Result<Void, ToolkitError>) {
            let settle = onStarted
            onStarted = nil
            settle?(result)
        }
    }

    private let onEnded: (_ source: String) -> Void
    private var track: Track?
    private var screen: AVPlayerViewController?

    /// Also applies to whatever is played next.
    var volume: Float = 1 {
        didSet {
            volume = min(max(volume, 0), 1)
            track?.player.volume = volume
        }
    }

    /// The track, once it is ready to be controlled.
    private var loaded: Track? { track?.onStarted == nil ? track : nil }

    init(onEnded: @escaping (_ source: String) -> Void) {
        self.onEnded = onEnded
    }

    var status: Status {
        let player = loaded?.player
        let isPlaying = player.map { $0.timeControlStatus != .paused } ?? false
        return Status(
            isPlaying: isPlaying,
            isPaused: player != nil && !isPlaying,
            currentPositionMs: player.map { Int64($0.currentTime().seconds * 1000) } ?? 0,
            durationMs: player?.currentItem?.asset.durationMs ?? 0,
            volume: volume,
            filePath: loaded?.source)
    }

    // MARK: - Controls

    /// Replaces whatever was playing.
    func play(
        _ source: String, startMs: Int64, looping: Bool, onStarted: @escaping Completion
    ) {
        unload()
        let url = MediaFile.url(source)
        guard FileManager.default.fileExists(atPath: url.path) else {
            stop()
            return onStarted(
                .failure(ToolkitError(ErrorCodes.fileNotFound, "File not found: \(source)")))
        }

        let item = AVPlayerItem(url: url)
        let track = Track(source, AVPlayer(playerItem: item), onStarted)
        track.player.volume = volume
        track.readiness = item.observe(\.status) { [weak self, weak track] item, _ in
            DispatchQueue.main.async {
                guard let self = self, let track = track, track === self.track,
                    track.onStarted != nil
                else { return }
                if item.status == .readyToPlay {
                    self.start(track, item, at: startMs, looping: looping)
                } else if item.status == .failed {
                    let reason = item.error?.localizedDescription ?? "unknown error"
                    track.started(
                        .failure(
                            ToolkitError(
                                ErrorCodes.unsupportedFormat, "iOS cannot play \(source): \(reason)"
                            )))
                    self.stop()
                }
            }
        }
        self.track = track
    }

    func pause() throws { try require().pause() }

    func resume() throws { try require().play() }

    /// A paused file stays paused.
    func seek(to positionMs: Int64, completion: @escaping Completion) {
        do {
            let player = try require()
            let end = player.currentItem?.duration ?? .indefinite
            let position = CMTime(value: max(positionMs, 0), timescale: 1000)
            player.seek(
                to: end.isNumeric ? min(position, end) : position,
                toleranceBefore: .zero, toleranceAfter: .zero
            ) { _ in completion(.success(())) }
        } catch {
            completion(.failure(ToolkitError(error)))
        }
    }

    func stop() {
        unload()
        // Not animated: UIKit refuses to present the next video meanwhile.
        screen?.dismiss(animated: false)
        screen = nil
        try? AVAudioSession.sharedInstance().setActive(
            false, options: .notifyOthersOnDeactivation)
    }

    private func require() throws -> AVPlayer {
        guard let player = loaded?.player else {
            throw ToolkitError(ErrorCodes.noMediaLoaded, "Nothing is playing")
        }
        return player
    }

    // MARK: - Life of a track

    private func start(_ track: Track, _ item: AVPlayerItem, at startMs: Int64, looping: Bool) {
        // Any other category is silenced by the ring switch.
        try? AVAudioSession.sharedInstance().setCategory(.playback)
        try? AVAudioSession.sharedInstance().setActive(true)

        track.player.actionAtItemEnd = looping ? .none : .pause
        observe(track, .AVPlayerItemDidPlayToEndTime, item) { playback in
            if looping {
                track.player.seek(to: .zero)
            } else {
                playback.end(track)
            }
        }
        observe(track, .AVPlayerItemFailedToPlayToEndTime, item) { $0.end(track) }

        if item.asset.tracks(withMediaType: .video).isEmpty {
            screen?.dismiss(animated: false)
            screen = nil
        } else {
            show(track.player)
        }

        track.started(.success(()))
        if startMs > 0 { seek(to: startMs) { _ in } }
        track.player.play()
    }

    private func observe(
        _ track: Track, _ name: Notification.Name, _ item: AVPlayerItem,
        _ body: @escaping (Playback) -> Void
    ) {
        track.ending.append(
            NotificationCenter.default.addObserver(forName: name, object: item, queue: .main) {
                [weak self] _ in
                if let self = self { body(self) }
            })
    }

    /// It finished, broke down or was closed by the user.
    private func end(_ track: Track) {
        guard track === self.track else { return }
        stop()
        onEnded(track.source)
    }

    private func unload() {
        guard let track = track else { return }
        self.track = nil
        track.player.pause()
        track.readiness = nil
        track.ending.forEach(NotificationCenter.default.removeObserver)
        track.ending = []
        track.started(
            .failure(ToolkitError(ErrorCodes.cancelled, "Stopped before the file was ready")))
    }

    // MARK: - Video

    private func show(_ player: AVPlayer) {
        if let screen = screen {
            screen.player = player
            return
        }
        let screen = AVPlayerViewController()
        screen.player = player
        screen.delegate = self
        screen.allowsPictureInPicturePlayback = false
        // Keeps the webview underneath in its window; iOS suspends it otherwise.
        screen.modalPresentationStyle = .overFullScreen
        self.screen = screen
        UIApplication.shared.topViewController?.present(screen, animated: false)
    }

    func playerViewController(
        _ playerViewController: AVPlayerViewController,
        willEndFullScreenPresentationWithAnimationCoordinator coordinator:
            UIViewControllerTransitionCoordinator
    ) {
        guard let track = track else { return }
        coordinator.animate(alongsideTransition: nil) { transition in
            if !transition.isCancelled { self.end(track) }
        }
    }
}

extension UIApplication {
    /// Whatever a full-screen controller can be presented from.
    var topViewController: UIViewController? {
        let windows = connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap { $0.windows }
        var top = (windows.first { $0.isKeyWindow } ?? windows.first)?.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }
}
