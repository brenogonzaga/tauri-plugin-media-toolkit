import AVFoundation
import Foundation

/// How a requested output format maps onto an `AVAssetExportSession`.
public struct ExportPlan: Equatable {
    /// The extension the file actually gets, which is not always the one asked for.
    public let fileExtension: String
    public let fileType: AVFileType
    /// Best first; which ones work depends on the source.
    public let presets: [String]
    /// Set when the output differs from what the caller requested.
    public let warning: String?

    /// Whether the container holds sound alone, whatever else the source has.
    public var isAudioOnly: Bool { ![.mp4, .mov].contains(fileType) }

    private static let pcmTypes: [String: AVFileType] = [
        "wav": .wav, "aiff": .aiff, "caf": .caf,
    ]
    private static let videoTypes: [String: AVFileType] = [
        "mp4": .mp4, "m4v": .mp4, "mov": .mov,
    ]

    /// - Parameter preserveQuality: copy the streams if at all possible. The
    ///   presets named after a quality, and `AppleM4A`, always re-encode.
    public init(format: String, videoQuality: String? = nil, preserveQuality: Bool = false) throws {
        let copy = AVAssetExportPresetPassthrough
        if format == "m4a" || format == "mp3" || format == "aac" {
            fileExtension = "m4a"
            fileType = .m4a
            presets = (preserveQuality ? [copy] : []) + [AVAssetExportPresetAppleM4A]
            warning = format == "m4a"
                ? nil : "iOS cannot write \(format.uppercased()), so the output is M4A (AAC) instead."
        } else if let type = Self.pcmTypes[format] {
            fileExtension = format
            fileType = type
            presets = [copy]
            warning = nil
        } else if let type = Self.videoTypes[format] {
            fileExtension = format
            fileType = type
            switch videoQuality {
            case _ where preserveQuality, "original":
                presets = [copy, AVAssetExportPresetHighestQuality]
            case "low": presets = [AVAssetExportPresetLowQuality]
            case "high": presets = [AVAssetExportPresetHighestQuality]
            default: presets = [AVAssetExportPresetMediumQuality]
            }
            warning = nil
        } else {
            throw ToolkitError(
                ErrorCodes.unsupportedFormat,
                "iOS cannot write '\(format)'. Supported here: mp4, m4v, mov, m4a, wav, aiff, caf")
        }
    }
}

/// Names for the files the plugin writes.
public enum OutputNaming {
    /// Gives `path` the extension the file really gets. Only an extension that
    /// names the requested format is replaced, so `take.1` becomes `take.1.mp4`.
    public static func withExtension(_ path: String, requested: String, actual: String) -> String {
        let current = (path as NSString).pathExtension.lowercased()
        if current == actual { return path }
        let stem = current == requested ? (path as NSString).deletingPathExtension : path
        return "\(stem).\(actual)"
    }

    /// What a file is called while it is being written.
    public static func partial(_ output: URL) -> URL {
        output.deletingLastPathComponent()
            .appendingPathComponent(".partial-\(output.lastPathComponent)")
    }
}

public enum TimeRange {
    /// Rejects an unusable range. An unknown duration (`<= 0`) does not enforce
    /// the end bound, rather than refusing every call.
    public static func check(startMs: Int64, endMs: Int64, durationMs: Int64) throws {
        let reason: String
        if startMs < 0 || endMs < 0 {
            reason = "times cannot be negative"
        } else if startMs >= endMs {
            reason = "start \(startMs)ms must be less than end \(endMs)ms"
        } else if durationMs > 0, endMs > durationMs {
            reason = "end \(endMs)ms exceeds the file duration of \(durationMs)ms"
        } else {
            return
        }
        throw ToolkitError(ErrorCodes.invalidTimeRange, "Invalid time range: \(reason)")
    }
}
