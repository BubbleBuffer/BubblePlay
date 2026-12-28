package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.input.MetaSync
import de.bubblebuffer.bubbleplay.input.Shortcuts
import de.bubblebuffer.bubbleplay.protocol.KeyMap
import de.bubblebuffer.bubbleplay.ui.ImeDispatchCoordinator.Action
import de.bubblebuffer.bubbleplay.ui.ImeTextSender
import de.bubblebuffer.bubbleplay.ui.LatchedKeySender
import de.bubblebuffer.bubbleplay.ui.ModifierKeys
import de.bubblebuffer.bubbleplay.ui.RemoteKeyRepeats

/** The soft keyboard, as far as the keys need it; a fake in tests. */
internal interface SoftInput {
    val shown: Boolean
    fun show(value: Boolean)

    /** Forget the typed segment: the caret on the PC is somewhere else now. */
    fun resetContext()

    /** The same, asked from inside an edit; it happens once the edit is through. */
    fun resetContextAfterEdit()

    /** No soft keyboard to talk to. */
    object None : SoftInput {
        override val shown = false
        override fun show(value: Boolean) = Unit
        override fun resetContext() = Unit
        override fun resetContextAfterEdit() = Unit
    }
}

/**
 * Everything that types: the soft keyboard, the key bar and hardware keys share the sticky
 * modifiers. The rules live on `ModifierKeys`, `LatchedKeySender` and `ImeTextSender`. Main
 * thread only.
 */
