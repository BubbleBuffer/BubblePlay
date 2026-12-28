package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.ui.FrozenFrame

/** Draws pictures over the video (`bubbleplay/covers`); null takes one away. */
internal interface CoverListener {
    /** The last picture of a session that is coming back; [waiting] says that it reconnects. */
    fun onFrozen(jpeg: ByteArray?, waiting: Boolean)

    /** The monitor the PC just switched to, until its first live frame. */
    fun onPreview(jpeg: ByteArray?)

    object None : CoverListener {
        override fun onFrozen(jpeg: ByteArray?, waiting: Boolean) = Unit
        override fun onPreview(jpeg: ByteArray?) = Unit
    }
}

/**
 * What stands over the video while there is no live picture, as in the native app's `StreamActivity`: the
 * last frame after a trip to the background (its [FrozenFrame] decides), and the preview of a monitor.
 * The pictures stay in memory and go with the session. Main thread only.
 */
internal class StreamCovers(private val listener: CoverListener) {
    private val frozen = FrozenFrame<ByteArray>()
    private var failed = false
    private var preview = false

    /** The app leaves the screen: [copy] hands over the picture on it (null: it failed). */
    fun leaving(copy: (done: (ByteArray?) -> Unit) -> Unit) {
        val token = frozen.captureStarted() ?: return
        copy { if (frozen.captured(token, it)) showFrozen() }
    }

    fun surfaceLost() {
        if (frozen.surfaceLost()) showFrozen()
    }

    fun liveFrame() {
        if (frozen.livePresented()) listener.onFrozen(null, false)
    }

    /** [error]: the session says what is wrong instead of reconnecting. */
    fun status(error: Boolean) {
        if (error == failed) return
        failed = error
        if (frozen.showing) showFrozen()
    }

    private fun showFrozen() = listener.onFrozen(frozen.snapshot, waiting = !failed)

    fun preview(jpeg: ByteArray?) {
        if (jpeg == null && !preview) return
        preview = jpeg != null
        listener.onPreview(jpeg)
    }

    /** The session ended: the next one must not show this desktop. */
    fun clear() {
        val shown = frozen.showing
        frozen.clear()
        failed = false
        if (shown) listener.onFrozen(null, false)
        preview(null)
    }
}
