package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.SessionProblem
import org.json.JSONArray
import org.json.JSONObject

/**
 * Builds the JSON of the app contract (`AppState`, serde's externally tagged shape) that the Rust
 * model produces on Windows. `app/test/fixtures/contract/states.json` is the shared reference;
 * `StateJsonTest` checks these builders against it.
 */
internal object StateJson {
    fun obj(vararg fields: Pair<String, Any?>): JSONObject {
        val json = JSONObject()
        for ((key, value) in fields) json.put(key, value ?: JSONObject.NULL)
        return json
    }

    /** A copy whose fields can be set without changing [json]: what fills a snapshot must not stay in the session. */
    fun copy(json: JSONObject): JSONObject = JSONObject().also { for (key in json.keys()) it.put(key, json.get(key)) }

    private fun tagged(tag: String, payload: Any?): JSONObject = JSONObject().put(tag, payload ?: JSONObject.NULL)

    fun enroll(step: Any): JSONObject = tagged("Enroll", step)
    val choose: JSONObject get() = enroll("Choose")
    val created: JSONObject get() = enroll("Created")

    fun importUnlock(fileName: String, error: String?): JSONObject =
        enroll(tagged("ImportUnlock", obj("file_name" to fileName, "error" to error)))

    fun importRefused(fileName: String, reason: String): JSONObject =
        enroll(tagged("ImportRefused", obj("file_name" to fileName, "reason" to reason)))

    /** [errorKind]: "Other", "CodeRefused" or "RelayUnreachable"; the form acts on it, not on the text. */
    fun pairEnter(remote: Boolean, error: String?, errorKind: String = "Other"): JSONObject =
        tagged("PairEnter", obj("remote" to remote, "error" to error, "error_kind" to errorKind))

    fun pairConfirm(
        pcName: String,
        pcId: String,
        number: Int,
        waitingSecs: Int,
        remote: Boolean,
        outcome: Any,
    ): JSONObject = tagged(
        "PairConfirm",
        obj(
            "pc_name" to pcName,
            "pc_id" to pcId,
            "number" to number,
            "waiting_secs" to waitingSecs,
            "remote" to remote,
            "outcome" to outcome,
        ),
    )

    /** The PC asks its owner before it lets this device in (`Flow::Approval`); [outcome] as for [pairConfirm]. */
    fun approval(pcId: String, waitingSecs: Int, outcome: Any): JSONObject =
        tagged("Approval", obj("pc_id" to pcId, "waiting_secs" to waitingSecs, "outcome" to outcome))

    /** A copy of a waiting flow (`PairConfirm` or `Approval`) with its counted seconds. */
    fun counted(flow: JSONObject, secs: Int): JSONObject = JSONObject(flow.toString()).also {
        (it.optJSONObject("PairConfirm") ?: it.optJSONObject("Approval"))?.put("waiting_secs", secs)
    }

    fun approvedByPc(): JSONObject = tagged("Approved", obj("by" to "Pc"))
    fun deniedByPc(): JSONObject = tagged("Denied", obj("by" to "Pc"))

    /**
     * The Rust `PcProblem` variant for the resource name the Kotlin core stores on a PC
     * (`SessionProblem.resource`); a problem with no variant maps to null.
     */
    fun pcProblem(resource: String?): String? = when (resource) {
        "session_pc_key_changed" -> "KeyChanged"
        "session_relay_refused", "session_device_removed" -> "NotAccepted"
        "session_auth_timeout" -> "RelayUnreachable"
        else -> null
    }

    fun pc(id: String, name: String, relay: String, lastSeen: String?, problem: String? = null): JSONObject = obj(
        "id" to id,
        "name" to name,
        "kind" to "Desktop",
        "relay" to relay,
        // Presence is not asked yet: false means "not known to be online".
        "online" to false,
        "last_mode" to null,
        "last_seen" to lastSeen,
        "allowed" to "View and input",
        "vouch_request" to null,
        "problem" to problem,
        "default_monitor" to null,
    )

    fun monitor(selector: String, name: String, width: Int, height: Int, x: Int, primary: Boolean): JSONObject = obj(
        "selector" to selector,
        "name" to name,
        "width" to width,
        "height" to height,
        // The Android session does not know refresh rate or position: 0 Hz, side by side.
        "refresh_hz" to 0,
        "x" to x,
        "y" to 0,
        "primary" to primary,
    )

