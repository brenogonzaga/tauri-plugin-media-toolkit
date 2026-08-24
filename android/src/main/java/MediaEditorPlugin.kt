package com.media_editor

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.util.Log
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

@InvokeArg
class GetMediaInfoArgs {
    var filePath: String = ""
}

@InvokeArg
class TrimConfig {
    var inputPath: String = ""
    var outputPath: String = ""
    var startMs: Long = 0
    var endMs: Long = 0
    var format: String? = null
    var audioQuality: String? = null
    var videoQuality: String? = null
    var preserveQuality: Boolean? = null
}

@InvokeArg
class ConvertConfig {
    var inputPath: String = ""
    var outputPath: String = ""
    var format: String = ""
    var audioQuality: String? = null
    var videoQuality: String? = null
}

@InvokeArg
class ExtractAudioConfig {
    var inputPath: String = ""
    var outputPath: String = ""
    var format: String = ""
    var audioQuality: String? = null
}

@InvokeArg
class PlayConfig {
    var filePath: String = ""
    var startMs: Long? = null
    var volume: Float? = null
    var loopPlayback: Boolean? = null
}

@InvokeArg
class SeekConfig {
    var positionMs: Long = 0
}

@InvokeArg
class SetVolumeArgs {
    var volume: Float = 1.0f
}

@InvokeArg
class CleanupCacheArgs {
    var maxAgeHours: Long = 24
}

@InvokeArg
class SetupEventRelayArgs {
    lateinit var channel: Channel
}

@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.READ_EXTERNAL_STORAGE], alias = "storage"),
        Permission(strings = [Manifest.permission.READ_MEDIA_VIDEO], alias = "video"),
        Permission(strings = [Manifest.permission.READ_MEDIA_AUDIO], alias = "audio")
    ]
)
class MediaEditorPlugin(private val activity: Activity) : Plugin(activity) {

    /**
     * Every command body runs here.
     *
     * Tauri dispatches Android plugin commands onto the main thread
     * (`run_on_android_context`), so muxing a file, copying a `content://` URI
     * into the cache or preparing a `MediaPlayer` inline would block the UI —
     * an ANR for anything larger than a short clip. A single-threaded executor
     * also serialises the commands against each other, which is what keeps
     * `stop()` from racing a `play()` that is still preparing.
     */
    private val worker: ExecutorService = Executors.newSingleThreadExecutor()

    private var mediaPlayer: MediaPlayer? = null
    private var currentVolume: Float = 1.0f
    private var eventChannel: Channel? = null

    /** Resolved cache paths for `content://` inputs, so a file is copied once. */
    private val resolvedPaths = ConcurrentHashMap<String, String>()

    companion object {
        private const val TAG = "MediaEditorPlugin"
        private const val BUFFER_SIZE = 1024 * 1024
    }

    init {
        Log.d(TAG, "MediaEditorPlugin init (sdk=${Build.VERSION.SDK_INT}, cache=${activity.cacheDir})")
    }

    private inline fun onWorker(invoke: Invoke, crossinline body: () -> Unit) {
        worker.execute {
            try {
                body()
            } catch (e: OutOfMemoryError) {
                Log.e(TAG, "out of memory", e)
                invoke.reject("Ran out of memory processing this file", ErrorCodes.EXPORT_FAILED)
            } catch (e: Exception) {
                Log.e(TAG, "command failed", e)
                invoke.reject(e.message ?: e.javaClass.simpleName, codeFor(e))
            }
        }
    }

    private fun codeFor(e: Exception): String = when {
        e is java.io.FileNotFoundException -> ErrorCodes.FILE_NOT_FOUND
        e is SecurityException -> ErrorCodes.PERMISSION_DENIED
        e is IOException && e.message?.contains("ENOSPC", true) == true ->
            ErrorCodes.INSUFFICIENT_STORAGE
        e is IOException && e.message?.contains("No space left", true) == true ->
            ErrorCodes.INSUFFICIENT_STORAGE
        e is IOException -> ErrorCodes.IO_ERROR
        e is IllegalArgumentException -> ErrorCodes.UNSUPPORTED_FORMAT
        else -> ErrorCodes.EXPORT_FAILED
    }

