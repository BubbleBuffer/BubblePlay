package de.bubblebuffer.bubbleplay.ui

import de.bubblebuffer.bubbleplay.protocol.KeyMap

/** Shared press/release ordering for the soft keyboard, hardware keys, the key bar and clicks. */
internal class LatchedKeySender(
    private val latches: MutableSet<String>,
    private val active: MutableMap<String, Set<String>>,
    private val send: (code: String, up: Boolean) -> Boolean,
    private val consumed: () -> Unit,
) {
    fun down(code: String): Boolean = press(code) { send(code, false) }

    fun up(code: String): Boolean = release(code) { send(code, true) }

    /** Runs [act], the press of [code], with the latched modifiers down; they come up with its [release]. */
    fun press(code: String, act: () -> Boolean): Boolean {
        if (code !in KeyMap.MODIFIERS && latches.isNotEmpty()) {
            val mods = latches.toList()
            active[code] = mods.toSet()
            if (!mods.all { send(it, false) }) return false
            latches.clear()
            consumed()
        }
        return act()
    }

    fun release(code: String, act: () -> Boolean): Boolean {
        var ok = act()
        active.remove(code)?.reversed()?.forEach { ok = send(it, true) && ok }
        return ok
    }
}
