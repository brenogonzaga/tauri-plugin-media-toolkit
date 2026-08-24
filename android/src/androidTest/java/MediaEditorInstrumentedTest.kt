package com.media_editor

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Device tests for the parts that need real Android framework classes.
 *
 * The pure decision logic is covered on the JVM in `MediaEditorUnitTest.kt`;
 * what is left here is whatever genuinely requires a device.
 */
@RunWith(AndroidJUnit4::class)
class MediaEditorInstrumentedTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun thePluginPackageIsTheOneTauriRegisters() {
        // `mobile.rs` registers "com.media_editor"/"MediaEditorPlugin"; a package
        // rename here would only surface as a runtime "class not found".
        assertEquals("com.media_editor", MediaEditorPlugin::class.java.`package`?.name)
        assertEquals("MediaEditorPlugin", MediaEditorPlugin::class.java.simpleName)
    }

    @Test
    fun everyCommandTheRustBridgeCallsExists() {
        // These names are the exact strings passed to run_mobile_plugin in
        // src/mobile.rs. A typo on either side is a runtime-only failure.
        val expected = listOf(
            "setupEventRelay", "getMediaInfo", "trim", "convert", "extractAudio",
            "play", "pause", "resume", "stop", "seek", "getPlaybackStatus",
            "setVolume", "selectMediaFile", "checkPermission", "requestPermission",
            "cleanupCache"
        )
        val declared = MediaEditorPlugin::class.java.methods.map { it.name }.toSet()
        for (command in expected) {
            assertTrue("missing @Command $command", command in declared)
        }
    }

    @Test
    fun aRealMuxerAcceptsWhatContainerSupportClaims() {
        // Guards the codec table against MediaMuxer's actual behaviour.
        val output = File(context.cacheDir, "container-probe.mp4")
        output.delete()
        val muxer = android.media.MediaMuxer(
            output.absolutePath,
            android.media.MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4
        )
        try {
            val format = android.media.MediaFormat.createAudioFormat(
                "audio/mp4a-latm", 44100, 2
            )
            format.setInteger(android.media.MediaFormat.KEY_AAC_PROFILE, 2)
            format.setByteBuffer("csd-0", java.nio.ByteBuffer.wrap(byteArrayOf(0x12, 0x10)))
            assertTrue(
                ContainerSupport.accepts(
                    android.media.MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
                    "audio/mp4a-latm"
                )
            )
            assertTrue(muxer.addTrack(format) >= 0)
        } finally {
            runCatching { muxer.release() }
            output.delete()
        }
    }

    @Test
    fun cacheNamesLandInsideTheCacheDirectory() {
        val name = OutputNaming.cacheName("content://provider/1", "../../escape.mp4")
        val file = File(context.cacheDir, name)
        assertEquals(
            context.cacheDir.canonicalPath,
            file.canonicalFile.parentFile?.canonicalPath
        )
    }

    @Test
    fun unsupportedFormatsHaveNoMuxer() {
        assertNull(ContainerSupport.muxerFormat("mp3"))
        assertNotNull(ContainerSupport.muxerFormat("mp4"))
    }
}
