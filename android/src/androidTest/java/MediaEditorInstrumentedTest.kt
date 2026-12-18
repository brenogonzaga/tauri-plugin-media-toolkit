package com.media_editor

import android.media.MediaMetadataRetriever
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Runs real files through the platform's extractor and muxer. The pure
 * decision logic is covered on the JVM in `MediaEditorUnitTest.kt`.
 */
@RunWith(AndroidJUnit4::class)
class MediaEditorInstrumentedTest {

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val directory = File(instrumentation.targetContext.cacheDir, "instrumented-test")
    private val progress = mutableListOf<Int>()
    private val remuxer = Remuxer({ false }, progress::add)

    /** 4 s of rotated H.264 with B-frames and a keyframe every second, plus AAC. */
    private lateinit var clip: File

    /** 2 s of VP9 and Opus. */
    private lateinit var webm: File

    @Before
    fun setUp() {
        directory.mkdirs()
        clip = asset("clip.mp4")
        webm = asset("clip.webm")
    }

    @After
    fun tearDown() {
        directory.deleteRecursively()
    }

    private fun asset(name: String) = File(directory, name).apply {
        instrumentation.context.assets.open(name).use { from ->
            outputStream().use { from.copyTo(it) }
        }
    }

    private fun output(name: String) = File(directory, name)

    private fun files() = directory.list().orEmpty().toSet()

    private fun assertFailsWith(code: String, block: () -> Unit) =
        assertEquals(code, assertThrows(MediaToolkitException::class.java) { block() }.code)

    @Test
    fun everyCommandTheRustBridgeCallsExists() {
        // The exact strings src/mobile.rs passes to run_mobile_plugin.
        val expected = setOf(
            "setupEventRelay", "getMediaInfo", "trim", "convert", "extractAudio", "cancel",
            "play", "pause", "resume", "stop", "seek", "getPlaybackStatus", "setVolume",
            "selectMediaFile", "checkPermission", "requestPermission"
        )
        val declared = MediaEditorPlugin::class.java.methods.map { it.name }.toSet()
        assertEquals(emptySet<String>(), expected - declared)
    }

    @Test
    fun aFileIsDescribedAsOnDesktop() {
        val info = MediaInspector.describe(clip.path)
        assertEquals("video", info.getString("mediaType"))
        assertEquals("mp4", info.getString("format"))
        assertEquals("h264", info.getString("videoCodec"))
        assertEquals("aac", info.getString("audioCodec"))
        assertEquals(160, info.getInt("width"))
        assertEquals(120, info.getInt("height"))
        assertEquals(30, info.getInt("frameRate"))
        assertEquals(44_100, info.getInt("sampleRate"))
        assertEquals(2, info.getInt("channels"))
        assertEquals(4_000.0, info.getLong("durationMs").toDouble(), 100.0)

        val text = output("text.mp3").apply { writeText("hello") }
        assertFailsWith(ErrorCodes.UNSUPPORTED_FORMAT) { MediaInspector.describe(text.path) }
    }

    @Test
    fun aTrimStartsAtAKeyframeAndKeepsSoundAndRotation() {
        val cut = output("cut.mp4")
        val originUs = remuxer.run(
            clip.path, cut, "mp4", audioOnly = false, startUs = 1_500_000, endUs = 3_000_000
        )
        assertEquals(1_000_000.0, originUs.toDouble(), 70_000.0)

        val info = MediaInspector.describe(cut.path)
        assertTrue(info.getBoolean("hasAudio") && info.getBoolean("hasVideo"))
        assertEquals(2_000.0, info.getLong("durationMs").toDouble(), 120.0)
        assertEquals("270", metadata(clip, MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION))
        assertEquals("270", metadata(cut, MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION))

        assertEquals(progress.sorted().distinct(), progress)
        assertEquals(100, progress.last())
    }

    private fun metadata(file: File, key: Int): String? {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(file.path)
            retriever.extractMetadata(key)
        } finally {
            retriever.release()
        }
    }

    @Test
    fun soundIsCutWhereItWasAsked() {
        val cut = output("cut.m4a")
        val originUs = remuxer.run(
            clip.path, cut, "m4a", audioOnly = true, startUs = 1_500_000, endUs = 3_000_000
        )
        assertEquals(1_500_000.0, originUs.toDouble(), 30_000.0)
        val info = MediaInspector.describe(cut.path)
        assertFalse(info.getBoolean("hasVideo"))
        assertEquals(1_500.0, info.getLong("durationMs").toDouble(), 80.0)
    }

    @Test
    fun theInputCanBeReplacedByTheResult() {
        remuxer.run(clip.path, clip, "mp4", audioOnly = false, endUs = 1_000_000)
        assertEquals(1_000.0, MediaInspector.durationMs(clip.path).toDouble(), 100.0)
        assertEquals(setOf("clip.mp4", "clip.webm"), files())
    }

    @Test
    fun webmIsRewrappedOnlyIntoWebm() {
        val copy = output("copy.webm")
        remuxer.run(webm.path, copy, "webm", audioOnly = false)
        val info = MediaInspector.describe(copy.path)
        assertEquals("vp9", info.getString("videoCodec"))
        assertEquals("opus", info.getString("audioCodec"))

        val existing = output("kept.mp4").apply { writeText("precious") }
        assertFailsWith(ErrorCodes.UNSUPPORTED_CODEC) {
            remuxer.run(webm.path, existing, "mp4", audioOnly = false)
        }
        assertEquals("precious", existing.readText())
        assertEquals(setOf("clip.mp4", "clip.webm", "copy.webm", "kept.mp4"), files())
    }

    @Test
    fun aFileWithoutSoundHasNoneToExtract() {
        val silent = asset("silent.mp4")
        assertFailsWith(ErrorCodes.NO_AUDIO_TRACK) {
            remuxer.run(silent.path, output("sound.m4a"), "m4a", audioOnly = true)
        }
    }

    @Test
    fun aCancelledPassLeavesNothingBehind() {
        var cancelled = false
        val remuxer = Remuxer({ cancelled }, { cancelled = true })
        assertFailsWith(ErrorCodes.CANCELLED) {
            remuxer.run(clip.path, output("half.mp4"), "mp4", audioOnly = false)
        }
        assertEquals(setOf("clip.mp4", "clip.webm"), files())
    }
}
