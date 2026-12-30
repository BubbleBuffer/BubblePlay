package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.files.FileTransfers
import de.bubblebuffer.bubbleplay.files.FileTransfers.Direction
import de.bubblebuffer.bubbleplay.net.ViewerGrant
import de.bubblebuffer.bubbleplay.protocol.FileWire
import org.json.JSONArray
import org.json.JSONObject

/** The part of [FileTransfers] the session uses; [U] is a content URI. A fake in tests. */
internal interface Transfers<U> {
    fun setEnabled(value: Boolean)
    fun setParts(value: Boolean) = Unit
    fun upload(uris: List<U>, purpose: String)
    fun download(offer: FileWire.Offer)
    fun epochChanged()
    fun cancel(direction: Direction)
    fun cancelAll()
    fun batchAck(ack: FileWire.BatchAck)
    fun fileResult(result: FileWire.FileResult)
}

/** What the screen says for a moment; [kind] is a `FileNoticeKind` of `session/session_files.dart`. */
internal data class FileNotice(
    val kind: String,
    val name: String? = null,
    val error: String? = null,
    val saved: Int = 0,
    val count: Int = 0,
    val id: Int? = null,
) {
    fun map(): Map<String, Any?> =
        mapOf("kind" to kind, "name" to name, "error" to error, "saved" to saved, "count" to count, "id" to id)
}

/**
 * File transfer of the running session. The transfers, their limits and their checks are
 * [FileTransfers]; what waits for the PC, what an offer does and what the end of the session drops
 * live here. Main thread only, except [epoch] and [grant].
 */
