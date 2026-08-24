package com.media_editor

import android.media.MediaMuxer

/**
 * Error codes shared with the desktop implementation, so a single `catch` in
 * the frontend can match on `code` regardless of platform.
 *
 * These strings must stay in sync with `Error::code()` in `src/error.rs`.
 */
object ErrorCodes {
    const val FILE_NOT_FOUND = "FILE_NOT_FOUND"
    const val PERMISSION_DENIED = "PERMISSION_DENIED"
    const val INSUFFICIENT_STORAGE = "INSUFFICIENT_STORAGE"
    const val UNSUPPORTED_CODEC = "UNSUPPORTED_CODEC"
    const val INVALID_TIME_RANGE = "INVALID_TIME_RANGE"
    const val UNSUPPORTED_FORMAT = "UNSUPPORTED_FORMAT"
    const val PLAYBACK_ERROR = "PLAYBACK_ERROR"
    const val EXPORT_FAILED = "EXPORT_FAILED"
    const val NO_AUDIO_TRACK = "NO_AUDIO_TRACK"
    const val NO_VIDEO_TRACK = "NO_VIDEO_TRACK"
    const val NO_MEDIA_LOADED = "NO_MEDIA_LOADED"
    const val INVALID_PATH = "INVALID_PATH"
    const val IO_ERROR = "IO_ERROR"
}

/**
 * Which containers `MediaMuxer` can actually write, and which codecs each of
 * them accepts.
 *
 * The plugin remuxes rather than transcodes on Android, so asking for a target
 * the muxer cannot hold has to be an error. Writing an MPEG-4 container to a
 * file named `.mp3` — which is what the unchecked `else -> MUXER_OUTPUT_MPEG_4`
 * fallback used to do — produces a file no player can open while reporting
 * `success: true`.
 */
object ContainerSupport {
    /** Formats that map onto a real `MediaMuxer` output, keyed by extension. */
    private val MUXERS: Map<String, Int> = mapOf(
        "mp4" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "m4v" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "m4a" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "mov" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "webm" to MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM,
        "3gp" to MediaMuxer.OutputFormat.MUXER_OUTPUT_3GPP
    )

    /**
     * Codecs each container can carry. A remux only rewrites the container, so
     * an input codec outside this set has to be rejected instead of written
     * into a file that will not decode.
     */
    private val MPEG4_CODECS = setOf(
        "video/avc", "video/hevc", "video/mp4v-es", "video/3gpp", "video/dolby-vision",
        "audio/mp4a-latm", "audio/3gpp", "audio/amr-wb", "audio/ac3", "audio/eac3"
    )

    private val WEBM_CODECS = setOf(
        "video/x-vnd.on2.vp8", "video/x-vnd.on2.vp9", "video/av01",
        "audio/vorbis", "audio/opus"
    )

    private val THREEGPP_CODECS = setOf(
        "video/3gpp", "video/avc", "video/mp4v-es",
        "audio/3gpp", "audio/amr-wb", "audio/mp4a-latm"
    )

    /** Extensions the plugin can produce on Android, for error messages. */
    val SUPPORTED_EXTENSIONS: List<String> = MUXERS.keys.sorted()

    /**
     * The `MediaMuxer.OutputFormat` for a requested extension, or `null` when
     * Android cannot write that container at all (mp3, wav, flac, ogg, aiff,
     * caf — all of which would need an encoder the platform does not ship).
     */
    fun muxerFormat(format: String?): Int? =
        MUXERS[format?.trim()?.removePrefix(".")?.lowercase()]

    /** Whether `mime` can be copied into `muxerFormat` untouched. */
    fun accepts(muxerFormat: Int, mime: String): Boolean {
        val normalized = mime.lowercase()
        return when (muxerFormat) {
            MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM -> normalized in WEBM_CODECS
            MediaMuxer.OutputFormat.MUXER_OUTPUT_3GPP -> normalized in THREEGPP_CODECS
            else -> normalized in MPEG4_CODECS
        }
    }
}

/** Derives the on-disk output path from the caller's `outputPath`. */
object OutputNaming {
    /**
     * Appends the format's extension unless the caller already wrote it.
     *
     * The comparison is case-insensitive and only ever looks at a real trailing
     * extension, so `take.1` gains `.mp4` while `clip.MP4` is left alone.
     */
    fun withExtension(outputPath: String, format: String): String {
        val ext = format.trim().removePrefix(".").lowercase()
        val current = outputPath.substringAfterLast('.', "")
        return if (current.lowercase() == ext && outputPath.contains('.')) {
            outputPath
        } else {
            "$outputPath.$ext"
        }
    }

    /**
     * A cache file name that is unique per source URI.
     *
     * Using the display name alone made two different files with the same name
     * overwrite each other in the cache.
     */
    fun cacheName(uri: String, displayName: String?): String {
        val safe = (displayName ?: "media")
            .replace(Regex("[^A-Za-z0-9._-]"), "_")
            .takeIf { it.isNotBlank() } ?: "media"
        val digest = Integer.toHexString(uri.hashCode())
        val base = safe.substringBeforeLast('.', safe)
        val ext = safe.substringAfterLast('.', "")
        return if (ext.isEmpty()) "${base}_$digest" else "${base}_$digest.$ext"
    }
}

/** Progress percentage for a remux pass. */
object Progress {
    /**
     * @param sampleTimeUs presentation time of the sample just written
     * @param startUs first timestamp included in the output
     * @param totalUs length of the output
     */
    fun percent(sampleTimeUs: Long, startUs: Long, totalUs: Long): Int {
        if (totalUs <= 0) return 0
        val done = (sampleTimeUs - startUs).coerceAtLeast(0L)
        return ((done * 100) / totalUs).coerceIn(0L, 100L).toInt()
    }

    /**
     * Progress across a multi-track remux.
     *
     * Tracks are copied one after another, so reporting each track's own
     * percentage made the caller's progress bar run 0->100 once per track and
     * jump backwards in between.
     */
    fun overall(trackIndex: Int, trackCount: Int, trackPercent: Int): Int {
        if (trackCount <= 1) return trackPercent.coerceIn(0, 100)
        val index = trackIndex.coerceIn(0, trackCount - 1)
        return ((index * 100 + trackPercent.coerceIn(0, 100)) / trackCount).coerceIn(0, 100)
    }
}

/** Validation of the caller's requested time range. */
object TimeRange {
    /**
     * Returns null when the range is usable, or the reason it is not.
     *
     * `durationMs <= 0` means the duration could not be read, in which case the
     * end bound is not enforced rather than rejecting every call.
     */
    fun reject(startMs: Long, endMs: Long, durationMs: Long): String? = when {
        startMs < 0 -> "Invalid start time: cannot be negative"
        endMs < 0 -> "Invalid end time: cannot be negative"
        startMs >= endMs -> "Invalid time range: start ${startMs}ms must be less than end ${endMs}ms"
        durationMs > 0 && endMs > durationMs ->
            "Invalid end time: ${endMs}ms exceeds the file duration of ${durationMs}ms"
        else -> null
    }
}
