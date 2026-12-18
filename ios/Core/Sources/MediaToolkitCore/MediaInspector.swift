import AVFoundation
import Foundation

/// What a media file contains. Fields that do not apply are left out.
public struct MediaInfo: Encodable {
    public let path: String
    public let mediaType: String
    public let durationMs: Int64
    public let fileSize: Int64
    public let format: String
    public let hasAudio: Bool
    public let hasVideo: Bool
    public private(set) var audioCodec: String?
    public private(set) var sampleRate: Int?
    public private(set) var channels: Int?
    public private(set) var audioBitrate: Int?
    public private(set) var videoCodec: String?
    public private(set) var width: Int?
    public private(set) var height: Int?
    public private(set) var frameRate: Double?
    public private(set) var videoBitrate: Int?

    public init(path: String) throws {
        let asset = try MediaFile.open(path)
        let url = asset.url
        let audio = asset.tracks(withMediaType: .audio).first
        let video = asset.tracks(withMediaType: .video).first

        self.path = url.path
        mediaType = video != nil ? "video" : audio != nil ? "audio" : "unknown"
        durationMs = asset.durationMs
        fileSize = MediaFile.size(url)
        format = url.pathExtension.isEmpty ? "unknown" : url.pathExtension.lowercased()
        hasAudio = audio != nil
        hasVideo = video != nil

        if let audio = audio {
            audioCodec = audio.codec
            audioBitrate = audio.bitrate
            if let description = audio.firstFormat,
                let stream = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee
            {
                sampleRate = Int(stream.mSampleRate)
                channels = Int(stream.mChannelsPerFrame)
            }
        }
        if let video = video {
            videoCodec = video.codec
            videoBitrate = video.bitrate
            width = Int(abs(video.naturalSize.width))
            height = Int(abs(video.naturalSize.height))
            frameRate = video.nominalFrameRate > 0 ? Double(video.nominalFrameRate) : nil
        }
    }
}

public enum MediaFile {
    /// Pickers hand out `file://` URLs where the other platforms use paths.
    public static func url(_ source: String) -> URL {
        if source.hasPrefix("file://"), let url = URL(string: source) { return url }
        return URL(fileURLWithPath: source)
    }

    public static func open(_ source: String) throws -> AVURLAsset {
        let url = self.url(source)
        guard FileManager.default.fileExists(atPath: url.path) else {
            throw ToolkitError(ErrorCodes.fileNotFound, "File not found: \(url.path)")
        }
        let asset = AVURLAsset(url: url)
        guard !asset.tracks.isEmpty else {
            throw ToolkitError(
                ErrorCodes.unsupportedFormat, "Not a media file iOS can read: \(url.path)")
        }
        return asset
    }

    static func size(_ url: URL) -> Int64 {
        let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
        return attributes?[.size] as? Int64 ?? 0
    }
}

extension AVAsset {
    /// 0 when the file does not say.
    public var durationMs: Int64 {
        duration.isNumeric ? Int64((duration.seconds * 1000).rounded()) : 0
    }
}

extension AVAssetTrack {
    fileprivate var firstFormat: CMFormatDescription? {
        (formatDescriptions as? [CMFormatDescription])?.first
    }

    fileprivate var bitrate: Int? {
        estimatedDataRate > 0 ? Int(estimatedDataRate) : nil
    }

    var codec: String? {
        firstFormat.map { CodecNames.of(CMFormatDescriptionGetMediaSubType($0)) }
    }
}

/// The codec names ffmpeg uses, which is what the desktop side reports.
enum CodecNames {
    private static let names = [
        "avc1": "h264", "avc3": "h264",
        "hvc1": "hevc", "hev1": "hevc",
        "av01": "av1",
        "vp09": "vp9",
        "mp4v": "mpeg4",
        "lpcm": "pcm",
        ".mp3": "mp3",
        "ac-3": "ac3",
        "ec-3": "eac3",
    ]

    static func of(_ subType: FourCharCode) -> String {
        let bytes = [24, 16, 8, 0].map { UInt8(truncatingIfNeeded: subType >> $0) }
        let name = String(decoding: bytes, as: UTF8.self).trimmingCharacters(in: .whitespaces)
        return names[name] ?? name
    }
}
