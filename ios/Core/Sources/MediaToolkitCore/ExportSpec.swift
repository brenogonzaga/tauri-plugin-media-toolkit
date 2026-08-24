import AVFoundation
import Foundation

/// Error codes shared with the desktop implementation, so a single `catch` in
/// the frontend can match on `code` regardless of platform.
///
/// These strings must stay in sync with `Error::code()` in `src/error.rs`.
public enum ErrorCodes {
    public static let fileNotFound = "FILE_NOT_FOUND"
    public static let permissionDenied = "PERMISSION_DENIED"
    public static let insufficientStorage = "INSUFFICIENT_STORAGE"
    public static let unsupportedCodec = "UNSUPPORTED_CODEC"
    public static let invalidTimeRange = "INVALID_TIME_RANGE"
    public static let unsupportedFormat = "UNSUPPORTED_FORMAT"
    public static let playbackError = "PLAYBACK_ERROR"
    public static let exportFailed = "EXPORT_FAILED"
    public static let noAudioTrack = "NO_AUDIO_TRACK"
    public static let noVideoTrack = "NO_VIDEO_TRACK"
    public static let noMediaLoaded = "NO_MEDIA_LOADED"
    public static let invalidPath = "INVALID_PATH"
    public static let cancelled = "CANCELLED"
    public static let notImplemented = "NOT_IMPLEMENTED"
}

/// How one requested output format maps onto an `AVAssetExportSession`.
public struct ExportPlan: Equatable {
    /// The extension the file actually gets, which is not always the one asked for.
    public let fileExtension: String
    /// `AVFileType` to set as `outputFileType`.
    public let fileType: AVFileType
    /// `presetName` for the export session.
    public let preset: String
    /// Set when the output differs from what the caller requested.
    public let warning: String?

    public init(fileExtension: String, fileType: AVFileType, preset: String, warning: String?) {
        self.fileExtension = fileExtension
        self.fileType = fileType
        self.preset = preset
        self.warning = warning
    }
}

public enum ExportSupport {
    /// Formats `AVAssetExportSession` can never produce on iOS.
    public static let unsupported = ["webm", "ogg", "flac"]

    /// Formats that come out as M4A because iOS ships no encoder for them.
    public static let rewrittenToM4A = ["mp3", "aac"]

    /// The export plan for a requested format, or nil when iOS cannot write it.
    ///
    /// The preset and the file type have to agree: `AVAssetExportPresetAppleM4A`
    /// only lists `.m4a` in its `supportedFileTypes`, so pairing it with `.wav`
    /// (as the previous code did for every audio format) makes the export fail
    /// with a status of `.failed` no matter what the input was.
    /// - Parameter preserveQuality: ask for a plain remux instead of a re-encode.
    ///   `AVAssetExportPresetPassthrough` can write `m4a`, `mp4` and `mov`, so a
    ///   lossless trim is available for audio too — the M4A preset always
    ///   re-encodes, which silently dropped quality on `preserveQuality: true`.
    public static func plan(
        format: String,
        audioQuality: String? = nil,
        videoQuality: String? = nil,
        preserveQuality: Bool = false
    ) -> ExportPlan? {
        let requested = format.trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: ".", with: "")
            .lowercased()

        switch requested {
        case "mp3", "aac", "m4a":
            let warning = rewrittenToM4A.contains(requested)
                ? "iOS has no \(requested.uppercased()) encoder. The output is M4A (AAC) instead."
                : nil
            return ExportPlan(
                fileExtension: "m4a",
                fileType: .m4a,
                preset: preserveQuality
                    ? AVAssetExportPresetPassthrough : AVAssetExportPresetAppleM4A,
                warning: warning
            )

        case "wav", "aiff", "aif", "caf":
            // No preset re-encodes to PCM, so this is a passthrough: it works
            // when the source is already PCM and fails with a clear message
            // when it is not — which beats failing for every input.
            let types: [String: AVFileType] = [
                "wav": .wav, "aiff": .aiff, "aif": .aiff, "caf": .caf,
            ]
            return ExportPlan(
                fileExtension: requested == "aif" ? "aiff" : requested,
                fileType: types[requested]!,
                preset: AVAssetExportPresetPassthrough,
                warning: "iOS cannot re-encode to \(requested.uppercased()); "
                    + "this only succeeds if the source audio is already PCM."
            )

        case "mp4", "m4v", "mov":
            let types: [String: AVFileType] = ["mp4": .mp4, "m4v": .mp4, "mov": .mov]
            return ExportPlan(
                fileExtension: requested,
                fileType: types[requested]!,
                preset: preserveQuality
                    ? AVAssetExportPresetPassthrough : videoPreset(videoQuality),
                warning: nil
            )

        default:
            return nil
        }
    }

    /// Human-readable list for the "unsupported format" message.
    public static let supportedList = "mp4, m4v, mov, m4a, wav, aiff, caf"

    static func videoPreset(_ videoQuality: String?) -> String {
        switch videoQuality?.lowercased() {
        case "low": return AVAssetExportPresetLowQuality
        case "medium": return AVAssetExportPresetMediumQuality
        case "high": return AVAssetExportPresetHighestQuality
        case "original": return AVAssetExportPresetPassthrough
        default: return AVAssetExportPresetMediumQuality
        }
    }
}

/// Normalizes the `outputPath` a caller handed us into a usable file path.
public enum OutputPath {
    /// Strips a `file://` scheme, percent-decodes, swaps the extension for the
    /// one the export will really produce, and makes the path absolute.
    ///
    /// - Parameter fallbackDirectory: where a relative path is anchored.
    public static func resolve(
        _ outputPath: String,
        fileExtension: String,
        fallbackDirectory: String
    ) -> String {
        var path = outputPath

        if path.hasPrefix("file://") {
            path = String(path.dropFirst("file://".count))
        }
        if let decoded = path.removingPercentEncoding {
            path = decoded
        }

        // A trailing slash has to be handled before `deletingPathExtension`,
        // which quietly strips it and turns "/a/dir/" into the file "/a/dir".
        let namesADirectory = path.isEmpty || path.hasSuffix("/")
        path = (path as NSString).deletingPathExtension
        if namesADirectory {
            path = (path as NSString).appendingPathComponent("output")
        }
        path = "\(path).\(fileExtension)"

        if !path.hasPrefix("/") {
            path = (fallbackDirectory as NSString).appendingPathComponent(path)
        }
        return path
    }
}

/// Progress percentage for an export session reading.
public enum Progress {
    public static func percent(_ fraction: Float) -> Int {
        guard fraction.isFinite else { return 0 }
        return Int((fraction * 100).rounded()).clamped(to: 0...100)
    }
}

/// Validation of the caller's requested time range.
public enum TimeRange {
    /// Returns nil when the range is usable, or the reason it is not.
    ///
    /// `durationMs <= 0` means the duration could not be read, in which case the
    /// end bound is not enforced rather than rejecting every call.
    public static func reject(startMs: Int64, endMs: Int64, durationMs: Int64) -> String? {
        if startMs < 0 { return "Invalid start time: cannot be negative" }
        if endMs < 0 { return "Invalid end time: cannot be negative" }
        if startMs >= endMs {
            return "Invalid time range: start \(startMs)ms must be less than end \(endMs)ms"
        }
        if durationMs > 0, endMs > durationMs {
            return "Invalid end time: \(endMs)ms exceeds the file duration of \(durationMs)ms"
        }
        return nil
    }
}

extension Comparable {
    fileprivate func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}
