package de.bubblebuffer.bubbleplay.net

import de.bubblebuffer.bubbleplay.auth.AuthCrypto
import de.bubblebuffer.bubbleplay.auth.E2eRoots
import java.security.GeneralSecurityException
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/*
 * Relay end-to-end sealing of the file socket, viewer side (docs/architecture/relay-e2ee.md, "File chunks").
 *
 * Whether a transfer is sealed is fixed when it starts, from the session caps: it then holds a [FileMode] of one kind
 * only, a sealed one that can make a sender or a receiver and nothing else, or the plain one that makes neither.
 * A refusal ends that one transfer; the log names the check, never content, and the media refusal count is not touched.
 */

/** A chunk that failed one of the checks; [check] names which. */
internal class FileRefusal(val check: E2eeCheck) : Exception(check.logName, null, false, false)

internal object FileSeal {
    /** Bytes of file data in one chunk; the last one is padded with zeros to this size. */
    const val CHUNK = 65_488
    const val TAG = 16
    const val SALT = 32

    /** Counters stop at 2^53 - 1, as in the reference. A file never gets near: 2 GiB is about 32,800 chunks. */
    const val MAX_COUNTER = (1L shl 53) - 1

    /** Chunks of a file of [size] bytes: at least one. */
    fun chunks(size: Long): Long = maxOf(1L, (size + CHUNK - 1) / CHUNK)

    internal const val BLOCK = CHUNK + TAG

    /** The OFFER of a sealed transfer carries these placeholders: the real values travel in the sealed announcement. */
    const val PLACEHOLDER_NAME = "file"

    fun nonce(seq: Long): ByteArray = ByteArray(12).also { n ->
        for (i in 0 until 8) n[11 - i] = (seq ushr (8 * i)).toByte()
    }

    fun streamKey(root: ByteArray, salt: ByteArray, batchId: String, index: Long): ByteArray =
        AuthCrypto.hkdf32(root, salt, AuthCrypto.utf8("bubbleplay-e2e-v1 file-stream $batchId $index"))
}

internal sealed interface FileMode {
    /** Clears key material this transfer still holds. */
    fun wipe() {}

    /** A host without `file-aead-v1` (or a viewer that does not announce it): today's unsealed chunks. */
    object Plain : FileMode

    /** Holds a copy of the file roots for one transfer; [wipe] clears what the transfer did not use up. */
    class Sealed(private val roots: E2eRoots, private val salts: SeenSalts, private val newSalt: () -> ByteArray = { randomSalt() }) : FileMode {
        /** The sender of one upload: claims a fresh salt and derives its key. */
        fun sender(batchId: String, index: Long): FileSender {
            val root = roots.root("file", E2eRoots.VIEWER_TO_PC) ?: throw FileRefusal(E2eeCheck.OPEN)
            try {
                return FileSender(root, newSalt(), salts, batchId, index)
            } finally {
                root.fill(0); wipe()
            }
        }

        /** The receiver of one download of [size] bytes (the size of the sealed offer item). */
        fun receiver(offerId: String, itemId: Long, size: Long): FileReceiver {
            val root = roots.root("file", E2eRoots.PC_TO_VIEWER) ?: throw FileRefusal(E2eeCheck.OPEN)
            wipe()
            return FileReceiver(root, salts, offerId, itemId, size)
        }

        override fun wipe() = roots.wipe()
    }

    companion object {
        private val random = SecureRandom()
        fun randomSalt(): ByteArray = ByteArray(FileSeal.SALT).also(random::nextBytes)
    }
}

/** Seals the chunks of one upload. */
internal class FileSender(root: ByteArray, private val salt: ByteArray, salts: SeenSalts, batchId: String, index: Long) {
    // SecretKeySpec keeps its own copy of the key, which JCA gives no way to wipe; [keyBytes] is ours and is cleared by [end].
    private val keyBytes: ByteArray
    private val key: SecretKeySpec
    private val cipher = Cipher.getInstance("AES/GCM/NoPadding")