internal class SessionFiles<U>(
    transfers: (SessionFiles<U>) -> Transfers<U>,
    private val changed: () -> Unit,
    private val notice: (FileNotice) -> Unit,
    /** Whether a transfer of the open session runs or waits. */
    private val busy: (Boolean) -> Unit = {},
) {
    /** A finished download, for Open and Share. */
    class Saved<U>(val uri: U, val mime: String)

    private val transfers = transfers(this)

    /** Null until the host said whether it takes files. */
    private var capability: Boolean? = null
    private var known = false
    private var open = false
    private var offer: FileWire.Offer? = null
    private var hiddenOfferId: String? = null

    /** Uploads asked for before the host said it takes files. */
    private val waiting = ArrayList<Pair<List<U>, String>>()

    /** From the share sheet, until the person picks a PC. */
    private var held = emptyList<U>()
    /** A batch is being read before it has a row. */
    private var preparing = false
    private var up: FileTransfers.Row? = null
    private var down: FileTransfers.Row? = null
    private val finished = LinkedHashMap<Int, JSONObject>()
    private val downloads = HashMap<Int, Saved<U>>()
    private var nextId = FIRST_FINISHED

    @Volatile var epoch: String? = null
        private set

    @Volatile var grant: ViewerGrant = ViewerGrant.NONE

    val ready: Boolean get() = capability == true

    fun saved(id: Int): Saved<U>? = downloads[id]

    /** Files shared to the app. They go to the PC the person connects to next. */
    fun hold(uris: List<U>) {
        held = uris
    }

    fun opened() {
        open = true
        val shared = held
        held = emptyList()
        send(shared, FileWire.PURPOSE_SAVE)
        track()
    }

    /** Transfers belong to the session: its end cancels them and drops what waited. */
    fun closed() {
        open = false
        transfers.cancelAll()
        transfers.setEnabled(false)
        capability = null
        known = false
        offer = null
        hiddenOfferId = null
        epoch = null
        grant = ViewerGrant.NONE
        waiting.clear()
        finished.clear()
        downloads.clear()
        up = null
        down = null
        preparing = false
        track()
        changed()
    }

    fun send(uris: List<U>, purpose: String) {
        if (uris.isEmpty()) return
        when (capability) {
            true -> transfers.upload(uris, purpose)
            false -> notice(FileNotice("unsupported"))
            null -> {
                waiting += uris to purpose
                track()
                notice(FileNotice("waiting"))
            }
        }
    }

    // ---- from the PC -----------------------------------------------------------------------

    fun capability(enabled: Boolean?, parts: Boolean = false) {
        capability = enabled
        transfers.setEnabled(enabled == true)
        transfers.setParts(parts)
        if (enabled != null) known = enabled
        if (enabled != true) offer = null
        if (enabled != null) {
            val asked = waiting.toList()
            waiting.clear()
            if (enabled) asked.forEach { (uris, purpose) -> transfers.upload(uris, purpose) }
            else if (asked.isNotEmpty()) notice(FileNotice("unsupported"))
            // Uploads just handed over stay counted until the transfers report them.
            if (!enabled || asked.isEmpty()) track()
        }
        changed()
    }

    fun epoch(value: String?) {
        if (value == epoch) return
        epoch = value
        transfers.epochChanged()
    }

    /** A new offer replaces the previous one; no items withdraws it. Nothing is fetched yet. */
    fun offered(value: FileWire.Offer) {
        if (!ready) return
        if (value.offerId == hiddenOfferId) return
        hiddenOfferId = null
        offer = value.takeIf { it.items.isNotEmpty() }
        changed()
    }

    fun batchAck(ack: FileWire.BatchAck) = transfers.batchAck(ack)
    fun fileResult(result: FileWire.FileResult) = transfers.fileResult(result)

    // ---- from the screen -------------------------------------------------------------------

    /** The person takes the offer; [before] asks for the notification first. */
    fun download(before: () -> Unit) {
        val taken = offer ?: return
        hiddenOfferId = taken.offerId
        offer = null
        before()
        transfers.download(taken)
        changed()
    }

    fun dismissOffer() {
        hiddenOfferId = offer?.offerId
        offer = null
        changed()
    }

    fun cancel(id: Int) {
        if (id == UP) transfers.cancel(Direction.UP) else if (id == DOWN) transfers.cancel(Direction.DOWN)
    }

    fun dismiss(id: Int) {
        finished.remove(id)
        downloads.remove(id)
        changed()
    }

    private fun track() = busy(open && (preparing || waiting.isNotEmpty() || up != null || down != null))

    // ---- from the transfers ----------------------------------------------------------------

    fun preparing(value: Boolean) {
        preparing = value
        track()
    }

    fun progress(up: FileTransfers.Row?, down: FileTransfers.Row?) {
        this.up = up
        this.down = down
        track()
        changed()
    }

    fun uploaded(purpose: String, saved: Int, failed: Int) {
        if (saved == 0) return
        val kind = if (failed > 0) "uploadedPartly" else if (purpose == FileWire.PURPOSE_PASTE) "pasted" else "uploaded"
        notice(FileNotice(kind, saved = saved, count = saved + failed))
    }

    fun downloaded(name: String, uri: U, mime: String) {
        if (!open) return // saved just as the session ended; the notification tells
        val id = nextId++
        downloads[id] = Saved(uri, mime)
        finished[id] = row(id, Direction.DOWN, name, "Done")
        notice(FileNotice("downloaded", name = name, id = id))
        changed()
    }

    fun failed(direction: Direction, name: String, error: String) {
        track() // a batch refused outright gets no row
        if (!open || error == FileTransfers.ERR_CANCELLED) return
        val id = nextId++
        finished[id] = row(id, direction, name, "Failed", error = error)
        notice(FileNotice(if (direction == Direction.UP) "failedUp" else "failedDown", name = name, error = error))
        changed()
    }

    // ---- the `files` of the snapshot -------------------------------------------------------

    fun view(): JSONObject {
        val rows = JSONArray()
        up?.let { rows.put(running(UP, it)) }
        down?.let { rows.put(running(DOWN, it)) }
        finished.values.forEach(rows::put)
        return StateJson.obj(
            "capable" to known,
            "available" to ready,
            "status" to null,
            "offer" to offer?.let { StateJson.obj("count" to it.items.size, "bytes" to it.totalBytes) },
            "rows" to rows,
            "drag" to null,
            "drop_progress" to null,
        )
    }

    private fun running(id: Int, row: FileTransfers.Row): JSONObject {
        val state = when (row.phase) {
            FileTransfers.Phase.WAITING -> "Queued"
            FileTransfers.Phase.ACTIVE -> "Active"
            FileTransfers.Phase.VERIFYING -> "Verifying"
        }
        return row(id, row.direction, row.name, state, row.done, row.total).apply {
            if (row.queued > 0) put("queued", row.queued)
        }
    }

    private fun row(
        id: Int,
        direction: Direction,
        name: String,
        state: String,
        bytes: Long = 0,
        size: Long = 0,
        error: String? = null,
    ): JSONObject = StateJson.obj(
        "id" to id,
        "direction" to if (direction == Direction.UP) "Up" else "Down",
        "name" to name,
        "purpose" to "Save",
        "size" to size,
        "bytes" to bytes,
        "state" to state,
        "error" to error,
    )

    companion object {
        /** One transfer runs in each direction, so its row is named by it. */
        const val UP = 1
        const val DOWN = 2
        private const val FIRST_FINISHED = 3
    }
}
