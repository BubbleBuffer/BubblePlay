package de.bubblebuffer.bubbleplay.net

/** Where the app is, as the session needs to know it. */
internal enum class AppPlace {
    /** On screen. */
    FRONT,
    /** Behind another app or with the screen off, and the session is kept (its notification is there). */
    KEPT,
    /** Behind without anything keeping the session: the grace applies. */
    UNKEPT,
}

/**
 * What a session does while its app is in the background (phone app only): media stops at once and
 * signaling stays up. A kept session stays so for as long as it takes; one that is not kept ends after
 * a grace period. Back before that, media reopens. Session thread only. [timer] runs a task once after
 * a delay and returns its cancel function.
 */
internal class BackgroundGrace(
    private val graceMs: Long,
    private val clock: () -> Long,
    private val timer: (delayMs: Long, task: () -> Unit) -> (() -> Unit),
    private val host: Host,
) {
    interface Host {
        /** Close the media socket, decoder and audio, and release what they hold. */
        fun stopMedia()

        /** Reopen media over the live signaling session. [backgroundMs]: how long the app was away. */
        fun resumeMedia(backgroundMs: Long)

        /** The grace ran out: end the session as the app's own Disconnect does. */
        fun expired(backgroundMs: Long)
    }

    private var since = -1L
    /** When the grace started to count; -1 while the session is kept. */
    private var graceFrom = -1L
    private var cancelTimer: (() -> Unit)? = null

    /** True from the app leaving the foreground until it returns or the grace ends. */
    val inBackground get() = since >= 0

    /** The app is behind. Called again when the session stops or starts being kept. */
    fun background(kept: Boolean) {
        if (!inBackground) {
            since = clock()
            host.stopMedia()
        }
        if (kept) {
            stopCounting()
        } else if (graceFrom < 0) {
            graceFrom = clock()
            cancelTimer = timer(graceMs) { expire() }
        }
    }

    /** The app returned. False when the grace had already run out: the session is ended, nothing resumes. */
    fun foreground(): Boolean {
        if (!inBackground) return true
        val away = clock() - since
        // The timer runs on uptime, which stops in deep sleep: the clock decides, not the timer.
        if (graceFrom >= 0 && clock() - graceFrom >= graceMs) { expire(); return false }
        clear()
        host.resumeMedia(away)
        return true
    }

    /** The session ended some other way (Disconnect, error): nothing is left to fire. */
    fun cancel() = clear()

    private fun expire() {
        if (!inBackground) return
        val away = clock() - since
        clear()
        host.expired(away)
    }

    private fun stopCounting() {
        cancelTimer?.invoke()
        cancelTimer = null
        graceFrom = -1
    }

    private fun clear() {
        stopCounting()
        since = -1
    }

    companion object {
        const val GRACE_MS = 5 * 60_000L
    }
}