    init {
        if (!salts.add(salt)) throw FileRefusal(E2eeCheck.SALT)
        keyBytes = FileSeal.streamKey(root, salt, batchId, index)
        key = SecretKeySpec(keyBytes, "AES")
    }

    /** The transfer ended: clears the key bytes this sender holds. */
    fun end() = keyBytes.fill(0)

    /**
     * The DATA payload for chunk [seq]: [header] (the 16-byte BPF1 header) is the associated data and the first
     * [length] bytes of [chunk] are the file bytes (zero-padded to a full chunk). Chunk 0 is preceded by the salt.
     */
    fun seal(seq: Long, header: ByteArray, chunk: ByteArray, length: Int): ByteArray {
        if (seq > FileSeal.MAX_COUNTER) throw FileRefusal(E2eeCheck.COUNTER)
        val padded = ByteArray(FileSeal.CHUNK)
        System.arraycopy(chunk, 0, padded, 0, length)
        cipher.init(Cipher.ENCRYPT_MODE, key, GCMParameterSpec(FileSeal.TAG * 8, FileSeal.nonce(seq)))
        cipher.updateAAD(header)
        val sealed = cipher.doFinal(padded)
        if (seq != 0L) return sealed
        return salt + sealed
    }
}

/**
 * Opens the chunks of one download of [size] bytes, strictly in order. After any refusal the receiver stays dead
 * and holds no key.
 */
internal class FileReceiver(private var root: ByteArray?, private val salts: SeenSalts, private val batchId: String, private val index: Long, private val size: Long) {
    private val chunks = FileSeal.chunks(size)
    private var key: SecretKeySpec? = null
    private var keyBytes: ByteArray? = null
    private var next = 0L
    private var dead = false
    private val cipher = Cipher.getInstance("AES/GCM/NoPadding")

    /** True once every chunk the size calls for opened; a DONE before that is a cut-off. */
    val complete: Boolean get() = !dead && next == chunks

    /** The file bytes of chunk [seq] (the padding cut off), or a [FileRefusal]. */
    fun open(seq: Long, header: ByteArray, payload: ByteArray): ByteArray {
        try {
            if (dead) throw FileRefusal(E2eeCheck.OPEN)
            if (seq != next || seq >= chunks || seq > FileSeal.MAX_COUNTER) throw FileRefusal(E2eeCheck.COUNTER)
            var from = 0
            if (seq == 0L) {
                if (payload.size < FileSeal.SALT) throw FileRefusal(E2eeCheck.PLAIN)
                val salt = payload.copyOfRange(0, FileSeal.SALT)
                from = FileSeal.SALT
                if (!salts.add(salt)) throw FileRefusal(E2eeCheck.SALT)
                val held = root ?: throw FileRefusal(E2eeCheck.OPEN)
                val derived = FileSeal.streamKey(held, salt, batchId, index)
                keyBytes = derived // ours, cleared by end(); the SecretKeySpec's own copy cannot be wiped
                key = SecretKeySpec(derived, "AES")
                held.fill(0)
                root = null
            }
            if (payload.size - from != FileSeal.BLOCK) throw FileRefusal(E2eeCheck.PLAIN)
            val plain = try {
                cipher.init(Cipher.DECRYPT_MODE, key ?: throw FileRefusal(E2eeCheck.OPEN), GCMParameterSpec(FileSeal.TAG * 8, FileSeal.nonce(seq)))
                cipher.updateAAD(header)
                cipher.doFinal(payload, from, payload.size - from)
            } catch (_: GeneralSecurityException) {
                throw FileRefusal(E2eeCheck.OPEN)
            }
            next++
            return plain.copyOf(minOf(FileSeal.CHUNK.toLong(), size - seq * FileSeal.CHUNK).toInt())
        } catch (refusal: FileRefusal) {
            end()
            throw refusal
        }
    }

    /** Drops the key material (a transfer that ended). */
    fun end() {
        dead = true
        root?.fill(0)
        root = null
        keyBytes?.fill(0)
        keyBytes = null
        key = null
    }
}
