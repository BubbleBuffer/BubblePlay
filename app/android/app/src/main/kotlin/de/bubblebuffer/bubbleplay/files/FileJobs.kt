package de.bubblebuffer.bubbleplay.files

import android.net.Uri
import de.bubblebuffer.bubbleplay.protocol.FileWire
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest

/** One upload file of a batch, prepared before the batch is announced. */
internal class Upload(
    val source: Uri, val staged: File?, val name: String, val size: Long, val mime: String, val mtimeMs: Long,
    val purpose: String, val batch: Batch, val batchIndex: Int, val sha256: ByteArray,
)

/** One announced upload batch. */
internal class Batch(val id: String, val purpose: String, var count: Int) {
    val track = AnnounceTracker()
    var announce by track::state
    var announceSeq by track::seq
    var retried by track::retried
    val jobs = ArrayList<Upload>()
    var finished = 0
    var saved = 0
    /** Cancelled by the user: no summary message. */
    var silent = false
}

/** One offered file to download. */
internal class Download(val offerId: String, val item: FileWire.Item)

/** SHA-256 of the file, announced to the PC before the upload; fails when the bytes read differ from [size]. */
internal fun sha256Of(input: InputStream, size: Long): ByteArray {
    val digest = MessageDigest.getInstance("SHA-256")
    var total = 0L
    input.use { stream ->
        val buf = ByteArray(FileWire.MAX_CHUNK)
        while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            total += n
            digest.update(buf, 0, n)
        }
    }
    if (total != size) throw IOException("size changed while reading")
    return digest.digest()
}

/** Reads until [buffer] is full or the stream ends; -1 only at the end with nothing read. */
internal fun readUpTo(stream: InputStream, buffer: ByteArray): Int {
    var filled = 0
    while (filled < buffer.size) {
        val n = stream.read(buffer, filled, buffer.size - filled)
        if (n < 0) break
        filled += n
    }
    return if (filled == 0) -1 else filled
}
