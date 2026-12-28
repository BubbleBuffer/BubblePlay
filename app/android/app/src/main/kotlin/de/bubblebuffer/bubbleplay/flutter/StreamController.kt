package de.bubblebuffer.bubbleplay.flutter

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Choreographer
import android.view.Surface
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.log.CtlPassThrough
import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.protocol.CursorKind
import de.bubblebuffer.bubbleplay.protocol.CursorState
import de.bubblebuffer.bubbleplay.ui.Prefs
import io.flutter.view.TextureRegistry

/**
 * Owns the live stream on Android: one [StreamPort] (the real session), one Flutter
 * `SurfaceProducer` texture that the decoder renders into, and the input path. Video never
 * passes through Dart. Every call can come from any thread and is run on the main thread, in order.
 */
internal class StreamController(
    private val textures: TextureRegistry,
    /** Told the ctl pass-through of each new session, and null when it ends (the log upload bridge). */
    private val onCtl: (CtlPassThrough?) -> Unit = {},
    private val soft: SoftInput = SoftInput.None,
    /** The key bar has something new to draw. */
    onKeysChanged: () -> Unit = {},
    private val prefs: Prefs,
    private val opener: StreamOpener = RealStreamOpener(prefs),
    /** Told what the screen draws of the pointer; clicks are handled here. */
    pointer: PointerListener = PointerListener.None,
    density: Float = 1f,
    /** Told when a session opens and closes, and what it says about the clipboard and files. */
    private val share: ShareSession = ShareSession.None,
    grab: MouseGrab,
    /** Work or Game was switched from the keyboard. */
    switchTo: (game: Boolean) -> Unit,
    /** Switches to a monitor by its index in the PC's list. */
    pickMonitor: (index: Int) -> Unit,
    /** Another default monitor was picked. */
    defaultMonitorChanged: () -> Unit,
    cover: CoverListener = CoverListener.None,
    private val picture: VideoPicture,
    /** The snapshot has something new to show. */
    private val changed: () -> Unit,
    /** The PC of a session that opened; null when it closed. */
    private val onSession: (PcEntry?) -> Unit = {},
) : StreamHost {
    private val main = Handler(Looper.getMainLooper())

    private val timers = object : InputTimers {
        override fun now() = SystemClock.uptimeMillis()
        override fun postFrame(task: Runnable) {
            Choreographer.getInstance().postFrameCallback { task.run() }
        }

        override fun postAt(uptimeMillis: Long, task: Runnable) {
            main.postAtTime(task, uptimeMillis)
        }

        override fun cancel(task: Runnable) {
            main.removeCallbacks(task)
        }
    }

    @Volatile private var port: StreamPort? = null
    private var producer: TextureRegistry.SurfaceProducer? = null
    private var handoff: SurfaceHandoff<Surface>? = null
    @Volatile private var live = false
    private var videoWidth = 0
    private var videoHeight = 0

    /** Opens the session again as it was opened; null without one. */
    private var reopen: (() -> Unit)? = null
    @Volatile private var textureValue: Int = 0

    /** The soft keyboard, the key bar and hardware keys. */
    val keys: SessionKeys = SessionKeys({ port?.input }, soft, { prefs.keyboardLock }, onKeysChanged)
    val mouse: MouseCapture = MouseCapture(
        { port?.input }, timers, prefs, grab, { task -> main.post(task) },
        escape = { down -> keys.hardware(ESCAPE_USAGE, down) }, switchTo = switchTo,
        clicked = soft::resetContext, flush = ::flushInput, changed = ::mouseChanged,
        withModifiers = keys::buttons,
    )

    /** The PC's secure screen in the snapshot. */
    val secure: SecurePrompt = SecurePrompt({ task -> main.post(task) }, { port?.denySecurePrompt() }, changed)

    /** The default monitor and following the active window. */
    val monitors: SessionMonitors = SessionMonitors(
        prefs, { task -> main.post(task) }, pickMonitor, { port?.setFollow(it) }, defaultMonitorChanged, changed,
    )
    private val covers = StreamCovers(cover)
    private val input: StreamInput = StreamInput(
        { port?.input }, timers, prefs,
        object : PointerListener by pointer {
            override fun onButtons() = soft.resetContext()
        },
        density, mouse, keys::buttons,
    )

    /** The open session's side of a file transfer; any thread. */
    val files: FileLink? get() = port?.files

    /** For the pointer channel. */
    val pointer = PointerRouter(input)
    private val router = StreamChannelRouter(input, keys) { if (live) textureValue else null }

    /** For the method channel; the result is [StreamChannelRouter.NOT_IMPLEMENTED] for an unknown method. */
    fun handle(method: String, args: Map<String, Any?>?): Any? = router.handle(method, args)

    override fun open(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents) {
        main.post { openNow(pc, key, label, events) }
    }

    override fun close() {
        main.post { closeNow() }
    }

    override fun requestMonitor(selector: String) {
        main.post {
            soft.resetContext()
            port?.requestMonitor(selector)
        }
    }

    override fun gameMode(pcId: String) = prefs.gameModeFor(pcId)

    override fun setGameMode(game: Boolean) {
        main.post {
            mouse.setGame(game)
            port?.setGameMode(game)
        }
    }

    override fun setSoundMuted(muted: Boolean) {
        main.post { port?.setSoundMuted(muted) }
    }

    override fun stats(): StreamStats? = port?.stats()

    /** The app went to the background (false) or came back (true). */
    fun setForeground(value: Boolean) {
        main.post { port?.setForeground(value) }
    }

    /** The codec setting changed. A session keeps its codec, so one that runs with another is opened again; true then. */
    fun codecChanged(): Boolean {
        val again = reopen
        if (again == null || port?.codecOutdated != true) return false
        again()
        return true
    }

    /** The app is no longer in front: nothing may stay held on the PC, and the last frame is kept for the way back. */
    fun letGo() {
        if (live) covers.leaving { done -> picture.copy(producer?.surface, videoWidth, videoHeight, done) }
        keys.releaseModifiers()
        input.letGo()
        soft.resetContext()
    }

    private fun flushInput() = input.scheduleFlush()

    private fun mouseChanged() {
        input.captureChanged()
        changed()
    }

    private fun openNow(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents) {
        closeNow()
        val texture = textures.createSurfaceProducer()
        textureValue = texture.id().toInt()
        producer = texture
        val sink = object : SurfaceHandoff.Sink<Surface> {
            override fun attach(surface: Surface) {
                port?.attachSurface(surface)
            }

            override fun detachBlocking() {
                port?.detachSurfaceBlocking()
            }
        }
        val surfaces = SurfaceHandoff(sink) { width, height -> texture.setSize(width, height) }
        handoff = surfaces
        texture.setCallback(object : TextureRegistry.SurfaceProducer.Callback {
            override fun onSurfaceAvailable() {
                if (producer === texture) surfaces.available(texture.surface)
            }

            override fun onSurfaceCleanup() {
                if (producer !== texture) return
                surfaces.cleanup()
                covers.surfaceLost()
            }
        })
        val sharing = share
        val wrapped = object : StreamEvents by events {
            // Nothing late from a session that has ended.
            override val share: ShareEvents get() = if (producer === texture) sharing else ShareEvents.None

            override fun onStatus(status: Session.Status) {
                if (producer === texture) covers.status(status.state == Session.State.ERROR)
                events.onStatus(status)
            }

            // After the backend has the list: the default monitor is an action on it.
            override fun onMonitors(monitors: List<Session.Monitor>, error: String?) {
                events.onMonitors(monitors, error)
                if (producer === texture) this@StreamController.monitors.listed(monitors, error)
            }

            override fun onFollowCapability(enabled: Boolean) {
                if (producer === texture) monitors.followCapability(enabled)
            }

            override fun onFollowState(follow: Boolean) {
                if (producer === texture) monitors.followState(follow)
            }

            override fun onMonitorPreview(jpeg: ByteArray?) {
                if (producer === texture) covers.preview(jpeg)
            }

            override fun onVideoSize(width: Int, height: Int) {
                videoWidth = width
                videoHeight = height
                input.videoSize(width, height)
                surfaces.resize(width, height)
                events.onVideoSize(width, height)
            }

            override fun onLiveFrame() {
                live = true
                covers.liveFrame()
                events.onLiveFrame()
            }

            override fun onTypingMoved() = soft.resetContext()

            override fun onInputReady() {
                soft.resetContext()
                input.inputReady()
            }

            override fun onInputSequence(sequence: Int) = input.sequenceSent(sequence)
            override fun onCursor(state: CursorState) = input.cursor(state)
            override fun onCursorType(kind: CursorKind) = input.cursorKind(kind)

            override fun onSecureDesktop(state: SecureDesktop?) = secure.show(state)
            override fun onSecureActionResult(ok: Boolean, reason: String) = secure.result(ok, reason)

            override fun onInputLost() {
                input.inputLost()
                mouse.inputLost()
                soft.resetContext()
                // The PC let go of everything with the socket.
                keys.releaseModifiers(send = false)
                events.onInputLost()
            }
        }
        input.open(pc.id)
        mouse.open(pc.id)
        val opened = try {
            opener.open(pc, key, label, wrapped, input::scheduleFlush)
        } catch (e: Exception) {
            Log.w(TAG, "session could not be opened: ${e.javaClass.simpleName}")
            closeNow()
            return
        }
        port = opened
        reopen = { openNow(pc, key, label, events) }
        onCtl(opened.ctl)
        surfaces.bind()
        surfaces.available(texture.surface)
        opened.setGameMode(mouse.game)
        opened.start()
        share.opened()
        onSession(pc)
    }

    private fun closeNow() {
        val surfaces = handoff
        val texture = producer
        val current = port
        // The codec lets go of the surface first, while the port is still there to do it.
        surfaces?.unbind()
        soft.show(false)
        keys.releaseModifiers()
        input.letGo()
        mouse.close()
        secure.show(null)
        share.closed()
        onSession(null)
        monitors.reset()
        covers.clear()
        reopen = null
        handoff = null
        producer = null
        port = null
        live = false
        videoWidth = 0
        videoHeight = 0
        current?.stop()
        onCtl(null)
        texture?.setCallback(null)
        texture?.release()
    }

    private companion object {
        const val TAG = "BubblePlay"

        /** Esc as a USB HID usage. */
        const val ESCAPE_USAGE = 0x70029
    }
}
