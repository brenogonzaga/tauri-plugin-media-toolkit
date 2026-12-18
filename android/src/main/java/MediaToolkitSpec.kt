package com.media_editor

import android.media.MediaMuxer
import java.io.FileNotFoundException
import java.io.IOException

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
    const val EXPORT_FAILED = "EXPORT_FAILED"
    const val NO_AUDIO_TRACK = "NO_AUDIO_TRACK"
    const val NO_MEDIA_LOADED = "NO_MEDIA_LOADED"
    const val CANCELLED = "CANCELLED"
    const val IO_ERROR = "IO_ERROR"

    fun of(error: Throwable): String = when {
        error is MediaToolkitException -> error.code
        error is SecurityException -> PERMISSION_DENIED
        error is IOException && error.mentions("EACCES", "EPERM", "EROFS") -> PERMISSION_DENIED
        error is IOException && error.mentions("ENOSPC", "No space left") -> INSUFFICIENT_STORAGE
        error is FileNotFoundException -> FILE_NOT_FOUND
        error is IOException -> IO_ERROR
        else -> EXPORT_FAILED
    }

    private fun Throwable.mentions(vararg causes: String) =
        causes.any { message.orEmpty().contains(it, ignoreCase = true) }
}

/** A failure that already knows the code the frontend matches on. */
class MediaToolkitException(val code: String, message: String) : Exception(message)

/**
 * Which containers `MediaMuxer` can write, and which codecs each accepts.
 *
 * The plugin remuxes rather than transcodes on Android, so a target the muxer
 * cannot hold is an error: an MPEG-4 stream in a file named `.mp3` opens in
 * nothing.
 */
object ContainerSupport {
    private val MUXERS: Map<String, Int> = mapOf(
        "mp4" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "m4v" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "m4a" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "mov" to MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4,
        "webm" to MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM,
        "3gp" to MediaMuxer.OutputFormat.MUXER_OUTPUT_3GPP
    )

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

    /** The `MediaMuxer.OutputFormat` for a requested extension. */
    fun muxerFor(format: String): Int = MUXERS[format.normalized()]
        ?: throw MediaToolkitException(
            ErrorCodes.UNSUPPORTED_FORMAT,
            "Android cannot write '$format': it rewrites containers without re-encoding. " +
                "Supported here: ${MUXERS.keys.sorted().joinToString(", ")}"
        )

    /** Whether the format holds sound alone, whatever else the source has. */
    fun isAudioOnly(format: String): Boolean = format.normalized() == "m4a"

    /** Whether `mime` can be copied into `muxerFormat` untouched. */
    fun accepts(muxerFormat: Int, mime: String): Boolean = mime.lowercase() in when (muxerFormat) {
        MediaMuxer.OutputFormat.MUXER_OUTPUT_WEBM -> WEBM_CODECS
        MediaMuxer.OutputFormat.MUXER_OUTPUT_3GPP -> THREEGPP_CODECS
        else -> MPEG4_CODECS
    }

    private fun String.normalized() = trim().removePrefix(".").lowercase()
}

/** The codec names ffmpeg uses, which is what the desktop side reports. */
object CodecNames {
    private val NAMES = mapOf(
        "video/avc" to "h264",
        "video/3gpp" to "h263",
        "video/mp4v-es" to "mpeg4",
        "video/x-vnd.on2.vp8" to "vp8",
        "video/x-vnd.on2.vp9" to "vp9",
        "video/av01" to "av1",
        "audio/mp4a-latm" to "aac",
        "audio/mpeg" to "mp3",
        "audio/raw" to "pcm",
        "audio/3gpp" to "amr_nb",
        "audio/amr-wb" to "amr_wb"
    )

    fun of(mime: String): String = NAMES[mime.lowercase()] ?: mime.substringAfter('/')
}

/** Names for the files the plugin writes. */
object OutputNaming {
    /**
     * Appends the format's extension unless the caller already wrote it, so
     * `take.1` gains `.mp4` while `clip.MP4` is left alone.
     */
    fun withExtension(outputPath: String, format: String): String {
        val extension = format.trim().removePrefix(".").lowercase()
        return if (outputPath.endsWith(".$extension", ignoreCase = true)) {
            outputPath
        } else {
            "$outputPath.$extension"
        }
    }

    /** What a file is called while it is being written. */
    fun partial(name: String): String = ".partial-$name"

    /** A cache file name that is unique per document [version], not per display name. */
    fun cached(version: String, displayName: String?): String {
        val name = displayName.orEmpty().replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "media" }
        val digest = Integer.toHexString(version.hashCode())
        val extension = name.substringAfterLast('.', "")
        return if (extension.isEmpty()) {
            "${name}_$digest"
        } else {
            "${name.substringBeforeLast('.')}_$digest.$extension"
        }
    }
}

object Progress {
    /**
     * Percentage of a remux pass, which only reaches 100 once it is finished.
     *
     * @param timeUs presentation time of the sample just written
     * @param startUs first timestamp included in the output
     * @param spanUs length of the output
     */
    fun percent(timeUs: Long, startUs: Long, spanUs: Long): Int =
        if (spanUs <= 0) 0 else ((timeUs - startUs) * 100 / spanUs).coerceIn(0L, 99L).toInt()
}

object TimeRange {
    /**
     * Rejects an unusable range. An unknown duration (`<= 0`) does not enforce
     * the end bound, rather than refusing every call.
     */
    fun check(startMs: Long, endMs: Long, durationMs: Long) {
        val reason = when {
            startMs < 0 || endMs < 0 -> "times cannot be negative"
            startMs >= endMs -> "start ${startMs}ms must be less than end ${endMs}ms"
            durationMs in 1 until endMs ->
                "end ${endMs}ms exceeds the file duration of ${durationMs}ms"
            else -> return
        }
        throw MediaToolkitException(ErrorCodes.INVALID_TIME_RANGE, "Invalid time range: $reason")
    }
}
