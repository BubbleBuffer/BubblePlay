package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.ui.Prefs

/**
 * The settings only a phone has, behind `bubbleplay/settings`. They are the native app's [Prefs], and a
 * change takes hold in a running session as in its `StreamActivity`. Main thread only.
 */
internal class PhoneSettings(
    private val prefs: Prefs,
    /** Keeps the screen on, or lets it go dark. */
    private val screenOn: (Boolean) -> Unit,
    /** "Stay connected in the background" was switched. */
    private val backgroundChanged: () -> Unit,
    /** Another codec was picked; true when the session reconnects for it. */
    private val codecChanged: () -> Boolean,
    /** Tells Dart the settings as they are now. */
    private val push: (Map<String, Any>) -> Unit,
) {
    private var inSession = false

    /** A session opened (true) or closed: the screen is held only during one. */
    fun session(open: Boolean) {
        inSession = open
        holdScreen()
    }

    fun changed() = push(state())

    /** The `bubbleplay/settings` calls. */
    fun handle(method: String, args: Map<String, Any?>?): Any? {
        val value = args?.get("value")
        var reconnects = false
        when (method) {
            "get" -> return state()
            "startFullscreen" -> prefs.startFullscreen = value == true
            "keepScreenOn" -> {
                prefs.keepScreenOn = value == true
                holdScreen()
            }
            "stayConnected" -> {
                prefs.stayConnected = value == true
                backgroundChanged()
            }
            "codec" -> {
                prefs.codec = value.toString()
                reconnects = codecChanged()
            }
            else -> return StreamChannelRouter.NOT_IMPLEMENTED
        }
        changed()
        return reconnects
    }

    private fun holdScreen() = screenOn(inSession && prefs.keepScreenOn)

    private fun state(): Map<String, Any> = mapOf(
        "startFullscreen" to prefs.startFullscreen,
        "keepScreenOn" to prefs.keepScreenOn,
        "stayConnected" to prefs.stayConnected,
        "codec" to prefs.codec,
        "defaultMonitorName" to prefs.defaultMonitorName,
    )
}