    fun reconnecting(attempt: Int): JSONObject = tagged("Reconnecting", obj("attempt" to attempt, "secs" to 0))

    fun connecting(stage: String): JSONObject = tagged("Connecting", obj("stage" to stage))

    fun failed(pcId: String, detail: String, error: Any): JSONObject = tagged(
        "Failed",
        obj(
            "pc_id" to pcId,
            "steps" to JSONArray(listOf(obj("label" to "Connect", "detail" to detail, "status" to "Failed"))),
            "error" to error,
        ),
    )

    /** The PC a flow is about, null when it names none. */
    fun pcOf(flow: JSONObject): String? =
        flow.keys().asSequence().firstOrNull()?.let(flow::optJSONObject)?.optString("pc_id")

    fun keyLocked(pcId: String): JSONObject =
        failed(pcId, "This device's key is locked, so it cannot connect. Unlock it first.", "KeyLocked")

    fun refused(pcId: String): JSONObject = tagged("Refused", obj("pc_id" to pcId))

    fun ended(message: String): JSONObject = tagged("Ended", obj("message" to message))

    fun other(message: String): JSONObject = tagged("Other", obj("message" to message))

    fun endedFlow(pcId: String, message: String): JSONObject = failed(pcId, message, ended(message))

    fun failureFlow(pcId: String, problem: String?, text: String, live: Boolean): JSONObject = when (problem) {
        SessionProblem.RELAY_REFUSED.resource, SessionProblem.DEVICE_REMOVED.resource -> refused(pcId)
        SessionProblem.PC_KEY_CHANGED.resource -> failed(pcId, text, "PcKeyChanged")
        SessionProblem.AUTH_TIMEOUT.resource -> failed(pcId, text, "PcOffline")
        SessionProblem.APPROVAL_DENIED.resource -> approval(pcId, 0, deniedByPc())
        SessionProblem.APPROVAL_TIMEOUT.resource -> approval(pcId, 0, "TimedOut")
        else -> failed(pcId, text, if (live) ended(text) else other(text))
    }

    fun session(pcId: String, pcName: String, mode: String, quality: String, audio: Boolean): JSONObject = obj(
        "pc_id" to pcId,
        "pc_name" to pcName,
        "mode" to mode,
        "rtt_ms" to 0,
        "monitors" to JSONArray(),
        "monitor" to 0,
        "monitor_pending" to false,
        "monitor_error" to null,
        "quality" to quality,
        "quality_controls_available" to false,
        "follow_window_available" to false,
        "follow_window" to false,
        "audio" to audio,
        "audio_controls_available" to false,
        "clipboard_pending" to false,
        "files" to obj(
            "capable" to false,
            "available" to false,
            "status" to null,
            "offer" to null,
            "rows" to JSONArray(),
            "drag" to null,
            "drop_progress" to null,
        ),
        "captured" to false,
        "released" to false,
        "link" to connecting("Relay"),
        "notice" to null,
        "secure" to null,
        "crop" to null,
        "cursor" to null,
        "stats" to obj(
            "resolution" to "",
            "fps" to 0.0,
            "bitrate_mbps" to 0.0,
            "rtt_ms" to 0,
            "decode_ms" to 0.0,
            "dropped" to 0,
            "transport" to "",
            "codec" to "",
            "encryption" to "",
            "frame_ms" to JSONArray(),
            "route" to "",
            "jitter_ms" to 0.0,
            "loss_percent" to 0.0,
        ),
    )

    fun state(
        id: String,
        keyPath: String,
        pcs: List<JSONObject>,
        flow: JSONObject?,
        session: JSONObject?,
    ): JSONObject = obj(
        "this_device" to obj("id" to id, "key_path" to keyPath),
        "pcs" to JSONArray(pcs),
        "host" to null,
        "flow" to flow,
        "session" to session,
        "settings" to obj(
            "quality" to "High",
            "keyboard_lock" to true,
            "clipboard_auto_copy" to true,
            "scroll_speed" to "Normal",
            "default_monitor" to null,
            "follow_window" to false,
        ),
    )
}
