import AVFoundation
import XCTest

@testable import MediaToolkitCore

/// Runs the real AVFoundation, which macOS shares with iOS, on the clips of the
/// Android tests.
final class ExporterTests: XCTestCase {
    private static let assets = URL(fileURLWithPath: #filePath)
        .appendingPathComponent("../../../../../android/src/androidTest/assets").standardized

    private let clip = assets.appendingPathComponent("clip.mp4").path
    private let silent = assets.appendingPathComponent("silent.mp4").path
    private let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent(UUID().uuidString)

    override func setUpWithError() throws {
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: directory)
    }

    private func path(_ name: String) -> String { directory.appendingPathComponent(name).path }

    private func job(_ input: String, _ output: String, _ format: String?) -> Exporter.Job {
        Exporter.Job(operation: "test", input: input, output: path(output), format: format)
    }

    private func run(
        _ job: Exporter.Job, on exporter: Exporter = Exporter { _, _ in },
        then meanwhile: () throws -> Void = {}
    ) throws -> Exporter.Output {
        let finished = expectation(description: "export")
        var result: Result<Exporter.Output, ToolkitError>!
        exporter.run(job) {
            result = $0
            finished.fulfill()
        }
        try meanwhile()
        wait(for: [finished], timeout: 60)
        return try result.get()
    }

    private func makeTone(_ name: String) throws {
        let format = AVAudioFormat(standardFormatWithSampleRate: 16000, channels: 1)!
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16000,
            AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
        ]
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16000)!
        buffer.frameLength = 16000
        try AVAudioFile(forWriting: URL(fileURLWithPath: path(name)), settings: settings)
            .write(from: buffer)
    }

    func testInfoUsesTheNamesOfTheOtherPlatforms() throws {
        let info = try MediaInfo(path: "file://" + clip)
        XCTAssertEqual(info.path, clip)
        XCTAssertEqual(info.mediaType, "video")
        XCTAssertEqual(info.videoCodec, "h264")
        XCTAssertEqual(info.audioCodec, "aac")
        XCTAssertEqual(info.format, "mp4")
        assertThrows(ErrorCodes.fileNotFound, try MediaInfo(path: path("missing.mp4")))
        FileManager.default.createFile(atPath: path("text.mp3"), contents: Data("text".utf8))
        assertThrows(ErrorCodes.unsupportedFormat, try MediaInfo(path: path("text.mp3")))
    }

    func testTrimCopiesTheStreams() throws {
        var trim = job(clip, "take.1", nil)
        trim.range = (500, 1500)
        trim.preserveQuality = true
        var progress: [Int] = []
        let output = try run(trim, on: Exporter { progress.append($1) })

        XCTAssertEqual(output.outputPath, path("take.1.mp4"))
        XCTAssertEqual(Double(output.durationMs), 1000, accuracy: 60)
        XCTAssertNil(output.warning)
        XCTAssertEqual(progress.last, 100)
        XCTAssertEqual(progress, progress.sorted())
        XCTAssertEqual(
            try FileManager.default.contentsOfDirectory(atPath: directory.path), ["take.1.mp4"])
    }

    func testAFileCanBeTrimmedInPlace() throws {
        try FileManager.default.copyItem(atPath: clip, toPath: path("clip.mp4"))
        var trim = job(path("clip.mp4"), "clip.mp4", nil)
        trim.range = (0, 500)
        trim.preserveQuality = true
        XCTAssertEqual(Double(try run(trim).durationMs), 500, accuracy: 60)
    }

    func testAFailedExportLeavesTheExistingFileAlone() throws {
        let existing = Data("precious".utf8)
        FileManager.default.createFile(atPath: path("out.wav"), contents: existing)
        assertThrows(ErrorCodes.unsupportedCodec, try run(job(clip, "out", "wav")))
        XCTAssertEqual(FileManager.default.contents(atPath: path("out.wav")), existing)
    }

    func testExtractingSoundDropsThePictureFromVideoContainers() throws {
        for format in ["m4a", "mp4", "mov"] {
            var extract = job(clip, "sound", format)
            extract.audioOnly = true
            let info = try MediaInfo(path: try run(extract).outputPath)
            XCTAssertTrue(info.hasAudio && !info.hasVideo, format)
        }
    }

    func testSoundIsRequiredWhereOnlySoundFits() {
        assertThrows(ErrorCodes.noAudioTrack, try run(job(silent, "out", "m4a")))
        var extract = job(silent, "out", "mp4")
        extract.audioOnly = true
        assertThrows(ErrorCodes.noAudioTrack, try run(extract))
    }

    func testPcmIsCopiedBetweenItsContainers() throws {
        try makeTone("tone.wav")
        let output = try run(job(path("tone.wav"), "tone", "caf"))
        let info = try MediaInfo(path: output.outputPath)
        XCTAssertEqual(info.audioCodec, "pcm")
        XCTAssertEqual(info.sampleRate, 16000)
        XCTAssertEqual(output.durationMs, 1000)
    }

    func testOneExportAtATimeAndItCanBeCancelled() throws {
        let exporter = Exporter { _, _ in }
        assertThrows(ErrorCodes.noMediaLoaded, try exporter.cancel())
        assertThrows(
            ErrorCodes.cancelled,
            try run(job(clip, "out", "mp4"), on: exporter) {
                exporter.run(job(clip, "other", "mp4")) {
                    guard case .failure(let error) = $0 else { return XCTFail("ran in parallel") }
                    XCTAssertEqual(error.code, ErrorCodes.exportFailed)
                }
                try exporter.cancel()
            })
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path), [])
        XCTAssertNoThrow(try run(job(clip, "out", "mp4"), on: exporter))
    }
}
