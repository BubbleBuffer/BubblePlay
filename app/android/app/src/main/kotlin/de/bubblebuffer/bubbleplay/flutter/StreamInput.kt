package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.input.CursorReconciler
import de.bubblebuffer.bubbleplay.input.GestureAction
import de.bubblebuffer.bubbleplay.input.PointerSpeed
import de.bubblebuffer.bubbleplay.input.RemoteInput
import de.bubblebuffer.bubbleplay.input.TouchGestures
import de.bubblebuffer.bubbleplay.input.TouchMode
import de.bubblebuffer.bubbleplay.input.Viewport
import de.bubblebuffer.bubbleplay.input.WheelAccumulator
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.protocol.CursorKind
import de.bubblebuffer.bubbleplay.protocol.CursorState
import de.bubblebuffer.bubbleplay.ui.Prefs
import kotlin.math.roundToInt

/** The part of [RemoteInput] the stream screen uses; a fake in tests. */
internal interface InputSink {
    /** Whether the PC takes input now. */
    fun inputOpen(): Boolean
    fun key(code: String, up: Boolean): Boolean

    /** Types [value] as characters, whatever the PC's keyboard layout. */
    fun text(value: String): Boolean

    /** Pastes [text]: through the PC's clipboard where it takes one, typed otherwise. */
    fun paste(text: String): Boolean
    fun absoluteNormalized(nx: Float, ny: Float)
    fun buttonsAt(x: Int, y: Int, mask: Int): Boolean
    val buttonMask: Int

    /** Buttons where the PC's cursor is. */
    fun buttons(mask: Int): Boolean
    fun motion(dx: Int, dy: Int, wheelX: Int, wheelY: Int)
    fun flushMotion(): Boolean
    fun hasPendingInput(): Boolean

    /** Movement of the cursor (not the wheel) still waits to be sent. */
    fun hasPendingCursorMotion(): Boolean

    /** Input became usable after a presented frame: resume a held transition, resync the cursor. */
    fun inputReady()

    /** The socket that carried input is gone: forget what is held, send nothing. */
    fun inputLost()
    fun releaseAll()
}

internal class RemoteInputSink(private val remote: RemoteInput, private val session: Session) : InputSink {
    override fun inputOpen() = session.inputOpen()
    override fun text(value: String) = remote.text(value)
    override fun paste(text: String) =
        if (session.clipboardEnabled()) remote.clipboard(text, paste = true, fresh = true) else remote.text(text)

    override fun key(code: String, up: Boolean) = remote.key(code, up)
    override fun absoluteNormalized(nx: Float, ny: Float) = remote.absoluteNormalized(nx, ny)
    override fun buttonsAt(x: Int, y: Int, mask: Int) = remote.buttonsAt(x, y, mask)
    override val buttonMask: Int get() = remote.buttonMask
    override fun buttons(mask: Int) = remote.buttons(mask)
    override fun motion(dx: Int, dy: Int, wheelX: Int, wheelY: Int) = remote.motion(dx, dy, wheelX, wheelY)
    override fun flushMotion() = remote.flushMotion()
    override fun hasPendingInput() = remote.hasPendingInput()
    override fun hasPendingCursorMotion() = remote.hasPendingCursorMotion()
    override fun inputReady() {
        remote.resumeAfterTransition()
        remote.cursorSync()
    }

    override fun inputLost() = remote.releaseAll(send = false)
    override fun releaseAll() = remote.releaseAll()
}

/** Frame and timer scheduling the input path needs; the main thread in production. */
internal interface InputTimers {
    fun now(): Long
    fun postFrame(task: Runnable)
    fun postAt(uptimeMillis: Long, task: Runnable)
    fun cancel(task: Runnable)
}

/** How a finger points, for the settings and the key bar. */
internal data class PointerSettings(val direct: Boolean, val speed: Int, val tapToClick: Boolean)

/**
 * What Dart draws: the picture's [zoom] and offset ([x], [y], logical pixels of the area), and the
 * PC's cursor as fractions of the picture.
 */
