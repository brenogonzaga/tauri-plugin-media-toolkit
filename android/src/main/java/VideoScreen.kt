package com.media_editor

import android.app.Activity
import android.app.Dialog
import android.media.MediaPlayer
import android.os.Bundle
import android.view.Gravity
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup.LayoutParams
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.MediaController

/**
 * A full-screen window for a playing video, with the system's transport
 * controls. Going back closes it.
 */
internal class VideoScreen(
    private val activity: Activity,
    private val player: MediaPlayer,
    private val onClosed: () -> Unit
) : Dialog(activity, android.R.style.Theme_Black_NoTitleBar_Fullscreen), SurfaceHolder.Callback {

    private val controls = MediaController(activity)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        val surface = SurfaceView(activity)
        surface.holder.addCallback(this)
        val frame = FrameLayout(activity)
        frame.addView(surface, FrameLayout.LayoutParams(0, 0, Gravity.CENTER))
        frame.addOnLayoutChangeListener { _, left, top, right, bottom, _, _, _, _ ->
            frame.post { fit(surface, right - left, bottom - top) }
        }
        setContentView(frame, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))

        controls.setMediaPlayer(PlayerControl(player))
        controls.setAnchorView(frame)
        setOnCancelListener { onClosed() }
    }

    /** The largest size that keeps the video's proportions. */
    private fun fit(surface: View, width: Int, height: Int) {
        val scale = minOf(
            width.toFloat() / player.videoWidth,
            height.toFloat() / player.videoHeight
        )
        val fitted = FrameLayout.LayoutParams(
            (player.videoWidth * scale).toInt(),
            (player.videoHeight * scale).toInt(),
            Gravity.CENTER
        )
        if (fitted.width != surface.width || fitted.height != surface.height) {
            surface.layoutParams = fitted
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.action == MotionEvent.ACTION_UP) {
            if (controls.isShowing) controls.hide() else controls.show()
        }
        return true
    }

    override fun dismiss() {
        controls.hide()
        super.dismiss()
    }

    override fun surfaceCreated(holder: SurfaceHolder) = player.setDisplay(holder)

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

    /** The sound goes on while the app is in the background. */
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        runCatching { player.setDisplay(null) }
    }

    private class PlayerControl(private val player: MediaPlayer) :
        MediaController.MediaPlayerControl {
        override fun start() = player.start()
        override fun pause() = player.pause()
        override fun seekTo(positionMs: Int) = player.seekTo(positionMs)
        override fun isPlaying() = player.isPlaying
        override fun getDuration() = player.duration
        override fun getCurrentPosition() = player.currentPosition
        override fun getBufferPercentage() = 100
        override fun getAudioSessionId() = player.audioSessionId
        override fun canPause() = true
        override fun canSeekBackward() = true
        override fun canSeekForward() = true
    }
}
