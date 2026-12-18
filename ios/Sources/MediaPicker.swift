import MediaToolkitCore
import UIKit
import UniformTypeIdentifiers

/// The system document picker. Lives on the main queue.
final class MediaPicker: NSObject, UIDocumentPickerDelegate {
    typealias Completion = (Result<URL, ToolkitError>) -> Void

    private var directory: URL?
    private var completion: Completion?

    /// Puts a copy of the chosen file into `directory`.
    func pick(into directory: URL, completion: @escaping Completion) {
        guard self.completion == nil, let host = UIApplication.shared.topViewController else {
            return completion(
                .failure(ToolkitError(ErrorCodes.playbackError, "The picker cannot be shown now")))
        }
        self.directory = directory
        self.completion = completion
        let picker = UIDocumentPickerViewController(
            forOpeningContentTypes: [.movie, .video, .audio], asCopy: true)
        picker.delegate = self
        host.present(picker, animated: true)
    }

    func documentPicker(
        _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
    ) {
        guard let file = urls.first, let directory = directory else { return cancelled() }
        finish(Result { try Self.keep(file, in: directory) }.mapError { ToolkitError($0) })
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        cancelled()
    }

    private func cancelled() {
        finish(.failure(ToolkitError(ErrorCodes.cancelled, "No file was selected")))
    }

    private func finish(_ result: Result<URL, ToolkitError>) {
        let settle = completion
        completion = nil
        settle?(result)
    }

    /// The copy iOS made is ours to move, which takes no time.
    private static func keep(_ file: URL, in directory: URL) throws -> URL {
        let name = file.deletingPathExtension().lastPathComponent
        let kept = directory.appendingPathComponent("\(name)_\(UUID().uuidString.prefix(8))")
            .appendingPathExtension(file.pathExtension)
        try FileManager.default.moveItem(at: file, to: kept)
        // The age that cache cleanup goes by is the time since it was picked.
        try FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: kept.path)
        return kept
    }
}
