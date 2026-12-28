package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.ui.Prefs
import de.bubblebuffer.bubbleplay.ui.RemoteClipboard

/** The phone's clipboard. Only when it changed is read here, never what it holds. */
internal interface PhoneClipboard {
    val timestamp: Long?
    fun write(text: String)
}

/**
 * Text the PC copied, on its way to the phone's clipboard. When it may be written is decided by the
 * native app's [RemoteClipboard]; the calls follow `StreamActivity`. Main thread only.
 */
internal class SessionClipboard(
    private val prefs: Prefs,
    private val phone: PhoneClipboard,
    private val changed: () -> Unit,
) {
    private val remote = RemoteClipboard().also { it.automatic = prefs.autoCopyRemoteClipboard }

    /** The PC's text waits for "Copy remote clipboard". */
    val pending: Boolean get() = remote.row.enabled
    val automatic: Boolean get() = remote.automatic

    fun receive(text: String) {
        remote.receive(text)
        apply()
    }

    /** The app is in front with the window's focus, or not. */
    fun setForeground(value: Boolean) {
        remote.foreground = value
        if (value) {
            observe()
            apply()
        }
    }

    /** The phone's clipboard changed: a newer copy of the phone wins over the PC's text. */
    fun phoneChanged() {
        observe()
        changed()
    }

    /** The person used the phone's clipboard, or the session ended: the PC's text is dropped. */
    fun localAction() {
        remote.localAction()
        changed()
    }

    fun copy() {
        remote.take()?.let(::write)
        changed()
    }

    fun setAutomatic(value: Boolean) {
        prefs.autoCopyRemoteClipboard = value
        remote.automatic = value
        observe()
        apply()
    }

    private fun observe() {
        // Android tells an app in the background nothing about the clipboard.
        if (remote.foreground) remote.observeLocal(phone.timestamp)
    }

    private fun apply() {
        remote.takeAutomatic()?.let(::write)
        changed()
    }

    private fun write(text: String) {
        phone.write(text)
        // Remember our own write before its change callback arrives.
        remote.rememberWrite(phone.timestamp)
    }
}
