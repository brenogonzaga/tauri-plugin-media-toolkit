package com.media_editor

import android.app.Activity
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.util.Log
import java.io.File
import java.io.FileNotFoundException

/**
 * Plays one file at a time.
 *
 * Everything here happens on the main thread, which is also where
 * `MediaPlayer` delivers its callbacks.
 */
internal class Playback(private val activity: Activity, private val onEnded: (String) -> Unit) {

    private class Track(val source: String, val player: MediaPlayer) {
        /** Settles the `play()` still waiting for the player to be ready. */
        var onStarted: ((Throwable?) -> Unit)? = null
        var screen: VideoScreen? = null
    }

    private var track: Track? = null

    /** Also applies to whatever is played next. */
    var volume = 1f
        set(value) {
            field = value.coerceIn(0f, 1f)
            track?.player?.setVolume(field, field)
        }

    /** The player, once it is ready to be controlled. */
    private val loaded: MediaPlayer?
        get() = track?.takeIf { it.onStarted == null }?.player

    val isPlaying: Boolean get() = loaded?.isPlaying == true
    val isPaused: Boolean get() = loaded != null && !isPlaying
    val positionMs: Int get() = loaded?.currentPosition ?: 0
    val source: String? get() = track?.takeIf { it.onStarted == null }?.source

    /** Whether a video is on screen, which ties it to the current activity. */
    val hasWindow: Boolean get() = track?.screen != null

    /** A live stream has no duration and reports -1. */
    val durationMs: Int get() = loaded?.duration?.coerceAtLeast(0) ?: 0

    /** Replaces whatever was playing. */
    fun play(
        source: String,
        startMs: Long,
        looping: Boolean,
        onStarted: (Throwable?) -> Unit
    ) {
        stop()
        val track = Track(source, MediaPlayer())
        this.track = track
        track.onStarted = onStarted
        track.player.apply {
            setOnPreparedListener { start(track, startMs) }
            setOnErrorListener { _, what, extra -> fail(track, "($what, $extra)") }
            setOnCompletionListener { end(track) }
            isLooping = looping
            setVolume(volume, volume)
            try {
                if (source.startsWith("content://")) {
                    setDataSource(activity, Uri.parse(source))
                } else {
                    val path = MediaCache.plainPath(source)
                    if (!File(path).exists()) {
                        throw FileNotFoundException("File not found: $source")
                    }
                    setDataSource(path)
                }
                prepareAsync()
            } catch (e: Exception) {
                started(track, e)
                release(track)
            }
        }
    }

    fun pause() = require().pause()

    fun resume() = require().start()

    fun seek(positionMs: Long) {
        val player = require()
        val target = positionMs.coerceIn(0L, player.duration.coerceAtLeast(0).toLong())
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            player.seekTo(target, MediaPlayer.SEEK_CLOSEST)
        } else {
            player.seekTo(target.toInt())
        }
    }

    fun stop() {
        val track = track ?: return
        started(
            track,
            MediaToolkitException(ErrorCodes.CANCELLED, "Stopped before the file was ready")
        )
        release(track)
    }

    private fun require(): MediaPlayer = loaded
        ?: throw MediaToolkitException(ErrorCodes.NO_MEDIA_LOADED, "Nothing is playing")

    private fun start(track: Track, startMs: Long) {
        if (track !== this.track) return
        started(track, null)
        if (startMs > 0) seek(startMs)
        // ponytail: a video started after the activity was recreated has no
        // window to appear in; track the current activity if that comes up.
        if (track.player.videoWidth > 0 && !activity.isDestroyed) {
            track.screen = VideoScreen(activity, track.player) { end(track) }.apply { show() }
        }
        track.player.start()
    }

    private fun fail(track: Track, details: String): Boolean {
        Log.e("MediaToolkit", "playback of ${track.source} failed $details")
        if (track.onStarted == null) {
            end(track)
        } else {
            val message = "Android cannot play ${track.source} $details"
            started(track, MediaToolkitException(ErrorCodes.UNSUPPORTED_FORMAT, message))
            release(track)
        }
        return true
    }

    private fun end(track: Track) {
        if (track !== this.track) return
        release(track)
        onEnded(track.source)
    }

    private fun started(track: Track, error: Throwable?) {
        val settle = track.onStarted
        track.onStarted = null
        settle?.invoke(error)
    }

    private fun release(track: Track) {
        if (track === this.track) this.track = null
        track.screen?.dismiss()
        track.player.release()
    }
}
