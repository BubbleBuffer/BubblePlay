package de.bubblebuffer.bubbleplay.net

import de.bubblebuffer.bubbleplay.auth.AuthCrypto
import de.bubblebuffer.bubbleplay.auth.E2eRoots
import java.nio.ByteBuffer
import java.security.GeneralSecurityException
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/*
 * Relay end-to-end sealing of the WSS media socket, viewer side (docs/architecture/relay-e2ee.md, "Media records").
 *
 * Whether a session seals its media is decided once, from the caps (E2eeSession). Each media socket then gets a
 * reader of one kind only: a sealed reader holds nothing but an opener, a plain reader passes bytes through.
 * There is no per-frame cap check a code path could skip. Logs name the check that refused, never content.
 */

/** The check a sealed media socket refused on. The log line names it and nothing of the message. */
internal enum class E2eeCheck(val logName: String) {
    /** The record does not open, or is not a well-formed record of the kind expected here. */
    OPEN("e2ee-open"),

    /** The counter is not exactly the next one of its type. */
    COUNTER("e2ee-counter"),

    /** The open record's salt was seen before in this session. */
    SALT("e2ee-salt"),

    /** An unsealed message where only records are allowed. */
    PLAIN("e2ee-plain"),
}

/** What one binary message of the media socket turned into. */
internal sealed class MediaRead {
    /** A BPV4 or BPA1 message, opened where the socket is sealed. */
    class Message(val bytes: ByteArray) : MediaRead()

    /** Nothing to deliver and nothing wrong: a message after a refusal (the socket is closing). */
    object Skip : MediaRead()

    /** The valid open record: the socket is now live. */
    object Opened : MediaRead()

    /** A sealed record that came before the open record: a leftover of the host's previous socket. It is not liveness. */
    object Leftover : MediaRead()

    /** The socket must close. */
    class Refused(val check: E2eeCheck) : MediaRead()
}

/** Reads the binary messages of one media socket, in arrival order, on one thread. */
internal interface MediaReader {
    /** True when this socket's frames are sealed end to end. */
    val sealed: Boolean

    fun read(message: ByteArray): MediaRead

    /** Wipes whatever key material the reader still holds. */
    fun close()
}

/** A host without `media-aead-v1` (or a viewer that does not announce it): today's unsealed frames. */
internal object PlainMediaReader : MediaReader {
    override val sealed = false
    override fun read(message: ByteArray): MediaRead = MediaRead.Message(message)
    override fun close() = Unit
}

/** Every salt a session has seen, across all its media sockets. A salt seen before is refused. */
internal class SeenSalts {
    private val seen = HashSet<ByteBuffer>()

    /** False when [salt] was seen before. */
    @Synchronized
    fun add(salt: ByteArray): Boolean = seen.add(ByteBuffer.wrap(salt.copyOf()))
}

/**
 * The opener of one sealed media socket. In arrival order: a sealed video or audio record before the open record
 * is left over from the host's previous socket and is dropped without a refusal; the open record comes once, carries a valid tag and a salt not seen before in the session;
 * every later message is a video or audio record with exactly the
 * next counter of its type that opens under this socket's key. The first refusal ends the reader: later messages
 * give [MediaRead.Skip] (the socket is closing, and they must not count again).
 */
internal class SealedMediaReader(roots: E2eRoots, private val salts: SeenSalts) : MediaReader {
    override val sealed = true

    private var roots: E2eRoots? = roots
    private var video: StreamOpener? = null
    private var audio: StreamOpener? = null
    private var opened = false
    private var dead = false

    @Synchronized
    override fun read(message: ByteArray): MediaRead {
        if (dead) return MediaRead.Skip
        return try {
            step(message)
        } catch (refusal: Refusal) {
            end()
            MediaRead.Refused(refusal.check)
        } catch (_: GeneralSecurityException) {
            end()
            MediaRead.Refused(E2eeCheck.OPEN)
        }
    }

    @Synchronized
    override fun close() = end()

    private fun end() {
        dead = true
        roots?.wipe()
        roots = null
        video?.wipe()
        audio?.wipe()
        video = null
        audio = null
    }

    private fun step(message: ByteArray): MediaRead {
        if (!isRecord(message)) refuse(E2eeCheck.PLAIN)
        val type = message[TYPE_AT].toInt()
        if (!opened) {
            if (type == TYPE_VIDEO || type == TYPE_AUDIO) return MediaRead.Leftover
            if (type != TYPE_OPEN) refuse(E2eeCheck.OPEN)
            openSocket(message)
            return MediaRead.Opened
        }
        val stream = when (type) {
            TYPE_VIDEO -> video
            TYPE_AUDIO -> audio
            else -> null // a second open record, or an unknown type
        } ?: refuse(E2eeCheck.OPEN)
        return MediaRead.Message(stream.open(message))
    }

