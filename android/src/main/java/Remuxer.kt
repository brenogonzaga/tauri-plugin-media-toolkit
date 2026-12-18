package com.media_editor

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.os.Build
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer

/**
 * Copies tracks from one container into another, leaving the encoded media
 * untouched. Runs on the caller's thread.
 */
internal class Remuxer(
    private val isCancelled: () -> Boolean,
    private val onProgress: (Int) -> Unit
) {
    private var lastProgress = -1

    /**
     * @return where in the input the output begins, in microseconds: a copied
     * video can only start at a keyframe, so this may be before [startUs].
     */
    fun run(
        input: String,
        output: File,
        format: String,
        audioOnly: Boolean,
        startUs: Long = 0,
        endUs: Long = Long.MAX_VALUE
    ): Long {
        val muxerFormat = ContainerSupport.muxerFor(format)
        output.parentFile?.mkdirs()
        // Moved into place once complete, so a failure never costs the file
        // that was there before: the input itself, when both paths are equal.
        val partial = File(output.parentFile, OutputNaming.partial(output.name))
        try {
            val originUs = write(input, partial, muxerFormat, audioOnly, startUs, endUs)
            if (!partial.renameTo(output)) throw IOException("Could not write $output")
            report(100)
            return originUs
        } finally {
            partial.delete()
        }
    }

    private fun write(
        input: String,
        output: File,
        muxerFormat: Int,
        audioOnly: Boolean,
        startUs: Long,
        endUs: Long
    ): Long {
        val extractor = MediaInspector.open(input)
        var muxer: MediaMuxer? = null
        try {
            val tracks = selectTracks(extractor, muxerFormat, audioOnly)
            muxer = MediaMuxer(output.path, muxerFormat)
            val targets = tracks.mapValues { (_, format) -> muxer.addTrack(format) }
            tracks.values.firstNotNullOfOrNull { it.number(MediaFormat.KEY_ROTATION) }
                ?.let { muxer.setOrientationHint(it.toInt()) }
            muxer.start()
            val originUs = copySamples(extractor, muxer, tracks, targets, startUs, endUs)
            muxer.stop()
            return originUs
        } finally {
            // Throws when it was started and never got to stop.
            runCatching { muxer?.release() }
            extractor.release()
        }
    }

    /** The tracks to copy, by their index in the input. */
    private fun selectTracks(
        extractor: MediaExtractor,
        muxerFormat: Int,
        audioOnly: Boolean
    ): Map<Int, MediaFormat> {
        val tracks = extractor.trackFormats().withIndex()
            .filter { (_, format) ->
                format.mime.startsWith("audio/") ||
                    (!audioOnly && format.mime.startsWith("video/"))
            }
            .associate { it.index to it.value }

        if (tracks.isEmpty()) {
            throw if (audioOnly) {
                MediaToolkitException(ErrorCodes.NO_AUDIO_TRACK, "No audio track found")
            } else {
                MediaToolkitException(ErrorCodes.UNSUPPORTED_FORMAT, "Nothing to copy in this file")
            }
        }
        tracks.values.firstOrNull { !ContainerSupport.accepts(muxerFormat, it.mime) }?.let {
            throw MediaToolkitException(
                ErrorCodes.UNSUPPORTED_CODEC,
                "${CodecNames.of(it.mime)} cannot go into the requested container without " +
                    "re-encoding, which is not available on Android"
            )
        }
        return tracks
    }

    private fun copySamples(
        extractor: MediaExtractor,
        muxer: MediaMuxer,
        tracks: Map<Int, MediaFormat>,
        targets: Map<Int, Int>,
        startUs: Long,
        endUs: Long
    ): Long {
        val originUs = originUs(extractor, tracks.keys, startUs)
        tracks.keys.forEach(extractor::selectTrack)
        extractor.seekTo(originUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)

        val durationUs = tracks.values.maxOf { it.number(MediaFormat.KEY_DURATION)?.toLong() ?: 0L }
        val spanUs = minOf(endUs, durationUs) - originUs
        var buffer = ByteBuffer.allocate(
            tracks.values.maxOf { it.number(MediaFormat.KEY_MAX_INPUT_SIZE)?.toInt() ?: 0 }
                .coerceAtLeast(MIN_BUFFER_SIZE)
        )
        val info = MediaCodec.BufferInfo()

        while (true) {
            if (isCancelled()) {
                throw MediaToolkitException(ErrorCodes.CANCELLED, "Operation cancelled")
            }
            val track = extractor.sampleTrackIndex
            if (track < 0) break
            val timeUs = extractor.sampleTime
            if (timeUs > endUs) {
                extractor.unselectTrack(track)
                continue
            }
            // A track without keyframes of its own can begin a little earlier.
            if (timeUs >= originUs) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
                    extractor.sampleSize > buffer.capacity()
                ) {
                    buffer = ByteBuffer.allocate(extractor.sampleSize.toInt())
                }
                val size = extractor.readSampleData(buffer, 0)
                val isKeyframe = extractor.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0
                info.set(
                    0, size, timeUs - originUs,
                    if (isKeyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                )
                muxer.writeSampleData(targets.getValue(track), buffer, info)
                report(Progress.percent(timeUs, originUs, spanUs))
            }
            extractor.advance()
        }
        return originUs
    }

    /**
     * The latest point at or before [startUs] every track can start from. They
     * all have to be rebased by the same one, or sound and picture drift apart.
     */
    private fun originUs(extractor: MediaExtractor, tracks: Set<Int>, startUs: Long): Long {
        if (startUs == 0L) return 0L
        return tracks.minOf { track ->
            extractor.selectTrack(track)
            extractor.seekTo(startUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            val syncUs = extractor.sampleTime
            extractor.unselectTrack(track)
            if (syncUs < 0) startUs else minOf(syncUs, startUs)
        }
    }

    /** Samples of different tracks interleave, so timestamps go back and forth. */
    private fun report(progress: Int) {
        if (progress > lastProgress) {
            lastProgress = progress
            onProgress(progress)
        }
    }

    private companion object {
        const val MIN_BUFFER_SIZE = 1024 * 1024
    }
}
