package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.AppPlace
import de.bubblebuffer.bubbleplay.ui.KeepAlive
import de.bubblebuffer.bubbleplay.ui.SessionService

/** The [SessionService]; a fake in tests. */
internal interface SessionNotice {
    fun start(host: String)
    fun stop()
}

/**
 * Keeps the session open while another app is in front: its notification starts with the session,
 * and as long as it is there the session stays connected for as long as it takes. Without it
 * (switched off, refused or ended by Android) the session gets the background grace. Picture and
 * sound stop in both cases. Main thread only.
 */
internal class BackgroundSession(
    /** The setting "Stay connected in the background". */
    private val wanted: () -> Boolean,
    private val notice: SessionNotice,
    /** Tells the session where the app is. */
    private val place: (AppPlace) -> Unit,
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
        if (behind) hidden() // a session opened again while away starts paused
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
        place(AppPlace.FRONT)
    }

    fun hidden() {
        behind = true
        place(if (open && KeepAlive.active) AppPlace.KEPT else AppPlace.UNKEPT)
    }

    override fun onKeepAliveDisconnect() = disconnect()

    override fun onKeepAliveEnded() {
        if (behind && open) place(AppPlace.UNKEPT)
    }
}