internal class SessionKeys(
    private val sink: () -> InputSink?,
    private val soft: SoftInput,
    /** The keyboard lock: the PC gets the Win combinations Android leaves to the app. */
    private val lock: () -> Boolean = { false },
    /** The modifiers changed, for the key bar to draw. */
    private val changed: () -> Unit,
) {
    private val modifiers = ModifierKeys(::send)
    private val sender = LatchedKeySender(modifiers.latched, modifiers.active, ::send, changed)

    /** Hardware keys that are down: a second press of one is its repeat. */
    private val hardwareDown = HashSet<String>()
    private val metaSync = MetaSync()

    /** Android says that Win is held, with the latest hardware key; it may keep the Win key itself. */
    var metaHeld = false

    val latched: Set<String> get() = modifiers.latched
    val locked: Set<String> get() = modifiers.locked

    private fun send(code: String, up: Boolean): Boolean = sink()?.key(code, up) == true

    // ---- key bar ---------------------------------------------------------------------------

    /** One phase of a key of the bar: `down`, `repeat` (Windows does not repeat injected keys) or `up`. */
    fun barKey(code: String, phase: String) {
        if (KeyMap.descriptor(code) == null) return
        when (phase) {
            "down" -> down(code)
            "repeat" -> {
                soft.resetContext()
                send(code, false)
            }
            "up" -> up(code)
        }
    }

    /** Sets a sticky modifier to `off`, `once` or `locked`. */
    fun setModifier(code: String, state: String) {
        if (code !in KeyMap.MODIFIERS || sink() == null) return
        val now = modifiers.state(code)
        when (state) {
            "once" -> if (now == ModifierKeys.State.OFF) modifiers.tap(code)
            "locked" -> if (now != ModifierKeys.State.LOCKED) modifiers.longPress(code)
            "off" -> when (now) {
                ModifierKeys.State.LOCKED -> modifiers.tap(code)
                ModifierKeys.State.LATCHED -> modifiers.latched.remove(code)
                ModifierKeys.State.OFF -> Unit
            }
        }
        changed()
    }

    /** Lets go of every modifier. With [send] the PC is told about the locked ones. */
    fun releaseModifiers(send: Boolean = true) {
        modifiers.releaseAll(release = send)
        hardwareDown.clear()
        metaSync.reset()
        changed()
    }

    /** Pastes the phone's clipboard text on the PC. */
    fun paste(text: String): Boolean {
        soft.resetContext()
        return sink()?.paste(text) == true
    }

    /** Sends a chord of the Shortcuts list, by its place in it. */
    fun shortcut(index: Int) {
        val chord = Shortcuts.ALL.getOrNull(index) ?: return
        soft.resetContext()
        if (sink() != null) modifiers.chord(chord.mods, chord.key)
    }

    // ---- mouse buttons ---------------------------------------------------------------------

    /**
     * Runs [act], which sends the mouse buttons [mask]. A click takes the latched modifiers along
     * like a key does: down before the first button, up after the last one.
     */
    fun buttons(mask: Int, act: () -> Boolean): Boolean = when {
        mask == 0 -> sender.release(BUTTONS, act)
        sink()?.buttonMask == 0 -> sender.press(BUTTONS, act)
        else -> act()
    }

    // ---- hardware keys ---------------------------------------------------------------------

    /** A physical key. [usage] is the USB HID usage; modifiers arrive as keys of their own. */
    fun hardware(usage: Int, isDown: Boolean) {
        val code = HidKeys.code(usage) ?: return
        if (code == "MetaLeft" || code == "MetaRight") metaSync.observeMeta(code, !isDown)
        val synced = lock() && code !in KeyMap.MODIFIERS && sink() != null
        if (synced && isDown && metaSync.beforeDown(metaHeld)) send(MetaSync.META, false)
        press(code, isDown)
        if (synced && !isDown && metaSync.afterUp()) send(MetaSync.META, true)
    }

    private fun press(code: String, isDown: Boolean) {
        if (code == "Backspace" || code == "Delete") {
            // A held key does not repeat on the PC, so each repeat is a whole tap.
            if (isDown) tap(code, resetContext = true)
            return
        }
        if (!isDown) {
            hardwareDown.remove(code)
            up(code)
        } else if (hardwareDown.add(code)) down(code) else send(code, false)
    }

    // ---- soft keyboard ---------------------------------------------------------------------

    /**
     * A key event of the soft keyboard. [unicode] is the character it stands for (0: none) and
     * [chorded] whether it comes with Ctrl or Alt. Returns whether it reached the PC.
     */
    fun imeKey(code: String?, unicode: Int, chorded: Boolean, action: Action, repeats: Int, characters: String?): Boolean {
        val remote = sink()?.takeIf { it.inputOpen() } ?: return false
        val printable = unicode > 0 && !Character.isISOControl(unicode) && code != "Space"
        if (printable && !modifiers.any && !chorded) {
            // The character itself, not the key of a US layout.
            return action != Action.DOWN || remote.text(String(Character.toChars(unicode)))
        }
        if (code == null) return false
        if (code == "Backspace" || code == "Delete") {
            return when (action) {
                Action.UP -> true
                Action.DOWN -> tap(code, resetContext = false)
                Action.MULTIPLE -> tap(code, resetContext = false, count = repeats.coerceAtLeast(1))
                Action.OTHER -> false
            }
        }
        return when (action) {
            Action.DOWN -> if (repeats == 0) down(code, resetContext = false) else send(code, false)
            Action.UP -> up(code)
            Action.MULTIPLE ->
                if (code == "Enter" || code == "Tab") tap(code, resetContext = false)
                else characters != null && remote.text(characters)
            Action.OTHER -> false
        }
    }

    /** A change of the typed text: [deleteCount] characters off its end, then [insert]. */
    fun imeEdit(deleteCount: Int, insert: String): Boolean {
        val remote = sink()?.takeIf { it.inputOpen() } ?: return false
        return ImeTextSender(
            text = remote::text,
            rawTap = { remote.key(it, false) && remote.key(it, true) },
            keyTap = { tap(it, resetContext = false) },
            hasLatch = { modifiers.any },
            requestReset = soft::resetContextAfterEdit,
        ).send(deleteCount, insert)
    }

    fun imeDeleteForward(count: Int): Boolean {
        val remote = sink()?.takeIf { it.inputOpen() } ?: return false
        val sent = RemoteKeyRepeats.tap(count) { up -> remote.key("Delete", up) }
        if (!sent) soft.resetContextAfterEdit()
        return sent
    }

    // ---- presses ---------------------------------------------------------------------------

    /** A press takes the latched modifiers along: they go down first and come up after the key. */
    private fun down(code: String, resetContext: Boolean = true): Boolean {
        if (resetContext && code !in KeyMap.MODIFIERS) soft.resetContext()
        return sink() != null && sender.down(code)
    }

    private fun up(code: String): Boolean = sink() != null && sender.up(code)

    private fun tap(code: String, resetContext: Boolean, count: Int = 1): Boolean {
        if (resetContext) soft.resetContext()
        return RemoteKeyRepeats.tap(count) { up -> if (up) up(code) else down(code, resetContext = false) }
    }

    private companion object {
        /** Stands for the mouse buttons among the pressed keys; no key has this code. */
        const val BUTTONS = "MouseButtons"
    }
}