    private fun openSocket(message: ByteArray) {
        val held = roots ?: refuse(E2eeCheck.OPEN)
        // The tag comes first, compared in constant time, before the salt or anything else in the record is read.
        if (message.size != OPEN_SIGNED_BYTES + OPEN_TAG_BYTES) refuse(E2eeCheck.OPEN)
        val signed = message.copyOfRange(0, OPEN_SIGNED_BYTES)
        if (!openTagValid(held, signed, message.copyOfRange(OPEN_SIGNED_BYTES, message.size))) refuse(E2eeCheck.OPEN)
        if (reservedBytesSet(message)) refuse(E2eeCheck.OPEN)
        if (counterOf(message) != 0L) refuse(E2eeCheck.COUNTER)
        val salt = signed.copyOfRange(PREFIX_BYTES, OPEN_SIGNED_BYTES)
        if (!salts.add(salt)) refuse(E2eeCheck.SALT)
        video = stream(held, "video", salt)
        audio = stream(held, "audio", salt)
        held.wipe()
        roots = null
        opened = true
    }

    /** The open key is HKDF(ikm = the pc-to-viewer video root, salt = empty, info = OPEN_INFO); the tag is HMAC-SHA256 over prefix and salt. */
    private fun openTagValid(roots: E2eRoots, signed: ByteArray, tag: ByteArray): Boolean {
        val root = roots.root("video", E2eRoots.PC_TO_VIEWER) ?: refuse(E2eeCheck.OPEN)
        val key = AuthCrypto.hkdf32(root, ByteArray(0), OPEN_INFO)
        try {
            val expected = AuthCrypto.hmacSha256(key, signed)
            return MessageDigest.isEqual(expected, tag)
        } finally {
            key.fill(0)
            root.fill(0)
        }
    }

    private fun stream(roots: E2eRoots, channel: String, salt: ByteArray): StreamOpener {
        val root = roots.root(channel, E2eRoots.PC_TO_VIEWER) ?: refuse(E2eeCheck.OPEN)
        val key = AuthCrypto.hkdf32(root, salt, STREAM_INFO)
        try {
            return StreamOpener(key) // takes the key array and wipes it when the socket's reader ends
        } catch (e: Throwable) {
            key.fill(0)
            throw e
        } finally {
            root.fill(0)
        }
    }

    /** One stream key: its own AES-GCM cipher, nonce buffer and next counter, so a frame allocates only its plaintext. */
    private class StreamOpener(private val key: ByteArray) {
        // SecretKeySpec keeps its own copy of the key, which JCA gives no way to wipe; [key] is ours and is cleared by [wipe].
        private val spec = SecretKeySpec(key, "AES")
        private val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        private val nonce = ByteArray(NONCE_BYTES)
        private var next = 0L

        fun wipe() = key.fill(0)

        fun open(message: ByteArray): ByteArray {
            if (reservedBytesSet(message) || message.size < PREFIX_BYTES + TAG_BYTES) refuse(E2eeCheck.OPEN)
            // Counters stop at 2^53 - 1 (the reference's MAX_CTL_SEQ): nothing past it is ever opened.
            if (next > MAX_COUNTER || counterOf(message) != next) refuse(E2eeCheck.COUNTER)
            // Nonce: 4 zero bytes, then the counter as in the prefix (u64 big-endian).
            System.arraycopy(message, COUNTER_AT, nonce, NONCE_COUNTER_AT, COUNTER_BYTES)
            cipher.init(Cipher.DECRYPT_MODE, spec, GCMParameterSpec(TAG_BYTES * 8, nonce))
            cipher.updateAAD(message, 0, PREFIX_BYTES)
            val plain = try {
                cipher.doFinal(message, PREFIX_BYTES, message.size - PREFIX_BYTES)
            } catch (_: GeneralSecurityException) {
                refuse(E2eeCheck.OPEN)
            }
            next++
            return plain
        }
    }

    private class Refusal(val check: E2eeCheck) : Exception(check.logName, null, false, false)

    private companion object {
        const val PREFIX_BYTES = 16
        const val MAX_COUNTER = (1L shl 53) - 1
        const val TAG_BYTES = 16
        const val SALT_BYTES = 32
        const val OPEN_TAG_BYTES = 32
        const val OPEN_SIGNED_BYTES = PREFIX_BYTES + SALT_BYTES
        const val TYPE_AT = 4
        const val TYPE_OPEN = 0
        const val TYPE_VIDEO = 1
        const val TYPE_AUDIO = 2
        const val COUNTER_AT = 8
        const val COUNTER_BYTES = 8
        const val NONCE_BYTES = 12
        const val NONCE_COUNTER_AT = 4
        val MAGIC = byteArrayOf('B'.code.toByte(), 'P'.code.toByte(), 'E'.code.toByte(), '1'.code.toByte())
        val OPEN_INFO = AuthCrypto.utf8("bubbleplay-e2e-v1 media-open")
        val STREAM_INFO = AuthCrypto.utf8("bubbleplay-e2e-v1 media-stream")

        fun refuse(check: E2eeCheck): Nothing = throw Refusal(check)

        /** A sealed-looking message: the BPE1 prefix is there. Not a plain BPV4 or BPA1 message. */
        fun isRecord(message: ByteArray): Boolean =
            message.size >= PREFIX_BYTES && MAGIC.indices.all { message[it] == MAGIC[it] }

        /** The three bytes after the type must be zero. */
        fun reservedBytesSet(message: ByteArray): Boolean = message[5].toInt() != 0 || message[6].toInt() != 0 || message[7].toInt() != 0

        fun counterOf(message: ByteArray): Long {
            var counter = 0L
            for (i in 0 until COUNTER_BYTES) counter = (counter shl 8) or (message[COUNTER_AT + i].toLong() and 0xff)
            return counter
        }
    }
}

