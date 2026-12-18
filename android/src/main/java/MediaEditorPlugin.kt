package com.media_editor

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import app.tauri.PermissionState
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
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicReference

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
}

@InvokeArg
class ConvertConfig {
    var inputPath: String = ""
    var outputPath: String = ""
    var format: String = ""
}

@InvokeArg
class PlayConfig {
    var filePath: String = ""
    var startMs: Long? = null
    var volume: Float? = null
    var loopPlayback: Boolean = false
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

    /** The export in progress, so that `cancel()` has something to stop. */
    private class Export(val operation: String) {
        @Volatile
        var cancelled = false
    }

    private val running = AtomicReference<Export?>()
    private val cache = MediaCache(activity)
    private val playback = Playback(activity) { source ->
        emit("playback-ended", JSObject().apply { put("filePath", source) })
    }

    /**
     * For whatever reads or writes files: Tauri delivers commands on the main
     * thread. It is never shut down, because the plugin outlives its activity.
     */
    private val background = Executors.newCachedThreadPool { work ->
        Thread(work, "media-toolkit").apply { isDaemon = true }
    }

    @Volatile
    private var relay: Channel? = null

    // ---------------------------------------------------------------- events

    @Command
    fun setupEventRelay(invoke: Invoke) {
        relay = invoke.parseArgs(SetupEventRelayArgs::class.java).channel
        invoke.resolve()
    }

    /** Rust turns this into the app event `media-toolkit://<event>`. */
    private fun emit(event: String, payload: JSObject) {
        relay?.send(JSObject().apply {
            put("event", event)
            put("payload", payload)
        })
    }

    // ---------------------------------------------------------------- commands

    /** Settles [invoke] with what [body] returns or throws. */
    private inline fun settle(invoke: Invoke, body: () -> JSObject?) {
        try {
            val result = body()
            if (result == null) invoke.resolve() else invoke.resolve(result)
        } catch (e: Exception) {
            reject(invoke, e)
        } catch (e: OutOfMemoryError) {
            reject(invoke, e)
        }
    }

    private fun reject(invoke: Invoke, error: Throwable) {
        Log.e(TAG, "${invoke.command} failed", error)
        invoke.reject(error.message ?: error.toString(), ErrorCodes.of(error))
    }

    @Command
    fun getMediaInfo(invoke: Invoke) = background.execute {
        settle(invoke) {
            val args = invoke.parseArgs(GetMediaInfoArgs::class.java)
            MediaInspector.describe(cache.localPath(args.filePath))
        }
    }

    @Command
    fun trim(invoke: Invoke) = export(invoke, "trim") { remuxer ->
        val config = invoke.parseArgs(TrimConfig::class.java)
        val input = cache.localPath(config.inputPath)
        TimeRange.check(config.startMs, config.endMs, MediaInspector.durationMs(input))

        val format = config.format ?: File(input).extension
        val output = File(OutputNaming.withExtension(config.outputPath, format))
        val originMs = remuxer.run(
            input, output, format,
            audioOnly = ContainerSupport.isAudioOnly(format),
            startUs = config.startMs * 1000,
            endUs = config.endMs * 1000
        ) / 1000
        result(output).apply {
            if (config.startMs - originMs > NOTICEABLE_MS) {
                put(
                    "warning",
                    "Without re-encoding, the cut can only start at a keyframe: " +
                        "it starts at ${originMs}ms instead of ${config.startMs}ms"
                )
            }
        }
    }

    @Command
    fun convert(invoke: Invoke) = export(invoke, "convert") { remuxer ->
        val config = invoke.parseArgs(ConvertConfig::class.java)
        rewrap(remuxer, config, audioOnly = ContainerSupport.isAudioOnly(config.format))
    }

    @Command
    fun extractAudio(invoke: Invoke) = export(invoke, "extractAudio") { remuxer ->
        rewrap(remuxer, invoke.parseArgs(ConvertConfig::class.java), audioOnly = true)
    }

    private fun rewrap(remuxer: Remuxer, config: ConvertConfig, audioOnly: Boolean): JSObject {
        val input = cache.localPath(config.inputPath)
        val output = File(OutputNaming.withExtension(config.outputPath, config.format))
        remuxer.run(input, output, config.format, audioOnly)
        return result(output)
    }

    private fun result(output: File) = JSObject().apply {
        put("success", true)
        put("outputPath", output.path)
        put("durationMs", MediaInspector.durationMs(output.path))
        put("fileSize", output.length())
    }

