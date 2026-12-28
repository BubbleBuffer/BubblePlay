package de.bubblebuffer.bubbleplay.flutter

import android.view.KeyEvent
import de.bubblebuffer.bubbleplay.input.CaptureClick
import de.bubblebuffer.bubbleplay.input.PointerWheel
import de.bubblebuffer.bubbleplay.input.WheelAccumulator
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject

/** Android's pointer capture; a fake in tests. */
internal interface MouseGrab {
    fun request()
    fun release()
}

/**
 * A physical mouse in Game mode: a click on the picture captures it and is not sent, from then on
 * its movement goes to the PC as it is. Esc gives it back: at once with the keyboard lock off,
 * held for a second with it on (Esc goes to the PC then).
 * A touch and losing the window's focus give it back too. Main thread only, except [fill].
 */
internal class MouseCapture(
    private val sink: () -> InputSink?,
    private val timers: InputTimers,
    private val prefs: Prefs,
    private val grab: MouseGrab,
    /** Runs a task on the main thread; actions come from others. */
    private val main: (() -> Unit) -> Unit,
    /** Esc on its way to the PC, like any other hardware key. */
    private val escape: (down: Boolean) -> Unit,
    /** Work or Game was switched from the keyboard. */
    private val switchTo: (game: Boolean) -> Unit,
    /** A click can move the caret on the PC. */
    private val clicked: () -> Unit,
    /** Asks for a flush on the next frame. */
    private val flush: () -> Unit,
    private val changed: () -> Unit,
    /** Sends the buttons of a mask together with the sticky modifiers (`SessionKeys.buttons`). */
    private val withModifiers: (mask: Int, send: () -> Boolean) -> Boolean = { _, send -> send() },
) : SessionExtras {
    private val click = CaptureClick()
    private val wheel = WheelAccumulator()
    private var pcId = ""
    private var buttons = 0
    private var escapeSwallowed = false
    private var escapeSent = false
    private var chordSwallowed = false
    private val heldLongEnough = Runnable { grab.release() }

    @Volatile private var lock = prefs.keyboardLock

    @Volatile var captured = false
        private set
    var game = false
        private set

    // ---- session ---------------------------------------------------------------------------

    /** A session with [pc] begins, in the mode this PC had last. */
    fun open(pc: String) {
        pcId = pc
        game = prefs.gameModeFor(pc)
        buttons = 0
    }

    fun close() {
        pcId = ""
        game = false
        grab.release()
    }

    /** The PC let go of everything with the socket. */
    fun inputLost() {
        buttons = 0
    }

    fun setGame(value: Boolean) {
        if (pcId.isEmpty() || value == game) return
        game = value
        prefs.setGameModeFor(pcId, value)
        if (!value) grab.release()
    }

    // ---- mouse -----------------------------------------------------------------------------

    /** A mouse event over the picture, not captured. True in Game mode, where it does not point. */
    fun pointed(press: Boolean, mask: Int): Boolean {
        if (!game) return false
        if (press && !captured) {
            click.captureRequested(mask)
            grab.request()
        }
        return true
    }

    /** Android gave the mouse to the app, or took it back. */
    fun captureChanged(value: Boolean) {
        if (value == captured) return
        captured = value
        if (!value) {
            timers.cancel(heldLongEnough)
            click.reset()
            wheel.reset()
            sendButtons(0)
        }
        changed()
    }

    /** One captured sample: movement in pixels, the wheel in notches, the buttons that are down. */
    fun moved(dx: Int, dy: Int, wheelX: Float, wheelY: Float, mask: Int) {
        val remote = sink() ?: return
        if (dx != 0 || dy != 0) {
            remote.motion(dx, dy, 0, 0)
            flush()
        }
        val (wx, wy) = wheel.add(PointerWheel.units(wheelX), PointerWheel.units(wheelY))
        if (wx != 0 || wy != 0) {
            remote.motion(0, 0, wx, wy)
            flush()
        }
        sendButtons(click.filter(mask))
    }

    private fun sendButtons(mask: Int) {
        if (mask == buttons) return
        buttons = mask
        val remote = sink() ?: return
        clicked()
        remote.flushMotion()
        withModifiers(mask) { remote.buttons(mask) }
        if (remote.hasPendingInput()) flush()
    }

    // ---- keys ------------------------------------------------------------------------------

    /** A hardware key before the app sees it; true when it ends here. [chord]: with Ctrl, Alt and Shift. */
    fun key(code: Int, down: Boolean, first: Boolean, chord: Boolean): Boolean {
        if (sink() == null) return false
        return when (code) {
            KeyEvent.KEYCODE_M -> switched(down, first, chord)
            KeyEvent.KEYCODE_ESCAPE -> escaped(down, first)
            else -> false
        }
    }

    /** Ctrl+Alt+Shift+M switches Work and Game and never reaches the PC. */
    private fun switched(down: Boolean, first: Boolean, chord: Boolean): Boolean {
        if (down && chord) {
            chordSwallowed = true
            if (first) switchTo(!game)
            return true
        }
        if (down && first) chordSwallowed = false // its up went to another window
        val swallowed = chordSwallowed
        if (!down) chordSwallowed = false
        return swallowed
    }

    private fun escaped(down: Boolean, first: Boolean): Boolean {
        if (!down) timers.cancel(heldLongEnough)
        if (down && first) { // an up that went to another window
            escapeSwallowed = false
            escapeSent = false
        }
        if (escapeSwallowed) {
            if (!down) escapeSwallowed = false
            return true
        }
        // One that went down on the PC comes up there, also when it gave the mouse back meanwhile.
        if (escapeSent) {
            escape(down)
            if (!down) escapeSent = false
            return true
        }
        if (!captured || !down) return false
        if (!lock) {
            escapeSwallowed = true
            grab.release()
            return true
        }
        escapeSent = true
        if (first) timers.postAt(timers.now() + ESC_HOLD_MS, heldLongEnough)
        escape(true)
        return true
    }

    // ---- snapshot --------------------------------------------------------------------------

    override fun fill(state: JSONObject) {
        state.getJSONObject("settings").put("keyboard_lock", lock)
        state.optJSONObject("session")?.put("captured", captured)
    }

    override fun act(name: String, args: JSONObject) {
        if (name != "SetKeyboardLock") return
        main {
            lock = args.getBoolean("value")
            prefs.keyboardLock = lock
            timers.cancel(heldLongEnough)
            changed()
        }
    }

    private companion object {
        const val ESC_HOLD_MS = 1_000L
    }
}
