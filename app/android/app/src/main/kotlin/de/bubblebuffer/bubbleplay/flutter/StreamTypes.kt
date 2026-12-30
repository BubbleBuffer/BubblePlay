package de.bubblebuffer.bubbleplay.flutter

import android.view.Surface
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.log.CtlPassThrough
import de.bubblebuffer.bubbleplay.net.AppPlace
import de.bubblebuffer.bubbleplay.net.ApprovalState
import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.protocol.CursorKind
import de.bubblebuffer.bubbleplay.protocol.CursorState

/** What a running session reports to the backend. All calls arrive on the main thread. */
internal interface StreamEvents {
    /** The clipboard and files of the session. */
    val share: ShareEvents get() = ShareEvents.None

    fun onStatus(status: Session.Status)
    fun onMonitors(monitors: List<Session.Monitor>, error: String?)
    fun onVideoSize(width: Int, height: Int)

    /** A live frame reached the surface (the first picture of this session). */
    fun onLiveFrame()

    /** The PC shows its secure desktop (UAC prompt, lock screen); null once it closes. */
    fun onSecureDesktop(state: SecureDesktop?) = Unit

    /** What became of asking the PC to close its prompt. */
    fun onSecureActionResult(ok: Boolean, reason: String) = Unit

    /** Whether the host streams sound (the audio toggle only does something then). */
    fun onSoundCapability(enabled: Boolean)

    /** The session learned when the PC was last seen, or why it cannot be reached (null: no problem). */
    fun onPcState(lastSeen: Long, problem: String?) = Unit

    /** Whether the PC can follow the active window, and whether it does. */
    fun onFollowCapability(enabled: Boolean) = Unit
    fun onFollowState(follow: Boolean) = Unit

    /** A picture of the monitor the PC just switched to, until its first live frame; null: take it away. */
    fun onMonitorPreview(jpeg: ByteArray?) = Unit

    /** The place typed text goes to may have changed (another desktop). */
    fun onTypingMoved() = Unit

    /** The PC takes input (again); comes before the cursor is asked for. */
    fun onInputReady() = Unit

    /** A packet that moves the cursor was sent, with this sequence. */
    fun onInputSequence(sequence: Int) = Unit

    /** Where the PC's cursor is, and which of the sent sequences that answers. */
    fun onCursor(state: CursorState) = Unit
    fun onCursorType(kind: CursorKind) = Unit

    /** The signaling socket that carried input was lost. */
    fun onInputLost() = Unit

    /** The PC asks its owner (waiting), let this device in (allowed) or ended the attempt (denied, no answer). */
    fun onApproval(state: ApprovalState) = Unit

    /** The app stayed in the background past the grace period: end the session like Disconnect. */
    fun onBackgroundExpired() = Unit
}

/** Live numbers for the `Stats` of the snapshot; null where the session does not know yet. */
internal data class StreamStats(
    val width: Int,
    val height: Int,
    val fps: Double?,
    val kbps: Double?,
    val rttMs: Long?,
    val codec: String?,
    val dropped: Long,
    /** Whether the picture is sealed end to end; null before the media socket is open. */
    val sealed: Boolean? = null,
)

/** The boundary around one real [Session] (production: [RealStreamPort]); fakes stand in for tests. */
internal interface StreamPort {
    val input: InputSink

    /** The session's ctl pass-through for the log upload; null for a port without a session. */
    val ctl: CtlPassThrough? get() = null

    /** What a file transfer needs of the session; null for a port without one. */
    val files: FileLink? get() = null
    fun start()
    fun stop()
    fun requestMonitor(selector: String)
    fun setFollow(enabled: Boolean) = Unit

    /** The codec setting now asks for another codec than this session runs with. */
    val codecOutdated: Boolean get() = false
    fun setGameMode(game: Boolean)
    fun setSoundMuted(muted: Boolean)

    /** Asks the PC to cancel its open prompt; it never approves one. */
    fun denySecurePrompt()
    fun setForeground(place: AppPlace)
    fun stats(): StreamStats
    fun attachSurface(surface: Surface)
    fun detachSurfaceBlocking()
}

/** Opens a session for [pc]; [onDeferredInput] asks for a motion flush on the next frame. */
internal fun interface StreamOpener {
    fun open(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents, onDeferredInput: () -> Unit): StreamPort
}

/** What [AppBackend] drives: the session actions of the app contract. Production: [StreamController]. */
internal interface StreamHost {
    fun open(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents)
    fun close()
    fun requestMonitor(selector: String)

    /** Whether a session with [pcId] starts in Game mode: the mode it had last. */
    fun gameMode(pcId: String): Boolean = false
    fun setGameMode(game: Boolean)
    fun setSoundMuted(muted: Boolean)
    fun stats(): StreamStats?

    /** No stream: the M1 placeholder session, for tests that do not care about video. */
    object None : StreamHost {
        override fun open(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents) = Unit
        override fun close() = Unit
        override fun requestMonitor(selector: String) = Unit
        override fun setGameMode(game: Boolean) = Unit
        override fun setSoundMuted(muted: Boolean) = Unit
        override fun stats(): StreamStats? = null
    }
}
