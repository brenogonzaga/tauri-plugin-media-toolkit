package com.media_editor

import android.media.MediaMuxer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.FileNotFoundException
import java.io.IOException

private fun codeOf(block: () -> Unit): String =
    assertThrows(MediaToolkitException::class.java) { block() }.code

class ContainerSupportTest {

    @Test
    fun containersAndroidCanWriteResolveToAMuxer() {
        assertEquals(
            MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4, ContainerSupport.muxerFor("mp4")
        )
        assertEquals(
            MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM, ContainerSupport.muxerFor(".WebM")
        )
    }

    @Test
    fun formatsAndroidCannotEncodeAreRejected() {
        for (format in listOf("mp3", "wav", "flac", "ogg", "aiff", "caf", "")) {
            assertEquals(
                "'$format' must not silently become an MPEG-4 file",
                ErrorCodes.UNSUPPORTED_FORMAT,
                codeOf { ContainerSupport.muxerFor(format) }
            )
        }
    }

    @Test
    fun onlyM4aLeavesThePictureOut() {
        assertTrue(ContainerSupport.isAudioOnly("M4A"))
        assertFalse(ContainerSupport.isAudioOnly("mp4"))
    }

    @Test
    fun mpeg4AcceptsItsOwnCodecsAndRefusesWebmOnes() {
        val mp4 = MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4
        assertTrue(ContainerSupport.accepts(mp4, "video/avc"))
        assertTrue(ContainerSupport.accepts(mp4, "audio/mp4a-latm"))
        assertFalse(ContainerSupport.accepts(mp4, "audio/vorbis"))
        assertFalse(ContainerSupport.accepts(mp4, "video/x-vnd.on2.vp9"))
    }

    @Test
    fun webmRefusesAac() {
        val webm = MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM
        assertFalse(ContainerSupport.accepts(webm, "audio/mp4a-latm"))
        assertTrue(ContainerSupport.accepts(webm, "audio/opus"))
        assertTrue(ContainerSupport.accepts(webm, "video/x-vnd.on2.vp8"))
    }

    @Test
    fun codecMatchingIgnoresCase() {
        val mp4 = MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4
        assertTrue(ContainerSupport.accepts(mp4, "Video/AVC"))
    }
}

class OutputNamingTest {

    @Test
    fun theExtensionIsAddedOnce() {
        assertEquals("/a/b.mp4", OutputNaming.withExtension("/a/b", "mp4"))
        assertEquals("/a/b.mp4", OutputNaming.withExtension("/a/b.mp4", "mp4"))
        assertEquals("/a/b.MP4", OutputNaming.withExtension("/a/b.MP4", "mp4"))
    }

    @Test
    fun aDotInsideTheNameIsNotAnExtensionMatch() {
        assertEquals("/a/take.1.mp4", OutputNaming.withExtension("/a/take.1", "mp4"))
    }

    @Test
    fun cacheNamesAreUniquePerUriNotPerDisplayName() {
        val a = OutputNaming.cached("content://provider/1", "clip.mp4")
        val b = OutputNaming.cached("content://provider/2", "clip.mp4")
        assertNotEquals(a, b)
        assertTrue(a.endsWith(".mp4"))
        assertTrue(b.endsWith(".mp4"))
    }

    @Test
    fun cacheNamesAreStableForTheSameUri() {
        assertEquals(
            OutputNaming.cached("content://provider/1", "clip.mp4"),
            OutputNaming.cached("content://provider/1", "clip.mp4")
        )
    }

    @Test
    fun cacheNamesSurviveMissingOrHostileDisplayNames() {
        assertTrue(OutputNaming.cached("content://p/1", null).isNotBlank())
        val traversal = OutputNaming.cached("content://p/1", "../../etc/passwd")
        assertFalse("cache names must not contain path separators", traversal.contains("/"))
    }
}

class ProgressTest {

    @Test
    fun progressIsAFractionOfTheOutput() {
        assertEquals(0, Progress.percent(1_000, 1_000, 10_000))
        assertEquals(50, Progress.percent(6_000, 1_000, 10_000))
    }

    @Test
    fun onlyTheEndOfThePassReachesOneHundred() {
        assertEquals(99, Progress.percent(99_000, 0, 10_000))
        assertEquals(0, Progress.percent(-5_000, 0, 10_000))
        assertEquals(0, Progress.percent(500, 0, 0))
    }
}

class TimeRangeTest {

    @Test
    fun aUsableRangeIsAccepted() {
        TimeRange.check(0, 1_000, 5_000)
        TimeRange.check(1_000, 5_000, 5_000)
    }

    @Test
    fun unusableRangesAreRejected() {
        val ranges = listOf(-1L to 1_000L, 0L to -1L, 1_000L to 1_000L, 2_000L to 1_000L, 0L to 9_000L)
        for ((start, end) in ranges) {
            assertEquals(
                "$start..$end",
                ErrorCodes.INVALID_TIME_RANGE,
                codeOf { TimeRange.check(start, end, 5_000) }
            )
        }
    }

    @Test
    fun anUnknownDurationDoesNotBlockTheCall() = TimeRange.check(0, 9_000, 0)
}

class ErrorCodesTest {

    @Test
    fun failuresMapToTheSharedVocabulary() {
        val codes = mapOf(
            MediaToolkitException(ErrorCodes.CANCELLED, "x") to ErrorCodes.CANCELLED,
            FileNotFoundException("/x: open failed: ENOENT") to ErrorCodes.FILE_NOT_FOUND,
            FileNotFoundException("/x: open failed: EACCES (Permission denied)") to
                ErrorCodes.PERMISSION_DENIED,
            IOException("write failed: ENOSPC (No space left on device)") to
                ErrorCodes.INSUFFICIENT_STORAGE,
            IOException() to ErrorCodes.IO_ERROR,
            IllegalStateException("Failed to stop the muxer") to ErrorCodes.EXPORT_FAILED
        )
        for ((error, code) in codes) assertEquals(error.toString(), code, ErrorCodes.of(error))
    }
}

class CodecNamesTest {

    @Test
    fun codecsAreNamedAsOnDesktop() {
        assertEquals("h264", CodecNames.of("video/avc"))
        assertEquals("aac", CodecNames.of("audio/mp4a-latm"))
        assertEquals("opus", CodecNames.of("audio/opus"))
    }
}
