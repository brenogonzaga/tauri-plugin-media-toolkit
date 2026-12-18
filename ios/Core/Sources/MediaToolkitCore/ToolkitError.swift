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
    public static let noMediaLoaded = "NO_MEDIA_LOADED"
    public static let cancelled = "CANCELLED"
}

/// A failure together with the code the frontend matches on.
public struct ToolkitError: Error, Equatable {
    public let code: String
    public let message: String

    public init(_ code: String, _ message: String) {
        self.code = code
        self.message = message
    }

    /// Wraps whatever the system threw.
    public init(_ error: Error) {
        self = error as? ToolkitError
            ?? ToolkitError(
                Self.code(of: error as NSError) ?? ErrorCodes.exportFailed,
                error.localizedDescription)
    }

    private static func code(of error: NSError) -> String? {
        switch (error.domain, error.code) {
        case (NSCocoaErrorDomain, NSFileWriteOutOfSpaceError),
            (NSPOSIXErrorDomain, Int(ENOSPC)),
            (AVFoundationErrorDomain, AVError.diskFull.rawValue):
            return ErrorCodes.insufficientStorage
        case (NSCocoaErrorDomain, NSFileWriteNoPermissionError),
            (NSCocoaErrorDomain, NSFileReadNoPermissionError),
            (NSCocoaErrorDomain, NSFileWriteVolumeReadOnlyError),
            (NSPOSIXErrorDomain, Int(EACCES)), (NSPOSIXErrorDomain, Int(EPERM)),
            (NSPOSIXErrorDomain, Int(EROFS)):
            return ErrorCodes.permissionDenied
        case (NSCocoaErrorDomain, NSFileNoSuchFileError),
            (NSCocoaErrorDomain, NSFileReadNoSuchFileError),
            (NSPOSIXErrorDomain, Int(ENOENT)):
            return ErrorCodes.fileNotFound
        default:
            // AVFoundation tends to hide the actual reason one level down.
            return (error.userInfo[NSUnderlyingErrorKey] as? NSError).flatMap(code(of:))
        }
    }
}
