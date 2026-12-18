package com.media_editor

import android.media.MediaExtractor
import android.media.MediaFormat
import app.tauri.plugin.JSObject
import java.io.File
import java.io.IOException

/** Reads what a media file contains. */
internal object MediaInspector {

    /** The caller releases the extractor. */
    fun open(path: String): MediaExtractor {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
        } catch (e: IOException) {
            extractor.release()
            throw MediaToolkitException(
                ErrorCodes.UNSUPPORTED_FORMAT, "Not a media file Android can read: $path"
            )
        }
        return extractor
    }

    /** 0 when the file does not say. */
    fun durationMs(path: String): Long {
        val extractor = open(path)
        return try {
            durationMs(extractor.trackFormats())
        } finally {
            extractor.release()
        }
    }

    fun describe(path: String): JSObject {
        val extractor = open(path)
        val formats = try {
            extractor.trackFormats()
        } finally {
            extractor.release()
        }
        val audio = formats.firstOrNull { it.mime.startsWith("audio/") }
        val video = formats.firstOrNull { it.mime.startsWith("video/") }
        val file = File(path)

        // A JSObject leaves out the fields that are null.
        return JSObject().apply {
            put("path", path)
            put("mediaType", if (video != null) "video" else if (audio != null) "audio" else "unknown")
            put("durationMs", durationMs(formats))
            put("fileSize", file.length())
            put("format", file.extension.lowercase().ifEmpty { "unknown" })
            put("hasAudio", audio != null)
            put("hasVideo", video != null)
            put("audioCodec", audio?.let { CodecNames.of(it.mime) })
            put("sampleRate", audio?.number(MediaFormat.KEY_SAMPLE_RATE))
            put("channels", audio?.number(MediaFormat.KEY_CHANNEL_COUNT))
            put("audioBitrate", audio?.number(MediaFormat.KEY_BIT_RATE))
            put("videoCodec", video?.let { CodecNames.of(it.mime) })
            put("width", video?.number(MediaFormat.KEY_WIDTH))
            put("height", video?.number(MediaFormat.KEY_HEIGHT))
            put("frameRate", video?.number(MediaFormat.KEY_FRAME_RATE))
            put("videoBitrate", video?.number(MediaFormat.KEY_BIT_RATE))
        }
    }

    private fun durationMs(formats: List<MediaFormat>): Long =
        (formats.mapNotNull { it.number(MediaFormat.KEY_DURATION)?.toLong() }.maxOrNull() ?: 0L) / 1000
}

internal fun MediaExtractor.trackFormats(): List<MediaFormat> =
    (0 until trackCount).map(::getTrackFormat)

internal val MediaFormat.mime: String get() = getString(MediaFormat.KEY_MIME).orEmpty()

/** Extractors disagree on the type of a field, and the getters throw on the wrong one. */
internal fun MediaFormat.number(key: String): Number? {
    if (!containsKey(key)) return null
    return runCatching { getInteger(key) }.getOrNull()
        ?: runCatching { getLong(key) }.getOrNull()
        ?: runCatching { getFloat(key) }.getOrNull()
}