    /** One export at a time, as on every platform. */
    private fun export(invoke: Invoke, operation: String, body: (Remuxer) -> JSObject) =
        background.execute {
            settle(invoke) {
                val export = Export(operation)
                if (!running.compareAndSet(null, export)) {
                    throw MediaToolkitException(
                        ErrorCodes.EXPORT_FAILED,
                        "Another operation (${running.get()?.operation}) is already running; " +
                            "cancel it first"
                    )
                }
                try {
                    body(Remuxer(isCancelled = export::cancelled) { progress ->
                        emit("progress", JSObject().apply {
                            put("operation", operation)
                            put("progress", progress)
                        })
                    })
                } finally {
                    running.set(null)
                }
            }
        }

    @Command
    fun cancel(invoke: Invoke) = settle(invoke) {
        val export = running.get()
            ?: throw MediaToolkitException(ErrorCodes.NO_MEDIA_LOADED, "Nothing to cancel")
        export.cancelled = true
        null
    }

    @Command
    fun play(invoke: Invoke) {
        val args = invoke.parseArgs(PlayConfig::class.java)
        args.volume?.let { playback.volume = it }
        playback.play(args.filePath, args.startMs ?: 0, args.loopPlayback) { error ->
            if (error == null) invoke.resolve() else reject(invoke, error)
        }
    }

    @Command
    fun pause(invoke: Invoke) = settle(invoke) { playback.pause(); null }

    @Command
    fun resume(invoke: Invoke) = settle(invoke) { playback.resume(); null }

    @Command
    fun stop(invoke: Invoke) = settle(invoke) { playback.stop(); null }

    @Command
    fun seek(invoke: Invoke) = settle(invoke) {
        playback.seek(invoke.parseArgs(SeekConfig::class.java).positionMs)
        null
    }

    @Command
    fun setVolume(invoke: Invoke) = settle(invoke) {
        playback.volume = invoke.parseArgs(SetVolumeArgs::class.java).volume
        null
    }

    @Command
    fun getPlaybackStatus(invoke: Invoke) = settle(invoke) {
        JSObject().apply {
            put("isPlaying", playback.isPlaying)
            put("isPaused", playback.isPaused)
            put("currentPositionMs", playback.positionMs)
            put("durationMs", playback.durationMs)
            put("volume", playback.volume)
            put("filePath", playback.source)
        }
    }

    // ---------------------------------------------------------------- picker

    @Command
    fun selectMediaFile(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("video/*", "audio/*"))
        }
        startActivityForResult(invoke, intent, "onFilePickerResult")
    }

    @ActivityCallback
    fun onFilePickerResult(invoke: Invoke, result: ActivityResult) = background.execute {
        settle(invoke) {
            val uri = result.data?.data?.takeIf { result.resultCode == Activity.RESULT_OK }
                ?: throw MediaToolkitException(ErrorCodes.CANCELLED, "No file was selected")
            JSObject().apply {
                put("success", true)
                put("filePath", cache.localPath(uri.toString()))
            }
        }
    }

    // ---------------------------------------------------------------- permission

    private val permissionAliases: Array<String> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            arrayOf("video", "audio")
        } else {
            arrayOf("storage")
        }

    @Command
    fun checkPermission(invoke: Invoke) {
        val states = permissionAliases.map(::getPermissionState)
        invoke.resolve(JSObject().apply {
            put("granted", states.all { it == PermissionState.GRANTED })
            // Tauri remembers a permanent refusal, which Android itself cannot
            // tell apart from a prompt that was never shown.
            put(
                "canRequest",
                states.any {
                    it == PermissionState.PROMPT || it == PermissionState.PROMPT_WITH_RATIONALE
                }
            )
        })
    }

    @Command
    fun requestPermission(invoke: Invoke) =
        requestPermissionForAliases(permissionAliases, invoke, "onPermissionResult")

    @PermissionCallback
    fun onPermissionResult(invoke: Invoke) = checkPermission(invoke)

    // ---------------------------------------------------------------- teardown

    override fun onDestroy(activity: AppCompatActivity) {
        // Merely recreated, for a new font size say: only the window is lost.
        if (activity.isChangingConfigurations && !playback.hasWindow) return
        playback.stop()
        if (!activity.isChangingConfigurations) running.get()?.cancelled = true
    }

    private companion object {
        const val TAG = "MediaToolkit"

        /** Copied sound starts a few milliseconds early too, and nobody can tell. */
        const val NOTICEABLE_MS = 100
    }
}