    @Command
    fun setupEventRelay(invoke: Invoke) {
        val args = invoke.parseArgs(SetupEventRelayArgs::class.java)
        eventChannel = args.channel
        invoke.resolve()
    }

    private fun emitProgress(operation: String, progress: Int) {
        val event = JSObject()
        event.put("operation", operation)
        event.put("progress", progress)
        eventChannel?.send(event)
    }

    @Command
    fun checkPermission(invoke: Invoke) {
        val granted = hasMediaPermissions()
        invoke.resolve(permissionPayload(granted))
    }

    /**
     * Requests media permissions and resolves once the user has answered.
     *
     * This goes through Tauri's own alias-based permission flow. The previous
     * implementation called `ActivityCompat.requestPermissions` directly and
     * relied on a private `handlePermissionResult` that nothing ever invoked,
     * so the promise never settled.
     */
    @Command
    fun requestPermission(invoke: Invoke) {
        if (hasMediaPermissions()) {
            invoke.resolve(permissionPayload(true))
            return
        }
        val alias = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) "video" else "storage"
        requestPermissionForAlias(alias, invoke, "onPermissionResult")
    }

    @PermissionCallback
    fun onPermissionResult(invoke: Invoke) {
        invoke.resolve(permissionPayload(hasMediaPermissions()))
    }

    private fun permissionPayload(granted: Boolean): JSObject {
        val ret = JSObject()
        ret.put("granted", granted)
        ret.put("canRequest", !granted && canRequestMediaPermissions())
        return ret
    }

    private fun hasMediaPermissions(): Boolean = getRequiredPermissions().all {
        ContextCompat.checkSelfPermission(activity, it) == PackageManager.PERMISSION_GRANTED
    }

    private fun canRequestMediaPermissions(): Boolean = getRequiredPermissions().any {
        ActivityCompat.shouldShowRequestPermissionRationale(activity, it)
    }

    private fun getRequiredPermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            arrayOf(Manifest.permission.READ_MEDIA_VIDEO, Manifest.permission.READ_MEDIA_AUDIO)
        } else {
            arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
        }

    @Command
    fun selectMediaFile(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("video/*", "audio/*"))
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                startActivityForResult(invoke, intent, "onFilePickerResult")
            } catch (e: Exception) {
                Log.e(TAG, "Error opening file picker", e)
                invoke.reject("Failed to open file picker: ${e.message}", ErrorCodes.EXPORT_FAILED)
            }
        }
    }

    @ActivityCallback
    fun onFilePickerResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK) {
            invoke.reject("File selection cancelled", ErrorCodes.FILE_NOT_FOUND)
            return
        }
        val uri = result.data?.data
        if (uri == null) {
            invoke.reject("No file selected", ErrorCodes.FILE_NOT_FOUND)
            return
        }
        // Copying the picked file can take a while for large videos, so it does
        // not belong on the thread delivering the activity result.
        onWorker(invoke) {
            val filePath = resolveFilePath(uri.toString())
            val payload = JSObject()
            payload.put("success", true)
            payload.put("filePath", filePath)
            invoke.resolve(payload)
        }
    }

    /**
     * Turns a `content://` URI into a real path by copying it into the cache.
     *
     * The result is memoized per URI: `getMediaInfo` followed by `trim` used to
     * copy the same multi-hundred-megabyte file twice.
     */
    private fun resolveFilePath(uriString: String): String {
        if (!uriString.startsWith("content://")) return uriString

        resolvedPaths[uriString]?.let { cached ->
            if (File(cached).exists()) return cached
            resolvedPaths.remove(uriString)
        }

        val uri = Uri.parse(uriString)
        val cacheFile = File(activity.cacheDir, OutputNaming.cacheName(uriString, getFileNameFromUri(uri)))

        activity.contentResolver.openInputStream(uri)?.use { input ->
            FileOutputStream(cacheFile).use { output -> input.copyTo(output) }
        } ?: throw IOException("Could not open input stream for $uriString")

        resolvedPaths[uriString] = cacheFile.absolutePath
        return cacheFile.absolutePath
    }

    private fun getFileNameFromUri(uri: Uri): String? {
        var fileName: String? = null
        activity.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameIndex = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                if (nameIndex != -1) fileName = cursor.getString(nameIndex)
            }
        }
        return fileName
    }

    private fun requireExistingInput(path: String): String {
        val resolved = resolveFilePath(path)
        if (!File(resolved).exists()) {
            throw java.io.FileNotFoundException("Input file not found: $path")
        }
        return resolved
    }


    @Command
    fun getMediaInfo(invoke: Invoke) = onWorker(invoke) {
        val args = invoke.parseArgs(GetMediaInfoArgs::class.java)
        val filePath = requireExistingInput(args.filePath)
        val file = File(filePath)

        val retriever = MediaMetadataRetriever()
        val extractor = MediaExtractor()
        try {
            retriever.setDataSource(filePath)
            extractor.setDataSource(filePath)

            val durationMs = retriever
                .extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
            val mimeType = retriever
                .extractMetadata(MediaMetadataRetriever.METADATA_KEY_MIMETYPE) ?: "unknown"

            var hasAudio = false
            var hasVideo = false
            var audioCodec: String? = null
            var videoCodec: String? = null
            var sampleRate: Int? = null
            var channels: Int? = null
            // Read per-track, not from the container: METADATA_KEY_BITRATE is the
            // whole-file figure, so reporting it as both the audio and the video
            // bitrate was wrong for every file that has both.
            var audioBitrate: Int? = null
            var videoBitrate: Int? = null
            var width: Int? = null
            var height: Int? = null
            var frameRate: Double? = null

            for (i in 0 until extractor.trackCount) {
                val format = extractor.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME) ?: continue

                if (mime.startsWith("audio/")) {
                    hasAudio = true
                    audioCodec = mime.removePrefix("audio/")
                    sampleRate = format.getIntegerOrNull(MediaFormat.KEY_SAMPLE_RATE)
                    channels = format.getIntegerOrNull(MediaFormat.KEY_CHANNEL_COUNT)
                    audioBitrate = format.getIntegerOrNull(MediaFormat.KEY_BIT_RATE)
                } else if (mime.startsWith("video/")) {
                    hasVideo = true
                    videoCodec = mime.removePrefix("video/")
                    width = format.getIntegerOrNull(MediaFormat.KEY_WIDTH)
                    height = format.getIntegerOrNull(MediaFormat.KEY_HEIGHT)
                    videoBitrate = format.getIntegerOrNull(MediaFormat.KEY_BIT_RATE)
                    // KEY_FRAME_RATE is what every encoder sets; the old
                    // METADATA_KEY_CAPTURE_FRAMERATE is only present on
                    // slow-motion captures, so it was null for normal video.
                    frameRate = format.getIntegerOrNull(MediaFormat.KEY_FRAME_RATE)?.toDouble()
                        ?: format.getFloatOrNull(MediaFormat.KEY_FRAME_RATE)?.toDouble()
                }
            }

            if (width == null || height == null) {
                width = width ?: retriever
                    .extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull()
                height = height ?: retriever
                    .extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull()
            }

            val result = JSObject()
            result.put("path", filePath)
            result.put("mediaType", if (hasVideo) "video" else if (hasAudio) "audio" else "unknown")
            result.put("durationMs", durationMs)
            result.put("fileSize", file.length())
            result.put("format", file.extension.ifEmpty { mimeType.substringAfterLast('/') })
            result.put("hasAudio", hasAudio)
            result.put("hasVideo", hasVideo)
            audioCodec?.let { result.put("audioCodec", it) }
            videoCodec?.let { result.put("videoCodec", it) }
            sampleRate?.let { result.put("sampleRate", it) }
            channels?.let { result.put("channels", it) }
            audioBitrate?.let { result.put("audioBitrate", it) }
            width?.let { result.put("width", it) }
            height?.let { result.put("height", it) }
            frameRate?.let { result.put("frameRate", it) }
            videoBitrate?.let { result.put("videoBitrate", it) }

            invoke.resolve(result)
        } finally {
            runCatching { extractor.release() }
            runCatching { retriever.release() }
        }
    }

    /**
     * One remux pass, shared by trim / convert / extractAudio.
     *
     * Every resource is released in `finally` and a failed run deletes its
     * partial output, so a crash mid-write cannot leave a truncated file that a
     * later `getMediaInfo` would happily report as valid.
     */
    private fun remux(
        inputPath: String,
        outputPath: String,
        muxerFormat: Int,
        operation: String,
        startUs: Long,
        endUs: Long,
        totalDurationUs: Long,
        audioOnly: Boolean
    ): Long {
        val outputFile = File(outputPath)
        outputFile.parentFile?.mkdirs()

        var extractor: MediaExtractor? = null
        var muxer: MediaMuxer? = null

        try {
            extractor = MediaExtractor()
            extractor.setDataSource(inputPath)
            muxer = MediaMuxer(outputPath, muxerFormat)

            val trackMap = LinkedHashMap<Int, Int>()
            var sawAudio = false
            var sawVideo = false

            for (i in 0 until extractor.trackCount) {
                val format = extractor.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME) ?: continue
                val isAudio = mime.startsWith("audio/")
                val isVideo = mime.startsWith("video/")
                if (!isAudio && !isVideo) continue
                if (audioOnly && isVideo) continue

                sawAudio = sawAudio || isAudio
                sawVideo = sawVideo || isVideo

                if (!ContainerSupport.accepts(muxerFormat, mime)) {
                    throw UnsupportedCodecException(
                        "'$mime' cannot be stored in the requested container without " +
                            "re-encoding, which this platform's muxer cannot do"
                    )
                }
                trackMap[i] = muxer.addTrack(format)
            }

            if (trackMap.isEmpty()) {
                throw if (audioOnly && !sawAudio) {
                    NoAudioTrackException("No audio track found in input file")
                } else {
                    IllegalArgumentException("No usable tracks found in input file")
                }
            }

            muxer.start()

            // Every track has to be rebased by the *same* origin. Rebasing each
            // one by its own sync point desynchronised audio from video by the
            // gap between them — up to a full GOP — because a video track seeks
            // back to its keyframe while an audio track lands on the exact
            // requested start.
            var baseUs = startUs
            if (startUs > 0) {
                for (sourceTrack in trackMap.keys) {
                    extractor.selectTrack(sourceTrack)
                    // PREVIOUS_SYNC, not CLOSEST_SYNC: the closest sync frame may
                    // sit after the requested start, and dropping the keyframe the
                    // rest of the GOP depends on made the output begin on a
                    // P-frame — black or blocky until the next keyframe.
                    extractor.seekTo(startUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                    val sync = extractor.sampleTime
                    if (sync >= 0) baseUs = minOf(baseUs, sync)
                    extractor.unselectTrack(sourceTrack)
                }
            }

            // The span the output actually covers, which is what progress is a
            // fraction of. Using `endUs - baseUs` when endUs is 0 (convert and
            // extractAudio pass no end bound) collapsed the denominator to 1, so
            // progress reported 100% from the first sample onwards.
            val spanUs = (if (endUs > 0) endUs else totalDurationUs) - baseUs
            val effectiveSpanUs = spanUs.coerceAtLeast(1L)

            var buffer = ByteBuffer.allocate(BUFFER_SIZE)
            val bufferInfo = android.media.MediaCodec.BufferInfo()
            var lastProgress = -1
            var writtenUs = 0L
            var trackIndex = 0
            val trackCount = trackMap.size

            for ((sourceTrack, targetTrack) in trackMap) {
                extractor.selectTrack(sourceTrack)
                extractor.seekTo(baseUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)

                while (true) {
                    // readSampleData throws if the buffer cannot hold the sample,
                    // and a 4K keyframe comfortably exceeds a fixed 1 MB. Growing
                    // to the size the extractor reports keeps large video working.
                    val required = extractor.sampleSize
                    if (required < 0) break
                    if (required > buffer.capacity()) {
                        buffer = ByteBuffer.allocate(required.toInt())
                    }

                    buffer.clear()
                    val sampleSize = extractor.readSampleData(buffer, 0)
                    if (sampleSize < 0) break

                    val sampleTimeUs = extractor.sampleTime
                    if (endUs > 0 && sampleTimeUs > endUs) break

                    bufferInfo.offset = 0
                    bufferInfo.size = sampleSize
                    bufferInfo.presentationTimeUs = (sampleTimeUs - baseUs).coerceAtLeast(0L)
                    bufferInfo.flags = extractor.sampleFlags

                    muxer.writeSampleData(targetTrack, buffer, bufferInfo)
                    writtenUs = maxOf(writtenUs, bufferInfo.presentationTimeUs)

                    // Tracks are copied one after another, so a per-track
                    // percentage ran 0->100 once per track and the caller's
                    // progress bar visibly went backwards.
                    val progress = Progress.overall(
                        trackIndex = trackIndex,
                        trackCount = trackCount,
                        trackPercent = Progress.percent(sampleTimeUs, baseUs, effectiveSpanUs)
                    )
                    if (progress != lastProgress) {
                        lastProgress = progress
                        emitProgress(operation, progress)
                    }

                    if (!extractor.advance()) break
                }

                extractor.unselectTrack(sourceTrack)
                trackIndex++
            }

            // The last sample sits one frame short of the nominal duration, so
            // a timestamp-derived percentage tops out at 99 and the caller's
            // progress bar never fills. Finishing means 100.
            if (lastProgress != 100) emitProgress(operation, 100)

            muxer.stop()
            return writtenUs / 1000
        } catch (e: Throwable) {
            outputFile.delete()
            throw e
        } finally {
            // release() copes with a muxer that was never stopped, and the
            // error path has already deleted the partial file.
            runCatching { muxer?.release() }
            runCatching { extractor?.release() }
        }
    }

    /** Container duration in milliseconds, or 0 when it cannot be read. */
    private fun readDurationMs(path: String): Long {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(path)
            retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
        } catch (e: Exception) {
            0L
        } finally {
            runCatching { retriever.release() }
        }
    }

    private class UnsupportedCodecException(message: String) : Exception(message)
    private class NoAudioTrackException(message: String) : Exception(message)
    private class UnsupportedFormatException(message: String) : Exception(message)

    /**
     * Resolves the requested output format to a muxer, rejecting the ones the
     * platform simply cannot write.
     */
    private fun requireMuxerFormat(format: String): Int =
        ContainerSupport.muxerFormat(format)
            ?: throw UnsupportedFormatException(
                "Android cannot write '$format'. It has no encoder for it, so the " +
                    "plugin would have to emit a mislabelled file. Supported here: " +
                    ContainerSupport.SUPPORTED_EXTENSIONS.joinToString(", ") +
                    ". Convert on the desktop side, or pick m4a/mp4."
            )

    private fun rejectTyped(invoke: Invoke, e: Exception): Boolean = when (e) {
        is UnsupportedFormatException -> {
            invoke.reject(e.message, ErrorCodes.UNSUPPORTED_FORMAT); true
        }
        is UnsupportedCodecException -> {
            invoke.reject(e.message, ErrorCodes.UNSUPPORTED_CODEC); true
        }
        is NoAudioTrackException -> {
            invoke.reject(e.message, ErrorCodes.NO_AUDIO_TRACK); true
        }
        else -> false
    }

    private inline fun editing(invoke: Invoke, crossinline body: () -> Unit) = onWorker(invoke) {
        try {
            body()
        } catch (e: Exception) {
            if (!rejectTyped(invoke, e)) throw e
        }
    }

    @Command
    fun trim(invoke: Invoke) = editing(invoke) {
        val config = invoke.parseArgs(TrimConfig::class.java)
        val inputPath = requireExistingInput(config.inputPath)

        val durationMs = readDurationMs(inputPath)

        TimeRange.reject(config.startMs, config.endMs, durationMs)?.let {
            invoke.reject(it, ErrorCodes.INVALID_TIME_RANGE)
            return@editing
        }

        val format = config.format ?: File(inputPath).extension
        val muxerFormat = requireMuxerFormat(format)
        val outputPath = OutputNaming.withExtension(config.outputPath, format)

        remux(
            inputPath = inputPath,
            outputPath = outputPath,
            muxerFormat = muxerFormat,
            operation = "trim",
            startUs = config.startMs * 1000,
            endUs = config.endMs * 1000,
            totalDurationUs = durationMs * 1000,
            audioOnly = false
        )

        invoke.resolve(operationResult(outputPath, config.endMs - config.startMs))
    }

    /**
     * Rewrites the container.
     *
     * `MediaMuxer` cannot re-encode, so this only succeeds when the source
     * codecs already fit the requested container. Anything else is rejected
     * rather than written out mislabelled — a `.mp3` that is really an MPEG-4
     * stream opens in nothing.
     */
    @Command
    fun convert(invoke: Invoke) = editing(invoke) {
        val config = invoke.parseArgs(ConvertConfig::class.java)
        val inputPath = requireExistingInput(config.inputPath)
        val muxerFormat = requireMuxerFormat(config.format)
        val outputPath = OutputNaming.withExtension(config.outputPath, config.format)

        val audioOnly = config.format.lowercase() == "m4a"
        val sourceDurationMs = readDurationMs(inputPath)
        val durationMs = remux(
            inputPath = inputPath,
            outputPath = outputPath,
            muxerFormat = muxerFormat,
            operation = "convert",
            startUs = 0,
            endUs = 0,
            totalDurationUs = sourceDurationMs * 1000,
            audioOnly = audioOnly
        )

        invoke.resolve(operationResult(outputPath, durationMs))
    }

    @Command
    fun extractAudio(invoke: Invoke) = editing(invoke) {
        val config = invoke.parseArgs(ExtractAudioConfig::class.java)
        val inputPath = requireExistingInput(config.inputPath)
        val muxerFormat = requireMuxerFormat(config.format)
        val outputPath = OutputNaming.withExtension(config.outputPath, config.format)

        val sourceDurationMs = readDurationMs(inputPath)
        val durationMs = remux(
            inputPath = inputPath,
            outputPath = outputPath,
            muxerFormat = muxerFormat,
            operation = "extractAudio",
            startUs = 0,
            endUs = 0,
            totalDurationUs = sourceDurationMs * 1000,
            audioOnly = true
        )

        invoke.resolve(operationResult(outputPath, durationMs))
    }

    private fun operationResult(outputPath: String, durationMs: Long): JSObject {
        val result = JSObject()
        result.put("success", true)
        result.put("outputPath", outputPath)
        result.put("durationMs", durationMs)
        result.put("fileSize", File(outputPath).length())
        return result
    }


    @Command
    fun play(invoke: Invoke) = onWorker(invoke) {
        val args = invoke.parseArgs(PlayConfig::class.java)
        val filePath = requireExistingInput(args.filePath)

        // Releasing the previous player is what stops two files from playing at
        // once with only the newer one reachable by pause/stop.
        releasePlayer()

        val player = MediaPlayer()
        try {
            player.setDataSource(filePath)
            player.prepare()
            val volume = (args.volume ?: currentVolume).coerceIn(0f, 1f)
            currentVolume = volume
            player.setVolume(volume, volume)
            player.isLooping = args.loopPlayback == true
            args.startMs?.let { player.seekTo(it.coerceAtLeast(0L).toInt()) }
            player.start()
        } catch (e: Exception) {
            runCatching { player.release() }
            throw e
        }
        mediaPlayer = player
        invoke.resolve()
    }

    @Command
    fun pause(invoke: Invoke) = onWorker(invoke) {
        val player = mediaPlayer
        if (player == null) {
            invoke.reject("Nothing is playing", ErrorCodes.NO_MEDIA_LOADED)
            return@onWorker
        }
        player.pause()
        invoke.resolve()
    }

    @Command
    fun resume(invoke: Invoke) = onWorker(invoke) {
        val player = mediaPlayer
        if (player == null) {
            invoke.reject("Nothing is playing", ErrorCodes.NO_MEDIA_LOADED)
            return@onWorker
        }
        player.start()
        invoke.resolve()
    }

    @Command
    fun stop(invoke: Invoke) = onWorker(invoke) {
        releasePlayer()
        invoke.resolve()
    }

    @Command
    fun seek(invoke: Invoke) = onWorker(invoke) {
        val config = invoke.parseArgs(SeekConfig::class.java)
        val player = mediaPlayer
        if (player == null) {
            invoke.reject("Nothing is playing", ErrorCodes.NO_MEDIA_LOADED)
            return@onWorker
        }
        player.seekTo(config.positionMs.coerceAtLeast(0L).toInt())
        invoke.resolve()
    }

    @Command
    fun getPlaybackStatus(invoke: Invoke) = onWorker(invoke) {
        val player = mediaPlayer
        val result = JSObject()
        if (player == null) {
            result.put("isPlaying", false)
            result.put("isPaused", false)
            result.put("currentPositionMs", 0)
            result.put("durationMs", 0)
            result.put("volume", currentVolume)
        } else {
            val isPlaying = runCatching { player.isPlaying }.getOrDefault(false)
            val position = runCatching { player.currentPosition }.getOrDefault(0).coerceAtLeast(0)
            // MediaPlayer reports -1 for streams of unknown length; the Rust
            // model's `durationMs` is unsigned, so a negative would fail to
            // deserialize and turn a working call into an error.
            val duration = runCatching { player.duration }.getOrDefault(0).coerceAtLeast(0)
            result.put("isPlaying", isPlaying)
            result.put("isPaused", !isPlaying && position > 0)
            result.put("currentPositionMs", position)
            result.put("durationMs", duration)
            result.put("volume", currentVolume)
        }
        invoke.resolve(result)
    }

    @Command
    fun setVolume(invoke: Invoke) = onWorker(invoke) {
        val args = invoke.parseArgs(SetVolumeArgs::class.java)
        currentVolume = args.volume.coerceIn(0f, 1f)
        mediaPlayer?.setVolume(currentVolume, currentVolume)
        invoke.resolve()
    }

    private fun releasePlayer() {
        mediaPlayer?.let { player ->
            runCatching { if (player.isPlaying) player.stop() }
            runCatching { player.release() }
        }
        mediaPlayer = null
    }

    @Command
    fun cleanupCache(invoke: Invoke) = onWorker(invoke) {
        val args = invoke.parseArgs(CleanupCacheArgs::class.java)
        val maxAgeMs = args.maxAgeHours.coerceAtLeast(0L) * 60 * 60 * 1000L
        val now = System.currentTimeMillis()
        var filesDeleted = 0
        var bytesFreed = 0L

        activity.cacheDir.listFiles()?.forEach { file ->
            if (file.isFile && now - file.lastModified() > maxAgeMs) {
                val size = file.length()
                if (file.delete()) {
                    filesDeleted++
                    bytesFreed += size
                    resolvedPaths.entries.removeAll { it.value == file.absolutePath }
                }
            }
        }

        // These key names are the `CleanupResult` contract in src/models.rs.
        // They used to be `cleanedFiles`/`cleanedBytes`, which failed to
        // deserialize and turned every successful cleanup into an error.
        val ret = JSObject()
        ret.put("success", true)
        ret.put("filesDeleted", filesDeleted)
        ret.put("bytesFreed", bytesFreed)
        invoke.resolve(ret)
    }

    override fun onDestroy(activity: AppCompatActivity) {
        releasePlayer()
        worker.shutdownNow()
        super.onDestroy(activity)
    }
}

private fun MediaFormat.getIntegerOrNull(key: String): Int? =
    if (containsKey(key)) runCatching { getInteger(key) }.getOrNull() else null

private fun MediaFormat.getFloatOrNull(key: String): Float? =
    if (containsKey(key)) runCatching { getFloat(key) }.getOrNull() else null
