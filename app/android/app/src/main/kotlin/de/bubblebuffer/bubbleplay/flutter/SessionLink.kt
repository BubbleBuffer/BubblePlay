package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.Session
import org.json.JSONObject

/**
 * What one session's connection is doing, written into the session's JSON. As on Windows, a session
 * is connecting until its first picture, and only after that can it be reconnecting.
 */
internal class SessionLink {
    /** Whether this session has shown a picture. */
    var live = false
        private set
    private var attempt = 0
    private var adminNotice: String? = null

    fun update(session: JSONObject, status: Session.Status) {
        session.put("link", link(status))
        val warning = if (status.inputWarning) adminNotices[status.warningReason] else null
        if (warning != null) {
            session.put("notice", warning)
        } else if (adminNotice != null && session.opt("notice") == adminNotice) {
            session.put("notice", JSONObject.NULL)
        }
        adminNotice = warning
    }

    private fun link(status: Session.Status): Any {
        if (status.state == Session.State.CONNECTED || status.state == Session.State.STATIC) {
            live = true
            attempt = 0
            return "Live"
        }
        if (live) return StateJson.reconnecting(++attempt)
        return StateJson.connecting(
            when (status.stage) {
                Session.Stage.PC -> "Pc"
                Session.Stage.VIDEO -> "Video"
                Session.Stage.RELAY, null -> "Relay"
            },
        )
    }

    private companion object {
        val adminNotices = mapOf("admin-required" to "AdminRequired", "admin-unavailable" to "AdminUnavailable")
    }
}
