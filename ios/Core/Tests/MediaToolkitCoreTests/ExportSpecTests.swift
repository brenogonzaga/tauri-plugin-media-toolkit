import AVFoundation
import XCTest

@testable import MediaToolkitCore

final class ExportSupportTests: XCTestCase {

    func testPresetAndFileTypeAlwaysAgree() {
        // The old code paired AVAssetExportPresetAppleM4A (whose only supported
        // file type is .m4a) with .wav/.aiff/.caf, so those exports failed for
        // every input. Any plan we hand back must be internally consistent.
        for format in ["mp3", "aac", "m4a", "wav", "aiff", "caf", "mp4", "mov"] {
            guard let plan = ExportSupport.plan(format: format) else {
                XCTFail("\(format) should have a plan")
                continue
            }
            if plan.preset == AVAssetExportPresetAppleM4A {
                XCTAssertEqual(
                    plan.fileType, .m4a,
                    "AppleM4A can only write .m4a, but \(format) asked for \(plan.fileType.rawValue)"
                )
            }
        }
    }

    func testPcmContainersUsePassthroughNotTheM4APreset() {
        for format in ["wav", "aiff", "caf"] {
            let plan = ExportSupport.plan(format: format)!
            XCTAssertEqual(plan.preset, AVAssetExportPresetPassthrough)
            XCTAssertNotNil(plan.warning, "the PCM caveat must reach the caller")
        }
    }

    func testMp3AndAacBecomeM4AWithAWarning() {
        for format in ["mp3", "aac"] {
            let plan = ExportSupport.plan(format: format)!
            XCTAssertEqual(plan.fileExtension, "m4a")
            XCTAssertEqual(plan.fileType, .m4a)
            XCTAssertNotNil(plan.warning)
        }
    }

    func testPreserveQualityRemuxesInsteadOfReEncoding() {
        // The M4A preset always re-encodes, so `preserveQuality: true` on an
        // audio trim silently lost quality. Passthrough keeps the streams.
        for format in ["m4a", "aac", "mp3", "mp4", "mov"] {
            XCTAssertEqual(
                ExportSupport.plan(format: format, preserveQuality: true)?.preset,
                AVAssetExportPresetPassthrough,
                "\(format) with preserveQuality must remux, not re-encode"
            )
        }
    }

    func testPreserveQualityBeatsAnExplicitVideoQuality() {
        XCTAssertEqual(
            ExportSupport.plan(format: "mp4", videoQuality: "low", preserveQuality: true)?.preset,
            AVAssetExportPresetPassthrough
        )
    }

    func testWithoutPreserveQualityAudioStillEncodes() {
        XCTAssertEqual(ExportSupport.plan(format: "m4a")?.preset, AVAssetExportPresetAppleM4A)
    }

    func testM4aItselfCarriesNoWarning() {
        XCTAssertNil(ExportSupport.plan(format: "m4a")!.warning)
    }

    func testFormatsIosCannotWriteHaveNoPlan() {
        for format in ExportSupport.unsupported {
            XCTAssertNil(
                ExportSupport.plan(format: format),
                "\(format) must be refused, not silently written as something else"
            )
        }
        XCTAssertNil(ExportSupport.plan(format: "avi"))
        XCTAssertNil(ExportSupport.plan(format: ""))
    }

    func testFormatLookupIsCaseAndDotInsensitive() {
        XCTAssertEqual(ExportSupport.plan(format: "MP4")?.fileType, .mp4)
        XCTAssertEqual(ExportSupport.plan(format: ".mp4")?.fileType, .mp4)
        XCTAssertEqual(ExportSupport.plan(format: " m4a ")?.fileType, .m4a)
    }

    func testVideoQualityPicksThePreset() {
        XCTAssertEqual(
            ExportSupport.plan(format: "mp4", videoQuality: "low")?.preset,
            AVAssetExportPresetLowQuality
        )
        XCTAssertEqual(
            ExportSupport.plan(format: "mp4", videoQuality: "high")?.preset,
            AVAssetExportPresetHighestQuality
        )
        XCTAssertEqual(
            ExportSupport.plan(format: "mp4", videoQuality: "original")?.preset,
            AVAssetExportPresetPassthrough
        )
        XCTAssertEqual(
            ExportSupport.plan(format: "mp4", videoQuality: nil)?.preset,
            AVAssetExportPresetMediumQuality
        )
    }

