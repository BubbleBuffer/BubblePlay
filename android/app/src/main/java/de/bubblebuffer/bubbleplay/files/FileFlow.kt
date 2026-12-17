package de.bubblebuffer.bubbleplay.files

import de.bubblebuffer.bubbleplay.protocol.FileWire
import java.security.MessageDigest

/** Where an upload batch stands with the PC: announced over the sealed control channel, then admitted (ACKED), before any OFFER. */
enum class Announce { NEW, SENT, RETRY, ACKED, FAILED }

/** The announcement bookkeeping of one upload batch, kept apart from threads and timers so the JVM can test it. */
class AnnounceTracker {
    var state = Announce.NEW
    /** Counts announcements, so a timer of an earlier one (before an epoch change) does not fail the new one. */
    var seq = 0
    /** The PC answered `not-ready` once and the announcement was repeated. */
    var retried = false
    /** The PC was told (`file-batch-cancel`) to drop this batch. */
    var cancelSent = false

    /** A new signaling epoch: the host forgot every announced batch when it rebound, so this one is announced again. */
    fun reannounce() {
        state = Announce.NEW
        retried = false
        cancelSent = false
    }

    /** True once per announcement when the PC knows the batch and must be told to drop it; marks it told. */
    fun takeCancel(): Boolean {
        if (cancelSent || (state != Announce.SENT && state != Announce.ACKED)) return false
        cancelSent = true
        return true
    }
}

/**
 * What ends an upload whose files are sealed (docs/architecture/relay-e2ee.md, "Sealed result"): only a matching sealed
 * `file-result` ok counts as success. A clear RESULT ok is a hint that starts the wait for it; a clear failure fails the
 * transfer; if the sealed result does not come in time the transfer ends as not confirmed. An unsealed upload ends on the
 * clear RESULT as it always did. Kept apart from sockets and timers so the JVM can test it.
 */
class UploadResult(private val sealed: Boolean) {
    sealed class Outcome {
        /** Nothing decided: wait (the caller arms the 30-second timer once). */
        object Pending : Outcome()
        object Success : Outcome()
        class Failed(val error: String) : Outcome()
        /** No sealed result came: neither success nor failure. */
        object NotConfirmed : Outcome()
    }

    /** The clear RESULT (only after DONE; the caller checked). */
    fun onClear(ok: Boolean, error: String?): Outcome = when {
        !ok -> Outcome.Failed(error ?: FileTransfers.ERR_REFUSED)
        !sealed -> Outcome.Success
        else -> Outcome.Pending
    }

    /** The matching sealed `file-result`, after DONE went out. */
    fun onSealed(ok: Boolean, error: String?): Outcome = when {
        !sealed -> Outcome.Pending
        ok -> Outcome.Success
        else -> Outcome.Failed(error ?: FileTransfers.ERR_REFUSED)
    }

    /** DONE went out: a sealed upload starts waiting for its sealed result (the 30 seconds run from here); an unsealed one waits for the clear RESULT as before. */
    fun onDoneSent(): Outcome? = if (sealed) Outcome.Pending else null

    /** The socket closed after DONE. */
    fun onClosedAfterDone(): Outcome = if (sealed) Outcome.Pending else Outcome.Failed(FileTransfers.ERR_CONNECTION)

    /** 30 seconds passed without a sealed result. */
    fun onTimeout(): Outcome = Outcome.NotConfirmed
}

/**
 * Sender-side flow control: at most [limit] bytes un-ACKed. ACKs carry the
 * receiver's running total, so they must never go backwards or past what was
 * sent.
 */
class SendWindow(private val limit: Long = FileWire.WINDOW) {
    var sent = 0L
        private set
    var acked = 0L
        private set

    val inFlight: Long get() = sent - acked

    /** How many bytes may go out now (0 when the window is full). */
    fun room(): Long = (limit - inFlight).coerceAtLeast(0)

    fun canSend(bytes: Int): Boolean = bytes <= room()

    fun onSent(bytes: Int) {
        require(canSend(bytes)) { "window exceeded" }
        sent += bytes
    }

    /** False for an ACK that goes backwards or claims more than was sent (a protocol error). */
    fun onAck(total: Long): Boolean {
        if (total < acked || total > sent) return false
        acked = total
        return true
    }
}

/**
 * Receiver-side ACK pacing: ACK once 256 KiB arrived since the last ACK, or
 * when data has been waiting [FileWire.ACK_MS]; [dueAt] is when the timer
 * should fire.
 */
class AckSchedule(private val everyBytes: Long = FileWire.ACK_BYTES, private val everyMs: Long = FileWire.ACK_MS) {
    var received = 0L
        private set
    var lastAcked = 0L
        private set
    private var pendingSince = -1L

    /** Bytes arrived; true when an ACK must go out now. */
    fun onData(bytes: Int, now: Long): Boolean {
        received += bytes
        if (pendingSince < 0) pendingSince = now
        return received - lastAcked >= everyBytes || now - pendingSince >= everyMs
    }

    /** Timer check. */
    fun due(now: Long): Boolean = received > lastAcked && pendingSince >= 0 && now - pendingSince >= everyMs

    /** When the timer should next look, or -1 if nothing is waiting. */
    fun dueAt(): Long = if (received > lastAcked && pendingSince >= 0) pendingSince + everyMs else -1

    /** An ACK for [received] went out. */
    fun acked(): Long {
        lastAcked = received
        pendingSince = -1
        return received
    }
}

/**
 * What a receiver checks before RESULT ok: chunks arrive in order, never past
 * the announced size, and DONE's SHA-256 matches what was written.
 */
/** Verifies one download: size, order and the SHA-256 the PC sealed in its offer ([sealedSha256], lowercase hex). */
class ReceiveCheck(val size: Long, private val sealedSha256: String) {
    private val digest = MessageDigest.getInstance("SHA-256")
    var received = 0L
        private set
    private var nextSeq = 0L

    /** Null when the chunk is acceptable (and is hashed), else the error code. */
    fun onData(seq: Long, chunk: ByteArray): String? {
        if (seq != nextSeq) return ERR_SEQUENCE
        if (received + chunk.size > size) return ERR_SIZE
        digest.update(chunk)
        received += chunk.size
        nextSeq++
        return null
    }

    /** Null when the file is complete and intact, else the error code for RESULT. */
    fun onDone(sha256: ByteArray): String? {
        if (received != size) return ERR_SIZE
        val actual = digest.digest()
        // The bytes must match the sealed hash; the DONE hash on the unsealed socket is only a cross-check.
        if (FileWire.hex(actual) != sealedSha256) return ERR_HASH
        if (!MessageDigest.isEqual(actual, sha256)) return ERR_HASH
        return null
    }

    /** A sealed transfer's verdict: every chunk opened, the size matches and the bytes match the sealed hash (DONE carries no hash). */
    fun onSealedDone(allChunksOpened: Boolean): String? {
        if (!allChunksOpened || received != size) return ERR_SIZE
        return if (FileWire.hex(digest.digest()) == sealedSha256) null else ERR_HASH
    }

    companion object {
        const val ERR_SEQUENCE = "seq-gap"
        const val ERR_SIZE = "size-mismatch"
        const val ERR_HASH = "hash-mismatch"
    }
}
