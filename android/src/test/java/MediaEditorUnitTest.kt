package com.media_editor

import android.media.MediaMuxer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Host-side tests for the plugin's decision logic.
 *
 * These exercise the real objects the plugin uses, so a regression in the
 * container/codec rules or the output naming fails here instead of on a device.
 */
class ContainerSupportTest {

    @Test
    fun containersAndroidCanWriteResolveToAMuxer() {
        assertEquals(
            MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
            ContainerSupport.muxerFormat("mp4")
        )
        assertEquals(
            MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
            ContainerSupport.muxerFormat("m4a")
        )
        assertEquals(
            MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM,
            ContainerSupport.muxerFormat("webm")
        )
    }

    @Test
    fun formatsAndroidCannotEncodeAreRejected() {
        // The old code fell through to MUXER_OUTPUT_MPEG_4 for all of these,
        // producing an MPEG-4 file carrying an .mp3 / .wav name.
        for (format in listOf("mp3", "wav", "flac", "ogg", "aiff", "caf")) {
            assertNull(
                "'$format' must not silently map onto an MPEG-4 muxer",
                ContainerSupport.muxerFormat(format)
            )
        }
    }

    @Test
    fun formatLookupIsCaseAndDotInsensitive() {
        assertEquals(ContainerSupport.muxerFormat("MP4"), ContainerSupport.muxerFormat("mp4"))
        assertEquals(ContainerSupport.muxerFormat(".mp4"), ContainerSupport.muxerFormat("mp4"))
        assertNull(ContainerSupport.muxerFormat(null))
        assertNull(ContainerSupport.muxerFormat(""))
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
        // Remuxing an AAC track into WebM throws inside MediaMuxer.addTrack;
        // catching it here turns a crash into a typed rejection.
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
        // Two different documents that happen to share a display name used to
        // overwrite each other in the cache.
        val a = OutputNaming.cacheName("content://provider/1", "clip.mp4")
        val b = OutputNaming.cacheName("content://provider/2", "clip.mp4")
        assertNotEquals(a, b)
        assertTrue(a.endsWith(".mp4"))
        assertTrue(b.endsWith(".mp4"))
    }

    @Test
    fun cacheNamesAreStableForTheSameUri() {
        assertEquals(
            OutputNaming.cacheName("content://provider/1", "clip.mp4"),
            OutputNaming.cacheName("content://provider/1", "clip.mp4")
        )
    }

    @Test
    fun cacheNamesSurviveMissingOrHostileDisplayNames() {
        assertTrue(OutputNaming.cacheName("content://p/1", null).isNotBlank())
        val traversal = OutputNaming.cacheName("content://p/1", "../../etc/passwd")
        assertFalse("cache names must not contain path separators", traversal.contains("/"))
    }
}

class ProgressTest {

    @Test
    fun progressRunsFromZeroToOneHundred() {
        assertEquals(0, Progress.percent(1_000, 1_000, 10_000))
        assertEquals(50, Progress.percent(6_000, 1_000, 10_000))
        assertEquals(100, Progress.percent(11_000, 1_000, 10_000))
    }

    @Test
    fun progressAcrossTracksOnlyEverMovesForward() {
        val readings = mutableListOf<Int>()
        for (track in 0 until 2) {
            for (percent in 0..100 step 10) {
                readings += Progress.overall(track, 2, percent)
            }
        }
        assertEquals(readings.sorted(), readings)
        assertEquals(0, readings.first())
        assertTrue("last reading should approach 100", readings.last() >= 95)
    }

    @Test
    fun singleTrackProgressIsUnscaled() {
        assertEquals(42, Progress.overall(0, 1, 42))
    }

    @Test
    fun overallProgressStaysInRangeForHostileInput() {
        assertEquals(100, Progress.overall(9, 2, 500))
        assertEquals(0, Progress.overall(-3, 2, -20))
    }

    @Test
    fun aMissingEndBoundStillGivesRealProgress() {
        // convert/extractAudio pass endUs = 0; the span then comes from the
        // file duration. A collapsed denominator reported 100% immediately.
        val durationUs = 60_000_000L
        assertEquals(0, Progress.percent(0, 0, durationUs))
        assertEquals(50, Progress.percent(30_000_000, 0, durationUs))
        assertEquals(100, Progress.percent(60_000_000, 0, durationUs))
    }

    @Test
    fun progressNeverLeavesItsRange() {
        assertEquals(100, Progress.percent(99_000, 0, 10_000))
        assertEquals(0, Progress.percent(-5_000, 0, 10_000))
        assertEquals(0, Progress.percent(500, 0, 0))
    }
}

class TimeRangeTest {

    @Test
    fun aUsableRangeIsAccepted() {
        assertNull(TimeRange.reject(0, 1_000, 5_000))
        assertNull(TimeRange.reject(1_000, 5_000, 5_000))
    }

    @Test
    fun negativeAndInvertedRangesAreRejected() {
        assertNotNull(TimeRange.reject(-1, 1_000, 5_000))
        assertNotNull(TimeRange.reject(0, -1, 5_000))
        assertNotNull(TimeRange.reject(1_000, 1_000, 5_000))
        assertNotNull(TimeRange.reject(2_000, 1_000, 5_000))
    }

    @Test
    fun anEndBeyondTheFileIsRejected() {
        assertNotNull(TimeRange.reject(0, 9_000, 5_000))
    }

    @Test
    fun anUnknownDurationDoesNotBlockTheCall() {
        // MediaMetadataRetriever returns nothing for some containers; refusing
        // every trim in that case would be worse than trusting the caller.
        assertNull(TimeRange.reject(0, 9_000, 0))
    }

    private fun assertNotNull(value: String?) {
        assertTrue("expected a rejection reason", value != null)
    }
}