    func testAifIsNormalisedToAiff() {
        XCTAssertEqual(ExportSupport.plan(format: "aif")?.fileExtension, "aiff")
    }
}

final class OutputPathTests: XCTestCase {
    private let fallback = "/tmp/fallback"

    func testTheExtensionIsReplacedNotAppended() {
        XCTAssertEqual(
            OutputPath.resolve("/a/clip.mp3", fileExtension: "m4a", fallbackDirectory: fallback),
            "/a/clip.m4a"
        )
        XCTAssertEqual(
            OutputPath.resolve("/a/clip", fileExtension: "m4a", fallbackDirectory: fallback),
            "/a/clip.m4a"
        )
    }

    func testFileSchemeIsStripped() {
        XCTAssertEqual(
            OutputPath.resolve("file:///a/clip", fileExtension: "mp4", fallbackDirectory: fallback),
            "/a/clip.mp4"
        )
    }

    func testPercentEncodingIsDecoded() {
        XCTAssertEqual(
            OutputPath.resolve(
                "file:///a/my%20clip", fileExtension: "mp4", fallbackDirectory: fallback),
            "/a/my clip.mp4"
        )
    }

    func testRelativePathsAreAnchoredToTheFallbackDirectory() {
        XCTAssertEqual(
            OutputPath.resolve("clip", fileExtension: "m4a", fallbackDirectory: fallback),
            "/tmp/fallback/clip.m4a"
        )
    }

    func testEmptyInputStillProducesAUsableFile() {
        let resolved = OutputPath.resolve("", fileExtension: "m4a", fallbackDirectory: fallback)
        XCTAssertEqual(resolved, "/tmp/fallback/output.m4a")
        XCTAssertFalse(resolved.hasSuffix("/.m4a"))
    }

    func testADirectoryStyleInputGainsAFileName() {
        XCTAssertEqual(
            OutputPath.resolve("/a/dir/", fileExtension: "mp4", fallbackDirectory: fallback),
            "/a/dir/output.mp4"
        )
    }
}

final class ProgressTests: XCTestCase {
    func testProgressIsAWholePercentInRange() {
        XCTAssertEqual(Progress.percent(0), 0)
        XCTAssertEqual(Progress.percent(0.5), 50)
        XCTAssertEqual(Progress.percent(1), 100)
    }

    func testOutOfRangeAndNonFiniteReadingsAreClamped() {
        XCTAssertEqual(Progress.percent(1.4), 100)
        XCTAssertEqual(Progress.percent(-0.2), 0)
        XCTAssertEqual(Progress.percent(.nan), 0)
        XCTAssertEqual(Progress.percent(.infinity), 0)
    }
}

final class TimeRangeTests: XCTestCase {
    func testAUsableRangeIsAccepted() {
        XCTAssertNil(TimeRange.reject(startMs: 0, endMs: 1000, durationMs: 5000))
        XCTAssertNil(TimeRange.reject(startMs: 1000, endMs: 5000, durationMs: 5000))
    }

    func testNegativeAndInvertedRangesAreRejected() {
        XCTAssertNotNil(TimeRange.reject(startMs: -1, endMs: 1000, durationMs: 5000))
        XCTAssertNotNil(TimeRange.reject(startMs: 0, endMs: -1, durationMs: 5000))
        XCTAssertNotNil(TimeRange.reject(startMs: 1000, endMs: 1000, durationMs: 5000))
        XCTAssertNotNil(TimeRange.reject(startMs: 2000, endMs: 1000, durationMs: 5000))
    }

    func testAnEndBeyondTheFileIsRejected() {
        XCTAssertNotNil(TimeRange.reject(startMs: 0, endMs: 9000, durationMs: 5000))
    }

    func testAnUnknownDurationDoesNotBlockTheCall() {
        XCTAssertNil(TimeRange.reject(startMs: 0, endMs: 9000, durationMs: 0))
    }
}
