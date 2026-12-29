package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.FileMode
import de.bubblebuffer.bubbleplay.net.ViewerGrant
import de.bubblebuffer.bubbleplay.protocol.FileWire
import okhttp3.HttpUrl
import org.json.JSONObject

/** What the session tells about the clipboard and files. On the main thread. */
internal interface ShareEvents {
    fun onRemoteClipboard(text: String) = Unit
    fun onFileCapability(enabled: Boolean?, parts: Boolean = false) = Unit
    fun onFileEpoch(epoch: String?) = Unit
    fun onViewerGrant(grant: ViewerGrant) = Unit
    fun onFileOffer(offer: FileWire.Offer) = Unit
    fun onFileBatchAck(ack: FileWire.BatchAck) = Unit
    fun onFileResult(result: FileWire.FileResult) = Unit

    object None : ShareEvents
}

/** What a transfer needs of the open session; any thread. */
internal interface FileLink {
    fun url(epoch: String): HttpUrl
    fun send(message: JSONObject): Boolean
    fun mode(): FileMode?
}

/** Follows the sessions of [StreamController]. On the main thread. */
internal interface ShareSession : ShareEvents {
    fun opened() = Unit
    fun closed() = Unit

    object None : ShareSession
}

/** What [AppBackend] leaves to others: their part of the snapshot and their actions. */
internal interface SessionExtras {
    /** Fills in the [state] about to be sent; any thread. */
    fun fill(state: JSONObject) = Unit

    /** An action the backend does not know. */
    fun act(name: String, args: JSONObject) = Unit

    object None : SessionExtras
}

/** Several [SessionExtras] as one. */
internal class AllExtras(private vararg val parts: SessionExtras) : SessionExtras {
    override fun fill(state: JSONObject) = parts.forEach { it.fill(state) }
    override fun act(name: String, args: JSONObject) = parts.forEach { it.act(name, args) }
}

/** The clipboard and the files of the session, between the Kotlin classes, the snapshot and the actions. */
internal class SessionShare<U>(
    /** Runs a task on the main thread; actions and the snapshot come from others. */
    private val main: (() -> Unit) -> Unit,
    /** Tells Dart to read the snapshot again. */
    private val notify: () -> Unit,
    private val askNotifications: () -> Unit,
    clipboard: (() -> Unit) -> SessionClipboard,
    files: (() -> Unit) -> SessionFiles<U>,
) : ShareSession, SessionExtras {
    private class View(val pending: Boolean, val automatic: Boolean, val files: JSONObject)

    @Volatile private var view: View? = null
    val clipboard: SessionClipboard = clipboard(::changed)
    val files: SessionFiles<U> = files(::changed)

    init {
        view = look()
    }

    private fun look() = View(clipboard.pending, clipboard.automatic, files.view())

    private fun changed() {
        if (view == null) return // still being made
        view = look()
        notify()
    }

    override fun opened() = files.opened()

    override fun closed() {
        clipboard.localAction()
        files.closed()
    }

    override fun onRemoteClipboard(text: String) = clipboard.receive(text)
    override fun onFileCapability(enabled: Boolean?, parts: Boolean) = files.capability(enabled, parts)
    override fun onFileEpoch(epoch: String?) = files.epoch(epoch)
    override fun onFileOffer(offer: FileWire.Offer) = files.offered(offer)
    override fun onFileBatchAck(ack: FileWire.BatchAck) = files.batchAck(ack)
    override fun onFileResult(result: FileWire.FileResult) = files.fileResult(result)
    override fun onViewerGrant(grant: ViewerGrant) {
        files.grant = grant
    }

    override fun fill(state: JSONObject) {
        val now = view ?: return
        state.getJSONObject("settings").put("clipboard_auto_copy", now.automatic)
        state.optJSONObject("session")?.put("clipboard_pending", now.pending)?.put("files", now.files)
    }

    override fun act(name: String, args: JSONObject) = main {
        when (name) {
            "SetAutoCopy" -> clipboard.setAutomatic(args.getBoolean("value"))
            "CopyRemoteClipboard" -> clipboard.copy()
            "Files" -> when (args.optString("value")) {
                "Download" -> files.download(askNotifications)
                "DismissOffer" -> files.dismissOffer()
                else -> {
                    args.optJSONObject("Cancel")?.let { files.cancel(it.getInt("id")) }
                    args.optJSONObject("Dismiss")?.let { files.dismiss(it.getInt("id")) }
                }
            }
        }
    }
}
