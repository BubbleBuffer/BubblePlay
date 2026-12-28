package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject

/**
 * The default monitor and "Follow active window", by the rules of the native app's `StreamActivity`: the
 * default monitor is asked for once per session, when the PC has it, and at once when it is picked in
 * between; following shows what the PC last said, else the saved choice. Main thread only, except [fill].
 */
internal class SessionMonitors(
    private val prefs: Prefs,
    /** Runs a task on the main thread; actions come from others. */
    private val main: (() -> Unit) -> Unit,
    /** Switches to the monitor with this index in the PC's list. */
    private val pick: (index: Int) -> Unit,
    /** Asks the PC to follow the active window, or to stop. */
    private val follow: (Boolean) -> Unit,
    /** Another default monitor was picked. */
    private val defaultChanged: () -> Unit,
    private val changed: () -> Unit,
) : SessionExtras {
    private class View(val default: String, val capable: Boolean, val follow: Boolean, val wanted: Boolean)

    private var monitors = emptyList<Session.Monitor>()
    private var asked = false
    private var capable = false
    private var hostFollow: Boolean? = null

    @Volatile private var view = look()

    private fun look() = View(prefs.defaultMonitor, capable, hostFollow ?: prefs.followWindow, prefs.followWindow)

    private fun update() {
        view = look()
        changed()
    }

    /** A session begins or has ended. */
    fun reset() {
        monitors = emptyList()
        asked = false
        capable = false
        hostFollow = null
        view = look()
    }

    fun listed(list: List<Session.Monitor>, error: String?) {
        if (error != null) return
        monitors = list
        if (asked) return
        asked = true
        toDefault()
    }

    private fun toDefault() {
        val index = monitors.indexOfFirst { it.selector == prefs.defaultMonitor }
        if (index >= 0 && !monitors[index].selected) pick(index)
    }

    fun followCapability(value: Boolean) {
        capable = value
        hostFollow = null
        update()
    }

    fun followState(value: Boolean) {
        if (hostFollow == value) return
        hostFollow = value
        update()
    }

    override fun fill(state: JSONObject) {
        val now = view
        state.getJSONObject("settings")
            .put("default_monitor", now.default.ifEmpty { JSONObject.NULL })
            .put("follow_window", now.wanted)
        state.optJSONObject("session")
            ?.put("follow_window_available", now.capable)
            ?.put("follow_window", now.capable && now.follow)
    }

    override fun act(name: String, args: JSONObject) {
        when (name) {
            "SetDefaultMonitor" -> main { setDefault(if (args.isNull("value")) "" else args.getString("value")) }
            "SetFollowWindow" -> main { setFollow(args.getBoolean("value")) }
        }
    }

    private fun setDefault(selector: String) {
        if (selector == prefs.defaultMonitor) return
        prefs.setDefaultMonitor(selector, monitors.firstOrNull { it.selector == selector }?.name.orEmpty())
        defaultChanged()
        update()
        toDefault()
    }

    private fun setFollow(value: Boolean) {
        if (!capable) return
        prefs.followWindow = value
        hostFollow = null
        follow(value)
        update()
    }
}
