package de.bubblebuffer.bubbleplay.files

import de.bubblebuffer.bubbleplay.net.E2eeCheck
import de.bubblebuffer.bubbleplay.net.FileMode
import de.bubblebuffer.bubbleplay.net.FileReceiver
import de.bubblebuffer.bubbleplay.net.FileRefusal
import de.bubblebuffer.bubbleplay.net.FileSeal
import de.bubblebuffer.bubbleplay.protocol.FileWire
import java.io.IOException

/**
 * One download from the file socket's OFFER to the verdict, apart from threads, sockets and Android storage so the JVM
 * can test it. Its mode (sealed or plain) was fixed when the transfer started. The sink holds the bytes where nobody
 * can see them (a pending entry, a temporary name); only a transfer that ended well, with every chunk authenticated and
 * the size and SHA-256 of the sealed offer matched, is published. Anything else is discarded.
 */
internal class IncomingFile<P : Any>(
    private val item: FileWire.Item,
    private val offerId: String,
    private val transferId: Long,
    private val mode: FileMode,
    private val create: () -> Sink<P>,
) {
    interface Sink<P> {
        fun write(bytes: ByteArray)

        /** Makes the file visible under its final name; null when that failed. */
        fun publish(): P?

        fun discard()
    }

    /** The outcome of DONE: the published file, or the error for RESULT (the file is gone then). */
    class Verdict<P>(val published: P?, val error: String?)

    private var sink: Sink<P>? = null
    private var check: ReceiveCheck? = null
    private var receiver: FileReceiver? = null
    private var finished = false

    /** Set when a sealed chunk was refused: which check, for the log. */
    var refusal: E2eeCheck? = null
        private set

    /** File bytes received (opened and written) so far. */
    val received: Long get() = check?.received ?: 0

    val offered: Boolean get() = check != null

    /** The file socket's OFFER: null when it is acceptable and the sink exists, else the error code (the transfer is over). */
    fun onOffer(meta: FileWire.Meta): String? = offer(meta)?.also { abort() }

    private fun offer(meta: FileWire.Meta): String? {
        if (offered) return FileTransfers.ERR_PROTOCOL
        // Sealed: the OFFER holds placeholders only, and the name, type and size are the sealed offer item's. Plain: it has to agree on the size.
        val agrees = if (mode is FileMode.Sealed) isPlaceholder(meta) else FileWire.matchesOffer(item, offerId, meta)
        if (!agrees) return FileTransfers.ERR_PROTOCOL
        if (mode is FileMode.Sealed) {
            receiver = try { mode.receiver(offerId, item.id, item.size) } catch (r: FileRefusal) { return refused(r) }
        }
        sink = try { create() } catch (_: Exception) { return FileTransfers.ERR_STORAGE }
        check = ReceiveCheck(item.size, item.sha256)
        return null
    }

    /** One DATA packet's payload: null when it was taken, else the error code (the transfer is over and discarded). */
    fun onData(seq: Long, payload: ByteArray): String? = data(seq, payload)?.also { abort() }

    private fun data(seq: Long, payload: ByteArray): String? {
        val check = check ?: return FileTransfers.ERR_PROTOCOL
        val sink = sink ?: return FileTransfers.ERR_PROTOCOL
        val bytes = if (mode is FileMode.Sealed) {
            val rx = receiver ?: return FileTransfers.ERR_PROTOCOL
            try { rx.open(seq, FileWire.encode(FileWire.DATA, transferId, seq), payload) } catch (r: FileRefusal) { return refused(r) }
        } else payload
        check.onData(seq, bytes)?.let { return it }
        try { sink.write(bytes) } catch (_: IOException) { return FileTransfers.ERR_STORAGE }
        return null
    }

    /** DONE: every chunk opened, the size and the sealed SHA-256 match, and then the file becomes visible. */
    fun onDone(payload: ByteArray): Verdict<P> {
        val check = check ?: return fail(FileTransfers.ERR_PROTOCOL)
        val sink = sink ?: return fail(FileTransfers.ERR_PROTOCOL)
        val error = if (mode is FileMode.Sealed) check.onSealedDone(receiver?.complete == true) else check.onDone(payload)
        if (error != null) return fail(error)
        val published = sink.publish() ?: return fail(FileTransfers.ERR_STORAGE)
        finished = true
        mode.wipe()
        return Verdict(published, null)
    }

    /** The transfer ended any other way (cancel, error, socket lost): nothing stays behind. */
    fun abort() {
        if (finished) return
        finished = true
        receiver?.end()
        mode.wipe()
        sink?.discard()
    }

    private fun fail(error: String): Verdict<P> {
        abort()
        return Verdict(null, error)
    }

    private fun refused(r: FileRefusal): String {
        refusal = r.check
        return FileTransfers.ERR_E2EE
    }

    private fun isPlaceholder(meta: FileWire.Meta): Boolean =
        meta.name == FileSeal.PLACEHOLDER_NAME && meta.size == 0L && meta.mime.isEmpty() && meta.mtimeMs == 0L &&
            meta.purpose == FileWire.PURPOSE_SAVE && meta.batchId == offerId
}