/**
 * The end-to-end state of one handshake: its root keys, whether this viewer announced `media-aead-v1`, and the
 * salts its media sockets have used. The mode is fixed by the host's first `caps`; a later one changes nothing.
 * Until the first `caps` there is no reader, so no media bytes are accepted.
 */
internal class E2eeSession(roots: E2eRoots, private val announced: Boolean, private val announcedFiles: Boolean = false) {
    private var roots: E2eRoots? = roots
    private var mode: Boolean? = null
    private var fileSealed: Boolean? = null
    private val salts = SeenSalts()

    /** Whether file transfers of this session are sealed; null until the host's first caps. */
    val filesSealed: Boolean? @Synchronized get() = fileSealed

    /** Sealed or not; null until the host's first caps. */
    val sealed: Boolean? @Synchronized get() = mode

    /** The host's caps list. Only the first call counts. */
    @Synchronized
    fun onPcCaps(caps: Collection<String>) {
        if (mode == null) {
            mode = announced && CAP in caps
            fileSealed = announcedFiles && FILE_CAP in caps
        }
    }

    /** The mode of a file transfer starting now, or null before the host's caps or after the session ended. The salts are shared with the media sockets. */
    @Synchronized
    fun fileMode(): FileMode? {
        val held = roots ?: return null
        return when (fileSealed) {
            null -> null
            true -> FileMode.Sealed(held.copy(), salts)
            false -> FileMode.Plain
        }
    }

    /** A reader for a new media socket of this session, or null before the host's caps or after the session ended. */
    @Synchronized
    fun mediaReader(): MediaReader? {
        val held = roots ?: return null
        return when (mode) {
            null -> null
            true -> SealedMediaReader(held.copy(), salts)
            false -> PlainMediaReader
        }
    }

    @Synchronized
    fun wipe() {
        roots?.wipe()
        roots = null
    }

    companion object {
        const val CAP = "media-aead-v1"
        const val FILE_CAP = "file-aead-v1"
    }
}

/**
 * Refusals a Session has taken. Each earlier one closes the media socket (the usual reconnect follows); the
 * [max]th ends the session. The count outlives every handshake of the Session, so automatic reconnects keep
 * counting; only a connection the user starts resets it. [log] gets a fixed message and the fields `check` and
 * `count`: the log names the check, never content.
 */
internal class E2eeRefusals(
    private val max: Int = MAX,
    private val log: (message: String, fields: Map<String, Any?>) -> Unit,
) {
    var count = 0
        private set

    /** Records one refusal; true when it ends the session. */
    fun refused(check: E2eeCheck): Boolean {
        count++
        log("media socket refused", linkedMapOf("check" to check.logName, "count" to count))
        return count >= max
    }

    /** The user started a connection. */
    fun userStarted() {
        count = 0
    }

    companion object {
        const val MAX = 3
    }
}

/**
 * The Encryption row of the diagnostics: "End to end" only when the media is sealed (this viewer has no WebRTC) and the
 * session's file transfers are sealed too, as on Windows and in the browser; otherwise "Relay can read". Null while the
 * media is not open.
 */
internal fun encryptedEndToEnd(mediaSealed: Boolean?, filesSealed: Boolean?): Boolean? =
    mediaSealed?.let { it && filesSealed == true }

/**
 * The 5-second rule before the open record: the first leftover starts a timer, and a socket that has no valid open record
 * when it fires closes as `e2ee-open`. Leftovers are not liveness. Kept apart from threads and clocks (the caller posts the
 * timer, on the session thread) so the JVM can test it.
 */
internal class PreOpenWatch(private val timeoutMs: Long = TIMEOUT_MS) {
    private var firstAt = -1L
    private var open = false

    /** A leftover arrived at [now]: the delay to arm the timer with when it is the first one, else null. */
    fun leftover(now: Long): Long? {
        if (open || firstAt >= 0) return null
        firstAt = now
        return timeoutMs
    }

    /** The valid open record arrived. */
    fun opened() { open = true }

    /** The timer fired at [now]: true when the socket has to close. */
    fun due(now: Long): Boolean = !open && firstAt >= 0 && now - firstAt >= timeoutMs

    /** A new media socket. */
    fun reset() { firstAt = -1; open = false }

    companion object {
        const val TIMEOUT_MS = 5_000L
    }
}
