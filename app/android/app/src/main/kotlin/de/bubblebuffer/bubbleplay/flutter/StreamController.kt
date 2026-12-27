package de.bubblebuffer.bubbleplay.flutter

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Choreographer
import android.view.Surface
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.log.CtlPassThrough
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
    private val opener: StreamOpener = RealStreamOpener,
    /** Told the ctl pass-through of each new session, and null when it ends (the log upload bridge). */
    private val onCtl: (CtlPassThrough?) -> Unit = {},
    private val soft: SoftInput = SoftInput.None,
    /** The key bar has something new to draw. */
    onKeysChanged: () -> Unit = {},
    prefs: Prefs,
    /** Told what the screen draws of the pointer; clicks are handled here. */
    pointer: PointerListener = PointerListener.None,
    density: Float = 1f,
    /** Told when a session opens and closes, and what it says about the clipboard and files. */
    private val share: ShareSession = ShareSession.None,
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
    @Volatile private var picture = false
    @Volatile private var textureValue: Int = 0

    /** The soft keyboard, the key bar and hardware keys. */
    val keys = SessionKeys({ port?.input }, soft, onKeysChanged)
    private val input = StreamInput(
        { port?.input }, timers, prefs,
        object : PointerListener by pointer {
            override fun onButtons() = soft.resetContext()
        },
        density,
    )

    /** The open session's side of a file transfer; any thread. */
    val files: FileLink? get() = port?.files

    /** For the pointer channel. */
    val pointer = PointerRouter(input)
    private val router = StreamChannelRouter(input, keys) { if (picture) textureValue else null }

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

    override fun setGameMode(game: Boolean) {
        main.post { port?.setGameMode(game) }
    }

    override fun setSoundMuted(muted: Boolean) {
        main.post { port?.setSoundMuted(muted) }
    }

    override fun stats(): StreamStats? = port?.stats()

    /** The app went to the background (false) or came back (true). */
    fun setForeground(value: Boolean) {
        main.post { port?.setForeground(value) }
    }

    /** The app is no longer in front: nothing may stay held on the PC. */
    fun letGo() {
        keys.releaseModifiers()
        input.letGo()
        soft.resetContext()
    }

    private fun openNow(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents) {
        closeNow()
        val texture = textures.createSurfaceProducer()
        textureValue = texture.id().toInt()
        picture = false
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
                if (producer === texture) surfaces.cleanup()
            }
        })
        val sharing = share
        val wrapped = object : StreamEvents by events {
            // Nothing late from a session that has ended.
            override val share: ShareEvents get() = if (producer === texture) sharing else ShareEvents.None

            override fun onVideoSize(width: Int, height: Int) {
                input.videoSize(width, height)
                surfaces.resize(width, height)
                events.onVideoSize(width, height)
            }

            override fun onLiveFrame() {
                picture = true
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

            override fun onInputLost() {
                input.inputLost()
                soft.resetContext()
                // The PC let go of everything with the socket.
                keys.releaseModifiers(send = false)
                events.onInputLost()
            }
        }
        input.open(pc.id)
        val opened = try {
            opener.open(pc, key, label, wrapped, input::scheduleFlush)
        } catch (e: Exception) {
            Log.w(TAG, "session could not be opened: ${e.javaClass.simpleName}")
            closeNow()
            return
        }
        port = opened
        onCtl(opened.ctl)
        surfaces.bind()
        surfaces.available(texture.surface)
        opened.start()
        share.opened()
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
        share.closed()
        handoff = null
        producer = null
        port = null
        picture = false
        current?.stop()
        onCtl(null)
        texture?.setCallback(null)
        texture?.release()
    }

    private companion object {
        const val TAG = "BubblePlay"
    }
}
