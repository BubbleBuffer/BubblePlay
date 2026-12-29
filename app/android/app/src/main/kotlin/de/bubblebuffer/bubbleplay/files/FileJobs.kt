package de.bubblebuffer.bubbleplay.files

import android.net.Uri
import de.bubblebuffer.bubbleplay.protocol.FileWire
import java.io.File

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
