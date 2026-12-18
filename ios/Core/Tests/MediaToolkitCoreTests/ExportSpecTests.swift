import AVFoundation
import XCTest

@testable import MediaToolkitCore

func assertThrows<T>(
    _ code: String, _ body: @autoclosure () throws -> T, file: StaticString = #filePath,
    line: UInt = #line
) {
    XCTAssertThrowsError(try body(), file: file, line: line) {
        XCTAssertEqual(ToolkitError($0).code, code, file: file, line: line)
    }
}

final class ExportPlanTests: XCTestCase {
    func testMp3AndAacBecomeM4AWithAWarning() throws {
        for format in ["mp3", "aac"] {
            let plan = try ExportPlan(format: format)
            XCTAssertEqual(plan.fileExtension, "m4a")
            XCTAssertEqual(plan.fileType, .m4a)
            XCTAssertNotNil(plan.warning)
        }
        XCTAssertNil(try ExportPlan(format: "m4a").warning)
    }

    func testPreserveQualityCopiesAndReEncodesOnlyAsAFallback() throws {
        for format in ["m4a", "aac", "mp4", "mov"] {
            let plan = try ExportPlan(format: format, videoQuality: "low", preserveQuality: true)
            XCTAssertEqual(plan.presets.first, AVAssetExportPresetPassthrough, format)
            XCTAssertEqual(plan.presets.count, 2, format)
        }
        XCTAssertEqual(try ExportPlan(format: "m4a").presets, [AVAssetExportPresetAppleM4A])
    }

    func testVideoQualityPicksThePreset() throws {
        let presets = [
            "low": AVAssetExportPresetLowQuality,
            "medium": AVAssetExportPresetMediumQuality,
            "high": AVAssetExportPresetHighestQuality,
            "original": AVAssetExportPresetPassthrough,
        ]
        for (quality, preset) in presets {
            XCTAssertEqual(
                try ExportPlan(format: "mp4", videoQuality: quality).presets.first, preset)
        }
        XCTAssertEqual(
            try ExportPlan(format: "mov").presets, [AVAssetExportPresetMediumQuality])
    }

    func testFormatsIosCannotWriteAreRefused() {
        for format in ["webm", "ogg", "flac", "avi", ""] {
            assertThrows(ErrorCodes.unsupportedFormat, try ExportPlan(format: format))
        }
    }
}

final class OutputNamingTests: XCTestCase {
    private func name(_ path: String, _ requested: String, _ actual: String) -> String {
        OutputNaming.withExtension(path, requested: requested, actual: actual)
    }

    func testOnlyAnExtensionNamingTheFormatIsReplaced() {
        XCTAssertEqual(name("/a/clip", "mp4", "mp4"), "/a/clip.mp4")
        XCTAssertEqual(name("/a/take.1", "mp4", "mp4"), "/a/take.1.mp4")
        XCTAssertEqual(name("/a/clip.MP4", "mp4", "mp4"), "/a/clip.MP4")
        XCTAssertEqual(name("/a/song.mp3", "mp3", "m4a"), "/a/song.m4a")
        XCTAssertEqual(name("/a/song", "mp3", "m4a"), "/a/song.m4a")
        XCTAssertEqual(name("/a/song.m4a", "mp3", "m4a"), "/a/song.m4a")
    }

    func testThePartialFileSitsNextToTheOutput() {
        XCTAssertEqual(
            OutputNaming.partial(URL(fileURLWithPath: "/a/clip.mp4")).path, "/a/.partial-clip.mp4")
    }
}

final class TimeRangeTests: XCTestCase {
    func testAUsableRangeIsAccepted() {
        XCTAssertNoThrow(try TimeRange.check(startMs: 0, endMs: 5000, durationMs: 5000))
        XCTAssertNoThrow(try TimeRange.check(startMs: 0, endMs: 9000, durationMs: 0))
    }

    func testUnusableRangesAreRejected() {
        for (start, end) in [(-1, 1000), (0, -1), (1000, 1000), (2000, 1000), (0, 9000)] {
            assertThrows(
                ErrorCodes.invalidTimeRange,
                try TimeRange.check(startMs: Int64(start), endMs: Int64(end), durationMs: 5000))
        }
    }
}

final class ToolkitErrorTests: XCTestCase {
    func testSystemErrorsGetTheSharedCodes() {
        func code(_ domain: String, _ code: Int, _ info: [String: Any] = [:]) -> String {
            ToolkitError(NSError(domain: domain, code: code, userInfo: info)).code
        }
        XCTAssertEqual(code(NSPOSIXErrorDomain, Int(ENOSPC)), ErrorCodes.insufficientStorage)
        XCTAssertEqual(
            code(NSCocoaErrorDomain, NSFileWriteNoPermissionError), ErrorCodes.permissionDenied)
        XCTAssertEqual(code(AVFoundationErrorDomain, -1), ErrorCodes.exportFailed)
        XCTAssertEqual(
            code(
                AVFoundationErrorDomain, -1,
                [NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(EROFS))]),
            ErrorCodes.permissionDenied)
    }
}
