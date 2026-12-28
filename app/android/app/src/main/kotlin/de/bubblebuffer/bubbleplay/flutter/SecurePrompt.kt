package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.SecureDesktop
import org.json.JSONObject

/**
 * The PC's secure screen (UAC prompt, lock screen) in the snapshot, with the Deny button, by the
 * rules of the native app's `SecureBanner`. Changes on the main thread only.
 */
internal class SecurePrompt(
    /** Runs a task on the main thread; actions come from others. */
    private val main: (() -> Unit) -> Unit,
    /** Asks the PC to close the prompt. It can never approve one. */
    private val deny: () -> Unit,
    private val changed: () -> Unit,
) : SessionExtras {
    private data class View(val state: SecureDesktop, val pending: Boolean = false, val error: String = "")

    @Volatile private var view: View? = null
        set(value) {
            field = value
            changed()
        }

    /** What the PC shows; null once it is gone. Another kind of screen forgets the last Deny. */
    fun show(state: SecureDesktop?) {
        val now = view
        if (state == now?.state) return
        view = state?.let { if (it.kind == now?.state?.kind) now.copy(state = it) else View(it) }
    }

    fun result(ok: Boolean, reason: String) {
        view = view?.copy(pending = false, error = if (ok) "" else reason.ifEmpty { "failed" })
    }

    override fun fill(state: JSONObject) {
        val now = view ?: return
        val can = now.state.capabilities
        val session = state.optJSONObject("session") ?: return
        session.put("notice", "SecureDesktop")
        session.put(
            "secure",
            StateJson.obj(
                "kind" to when (now.state.kind) {
                    "uac" -> "Uac"
                    "lock" -> "Lock"
                    else -> "Other"
                },
                "view" to ("view" in can),
                "deny" to ("deny" in can),
                "input" to ("input" in can),
                "deny_pending" to now.pending,
                "deny_error" to now.error.ifEmpty { null },
            ),
        )
    }

    override fun act(name: String, args: JSONObject) {
        if (name != "DenySecurePrompt") return
        main {
            val now = view
            if (now != null && !now.pending && "deny" in now.state.capabilities) {
                view = now.copy(pending = true, error = "")
                deny()
            }
        }
    }
}
