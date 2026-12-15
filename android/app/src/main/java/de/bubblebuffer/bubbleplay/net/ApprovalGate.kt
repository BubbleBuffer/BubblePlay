package de.bubblebuffer.bubbleplay.net

import org.json.JSONObject

/**
 * What the PC's owner decided for this connection (the host's ctl `approval` message,
 * `docs/architecture/device-access.md`).
 */
sealed class ApprovalState {
    /** Let in. [resume] is the token for automatic reconnects of this session (absent for unattended devices). */
    data class Allowed(val resume: String?) : ApprovalState()

    /** The PC shows its popup; it answers within [seconds]. */
    data class Waiting(val seconds: Int) : ApprovalState()

    /** The owner said no. The host ends the session; it answers the same device without a popup for [retryInSecs]. */
    data class Denied(val retryInSecs: Int) : ApprovalState()

    /** Nobody answered in time. */
    data class TimedOut(val retryInSecs: Int) : ApprovalState()

    companion object {
        const val CAP = "approval-v1"
        private const val RESUME_MAX = 256

        /** Null for a message that is not one of the four states. */
        fun parse(text: String): ApprovalState? {
            val msg = try { JSONObject(text) } catch (_: Exception) { return null }
            return when (msg.optString("state")) {
                "allowed" -> Allowed((msg.opt("resume") as? String)?.takeIf { it.isNotEmpty() && it.length <= RESUME_MAX })
                "waiting" -> Waiting(msg.optInt("seconds", 30).coerceIn(0, 600))
                "denied" -> Denied(msg.optInt("retryInSecs", 0).coerceAtLeast(0))
                "timeout" -> TimedOut(msg.optInt("retryInSecs", 0).coerceAtLeast(0))
                else -> null
            }
        }
    }
}

/**
 * Whether this connection may do anything but `caps`, `ping`, `pong` and `bye` yet. A PC that offers
 * `approval-v1` lets the viewer in only with an `allowed` message; any other PC lets it in with its caps.
 * Until then nothing else leaves: no offer, media start, input, clipboard or files.
 */
internal class ApprovalGate {
    enum class Phase { AWAITING_CAPS, HELD, OPEN, REFUSED }

    var phase = Phase.AWAITING_CAPS
        private set
    val open get() = phase == Phase.OPEN

    fun mayLeave(type: String) = open || type in BEFORE_ALLOWED

    /** The PC's caps arrived: a PC without `approval-v1` asks nobody. */
    fun onPcCaps(offered: Collection<String>) {
        if (phase == Phase.AWAITING_CAPS) phase = if (ApprovalState.CAP in offered) Phase.HELD else Phase.OPEN
    }

    /** True when [state] applies (the PC offered approval and has not answered finally yet). */
    fun onApproval(state: ApprovalState): Boolean {
        if (phase != Phase.HELD) return false
        when (state) {
            is ApprovalState.Allowed -> phase = Phase.OPEN
            is ApprovalState.Waiting -> Unit
            is ApprovalState.Denied, is ApprovalState.TimedOut -> phase = Phase.REFUSED
        }
        return true
    }

    private companion object {
        val BEFORE_ALLOWED = setOf("caps", "ping", "pong", "bye")
    }
}

/**
 * The resume token of one session, in memory only: it carries the first `caps` of an automatic
 * reconnect past the popup. A refusal, a user cancel or the session's end drops it.
 */
internal class ApprovalMemory {
    @Volatile var token: String? = null
        private set

    fun onApproval(state: ApprovalState) {
        when (state) {
            is ApprovalState.Allowed -> token = state.resume
            is ApprovalState.Denied, is ApprovalState.TimedOut -> token = null
            is ApprovalState.Waiting -> Unit
        }
    }

    /** The user leaves (disconnect or cancel while waiting): the PC hears `bye`, and the token is gone. */
    fun cancel(wire: SessionWire?) {
        wire?.bye()
        token = null
    }
}