internal data class PointerView(
    val zoom: Float,
    val x: Float,
    val y: Float,
    val cursorX: Float,
    val cursorY: Float,
    val shown: Boolean,
    val kind: CursorKind,
)

/** Where [StreamInput] reports to. */
internal interface PointerListener {
    fun onPointerSettings(settings: PointerSettings) = Unit
    fun onPointerView(view: PointerView) = Unit

    /** A mouse button went down or up: a click can move the caret on the PC. */
    fun onButtons() = Unit

    /** A long press was recognised; the phone buzzes. */
    fun onLongPressArmed() = Unit

    object None : PointerListener
}

/**
 * Pointing from Dart into the Kotlin input path: `TouchGestures` (trackpad and direct touch),
 * `Viewport` (local zoom and pan), `PointerSpeed` and `CursorReconciler` (the cursor runs ahead of
 * the PC and settles on the PC's position). Dart sends touches relative to the whole video area and
 * draws the [PointerView]. Main thread only.
 */
internal class StreamInput(
    private val sink: () -> InputSink?,
    private val timers: InputTimers,
    private val prefs: Prefs,
    private val listener: PointerListener = PointerListener.None,
    /** Physical pixels per logical one: the thresholds of `TouchGestures` are physical, Dart's events logical. */
    density: Float = 1f,
    /** A mouse in Game mode; null where there is none. */
    private val mouse: MouseCapture? = null,
    /** Sends the buttons of a mask together with the sticky modifiers (`SessionKeys.buttons`). */
    private val withModifiers: (mask: Int, send: () -> Boolean) -> Boolean = { _, send -> send() },
) {
    private val gestures = TouchGestures(slopPx = SLOP_PX / density, pinchThresholdPx = PINCH_PX / density)
    private val viewport = Viewport()
    private val wheel = WheelAccumulator()
    private val reconciler = CursorReconciler()
    private var gain = PointerSpeed.gain(prefs.pointerSpeed)
    private var pcId = ""
    private var areaWidth = 0
    private var areaHeight = 0
    private var videoWidth = 0
    private var videoHeight = 0
    private var cursorX = CENTER
    private var cursorY = CENTER

    /** The PC's cursor is on another monitor; local movement brings it back. */
    private var cursorAway = false
    private var cursorKind = CursorKind.Arrow
    private var mouseButtons = 0
    private var flushPosted = false
    private var shownView: PointerView? = null

    private val longPress = Runnable {
        sink()?.let { apply(gestures.onLongPress(timers.now()), it) }
    }
    private val frame = Runnable {
        flushPosted = false
        val remote = sink() ?: return@Runnable
        remote.flushMotion()
        if (remote.hasPendingInput()) scheduleFlush()
    }

    // ---- session ---------------------------------------------------------------------------

    /** A session with [pc] begins: its touch mode, the picture at its size, the cursor in the middle. */
    fun open(pc: String) {
        reset()
        pcId = pc
        gestures.mode = if (prefs.directTouchFor(pc)) TouchMode.DIRECT else TouchMode.TRACKPAD
        gestures.tapToClick = prefs.tapToClick
        viewport.resetZoom()
        cursorX = CENTER
        cursorY = CENTER
        cursorAway = false
        cursorKind = CursorKind.Arrow
        settingsChanged()
        draw()
    }

    /** The stream size, to map area coordinates onto the picture. */
    fun videoSize(width: Int, height: Int) {
        videoWidth = width
        videoHeight = height
        layout()
    }

    /** The size of the video area in logical pixels. */
    fun area(width: Double, height: Double) {
        val w = width.roundToInt()
        val h = height.roundToInt()
        if (w == areaWidth && h == areaHeight) return
        areaWidth = w
        areaHeight = h
        layout()
    }

    private fun layout() {
        viewport.layout(areaWidth, areaHeight, videoWidth, videoHeight)
        draw()
    }

    /** Asks for a flush on the next frame (also what `RemoteInput` calls for deferred input). */
    fun scheduleFlush() {
        if (flushPosted) return
        flushPosted = true
        timers.postFrame(frame)
    }

    /** Forget gestures in progress and what the PC acknowledged (the session or its input socket went away). */
    fun reset() {
        timers.cancel(longPress)
        gestures.cancel()
        wheel.reset()
        reconciler.reset()
        mouseButtons = 0
    }

    /** The app is no longer in front, or the session ends: the PC releases every button and key. */
    fun letGo() {
        sink()?.releaseAll()
        reset()
    }

    /** Input works (again): the PC's next position counts. */
    fun inputReady() = reconciler.reset()

    fun inputLost() {
        reset()
        cursorKind(CursorKind.Arrow)
    }

    // ---- the PC's cursor -------------------------------------------------------------------

    /** The sequence of a packet that moves the cursor; until the PC answers it, the local position holds. */
    fun sequenceSent(sequence: Int) = reconciler.noteSent(sequence)

    fun cursor(state: CursorState) {
        // A late echo never rewinds newer queued or unacknowledged movement.
        val authoritative = reconciler.apply(state, gestures.active, sink()?.hasPendingCursorMotion() == true)
        if (!state.inBounds) {
            cursorAway = true
        } else if (authoritative) {
            cursorAway = false
            cursorX = state.x / AXIS
            cursorY = state.y / AXIS
        }
        draw()
    }

    fun cursorKind(kind: CursorKind) {
        cursorKind = kind
        draw()
    }

    /** The mouse was captured or given back. */
    fun captureChanged() = draw()

    private fun draw() {
        val view = PointerView(
            viewport.zoom, viewport.x, viewport.y, cursorX, cursorY,
            // Direct touch: the finger is the pointer. A captured mouse has none of its own.
            shown = (gestures.mode == TouchMode.TRACKPAD || mouse?.captured == true) && !cursorAway && cursorKind != CursorKind.Hidden,
            kind = cursorKind,
        )
        if (view == shownView) return
        shownView = view
        listener.onPointerView(view)
    }

    // ---- settings --------------------------------------------------------------------------

    /** Direct touch or trackpad, kept for this PC. A drag in progress ends first. */
    fun setDirect(direct: Boolean) {
        val mode = if (direct) TouchMode.DIRECT else TouchMode.TRACKPAD
        if (gestures.mode == mode) return
        timers.cancel(longPress)
        val ended = gestures.cancel()
        sink()?.let { apply(ended, it) }
        gestures.mode = mode
        if (pcId.isNotEmpty()) prefs.setDirectTouchFor(pcId, direct)
        cursorAway = false
        settingsChanged()
        draw()
    }

    fun setSpeed(level: Int) {
        prefs.pointerSpeed = level
        gain = PointerSpeed.gain(level)
        settingsChanged()
    }

    fun setTapToClick(on: Boolean) {
        prefs.tapToClick = on
        gestures.tapToClick = on
        settingsChanged()
    }

    private fun settingsChanged() = listener.onPointerSettings(
        PointerSettings(gestures.mode == TouchMode.DIRECT, prefs.pointerSpeed, gestures.tapToClick),
    )

    // ---- zoom ------------------------------------------------------------------------------

    /** Zooms by [factor] around the cursor (trackpad) or the middle of the view (direct touch). */
    fun zoomBy(factor: Double) = zoom(GestureAction.Zoom(factor.toFloat(), viewport.viewW / 2, viewport.viewH / 2))

    fun resetZoom() {
        viewport.resetZoom()
        draw()
    }

    private fun zoom(action: GestureAction.Zoom) {
        if (gestures.mode == TouchMode.TRACKPAD) viewport.zoomAround(action.scale, cursorX, cursorY)
        else viewport.zoomBy(action.scale, action.focusX, action.focusY)
        draw()
    }

    // ---- pointer events --------------------------------------------------------------------

    fun pointer(args: Map<String, Any?>) {
        val remote = sink() ?: return
        val kind = args["kind"] as? String ?: return
        val id = num(args["id"]).toInt()
        val x = num(args["x"]).toFloat()
        val y = num(args["y"]).toFloat()
        area(num(args["areaWidth"]), num(args["areaHeight"]))
        val now = timers.now()
        when {
            // Flutter: positive dy scrolls down; the wheel counts positive as up.
            kind == "scroll" -> scroll(remote, num(args["dx"]).toFloat(), -num(args["dy"]).toFloat())
            args["mouse"] == true -> mouse(remote, kind, x, y, num(args["buttons"]).toInt())
            kind == "down" -> run(gestures.down(id, x, y, now), remote)
            kind == "move" -> run(gestures.move(id, x, y), remote)
            kind == "up" -> run(gestures.up(id, now), remote)
            kind == "cancel" -> run(gestures.cancel(), remote)
        }
    }

    private fun run(actions: List<GestureAction>, remote: InputSink) {
        timers.cancel(longPress)
        gestures.longPressDeadline?.let { timers.postAt(it, longPress) }
        apply(actions, remote)
    }

    private fun apply(actions: List<GestureAction>, remote: InputSink) {
        for (action in actions) when (action) {
            is GestureAction.Move -> {
                val (dx, dy) = viewport.deltaToNormalized(action.dx * gain, action.dy * gain)
                moveTo(remote, cursorX + dx, cursorY + dy)
                // Zoomed, the view follows the cursor.
                viewport.centerOn(cursorX, cursorY)
                draw()
            }
            is GestureAction.PointAt -> pointAt(remote, action.x, action.y)
            is GestureAction.Press -> buttons(remote, remote.buttonMask or action.button)
            is GestureAction.Release -> buttons(remote, remote.buttonMask and action.button.inv())
            is GestureAction.Click -> {
                buttons(remote, action.button)
                buttons(remote, 0)
            }
            // Natural scrolling: content follows the fingers. Finger deltas are logical px.
            is GestureAction.Scroll -> scroll(remote, -action.dx, action.dy)
            is GestureAction.Zoom -> zoom(action)
            is GestureAction.Pan -> {
                viewport.pan(action.dx, action.dy)
                draw()
            }
            GestureAction.LongPressArmed -> listener.onLongPressArmed()
            GestureAction.ResetZoom -> resetZoom()
        }
    }

    /** A physical mouse points where it is over the picture, in both touch modes; in Game mode a click captures it. */
    private fun mouse(remote: InputSink, kind: String, x: Float, y: Float, mask: Int) {
        if (mouse?.pointed(press = kind == "down", mask) == true) return
        pointAt(remote, x, y)
        if (mask == mouseButtons) return
        mouseButtons = mask
        buttons(remote, mask)
    }

    private fun pointAt(remote: InputSink, x: Float, y: Float) {
        val (nx, ny) = viewport.toNormalized(x, y)
        moveTo(remote, nx, ny)
        draw()
    }

    private fun moveTo(remote: InputSink, nx: Float, ny: Float) {
        cursorX = nx.coerceIn(0f, 1f)
        cursorY = ny.coerceIn(0f, 1f)
        cursorAway = false
        remote.absoluteNormalized(cursorX, cursorY)
        scheduleFlush()
    }

    private fun scroll(remote: InputSink, dx: Float, dy: Float) {
        val (wx, wy) = wheel.add(dx * WHEEL_NOTCH / SCROLL_PX_PER_NOTCH, dy * WHEEL_NOTCH / SCROLL_PX_PER_NOTCH)
        if (wx == 0 && wy == 0) return
        remote.motion(0, 0, wx, wy)
        scheduleFlush()
    }

    private fun buttons(remote: InputSink, mask: Int) {
        listener.onButtons()
        remote.flushMotion()
        withModifiers(mask) { remote.buttonsAt((cursorX * AXIS).roundToInt(), (cursorY * AXIS).roundToInt(), mask) }
        if (remote.hasPendingInput()) scheduleFlush()
    }

    private fun num(value: Any?): Double = (value as? Number)?.toDouble() ?: 0.0

    private companion object {
        /** One notch per 40 dp of finger travel. */
        const val SCROLL_PX_PER_NOTCH = 40f
        const val WHEEL_NOTCH = 120f

        /** The thresholds of `TouchGestures`, in physical pixels. */
        const val SLOP_PX = 12f
        const val PINCH_PX = 24f

        /** The largest cursor coordinate on the wire. */
        const val AXIS = 65535f
        const val CENTER = 0.5f
    }
}
