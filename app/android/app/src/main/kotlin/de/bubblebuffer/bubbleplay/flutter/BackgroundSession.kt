package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.ui.KeepAlive
import de.bubblebuffer.bubbleplay.ui.SessionService

/** The native [SessionService]; a fake in tests. */
internal interface SessionNotice {
    fun start(host: String)
    fun stop()
}

/**
 * Keeps the session open while another app is in front, as the native app's `StreamActivity` does: its
 * notification starts with the session, and as long as it is there the session runs on in full. Without
 * it (switched off, refused or ended by Android) the session gets the background grace. Main thread only.
 */
internal class BackgroundSession(
    /** The setting "Stay connected in the background". */
    private val wanted: () -> Boolean,
    private val notice: SessionNotice,
    /** Tells the session whether the app is in front. */
    private val foreground: (Boolean) -> Unit,
    /** Disconnect, from the notification. */
    private val disconnect: () -> Unit,
) : KeepAlive.Owner {
    private var open = false
    private var host = ""
    private var behind = false

    /** A session began. The app is in front, or Android refuses the notification. */
    fun opened(host: String) {
        open = true
        this.host = host
        start()
    }

    private fun start() {
        if (open && wanted() && !KeepAlive.active) notice.start(host)
    }

    /** The setting was switched: a running session gets the notification at once, or loses it. */
    fun settingChanged() {
        if (wanted()) start() else if (KeepAlive.active) notice.stop()
    }

    fun closed() {
        if (open && KeepAlive.active) notice.stop()
        open = false
    }

    /** The app is on screen (again). */
    fun shown() {
        behind = false
        foreground(true)
    }

    fun hidden() {
        behind = true
        if (!open || !KeepAlive.active) foreground(false)
    }

    override fun onKeepAliveDisconnect() = disconnect()

    override fun onKeepAliveEnded() {
        if (behind && open) foreground(false)
    }
}
