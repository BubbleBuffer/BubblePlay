package de.bubblebuffer.bubbleplay.files

import de.bubblebuffer.bubbleplay.protocol.FileWire
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.json.JSONObject

/** What ends a sealed upload (docs/architecture/relay-e2ee.md, "Sealed result"): the clear RESULT alone never counts as success. */
class UploadResultTest {
    private val ok = UploadResult.Outcome.Success

    @Test
    fun aClearOkAloneNeverSucceedsAndOnlyAMatchingSealedOkDoes() {
        // A forged clear RESULT ok: the sender waits, and without a sealed result the upload ends as not confirmed.
        val forged = UploadResult(sealed = true)
        assertEquals(UploadResult.Outcome.Pending, forged.onClear(true, null))
        assertEquals(UploadResult.Outcome.NotConfirmed, forged.onTimeout())
        // A relay that drops both the clear RESULT and the close: DONE alone starts the wait, so the timeout still ends it.
        assertEquals(UploadResult.Outcome.Pending, UploadResult(sealed = true).onDoneSent())
        assertNull(UploadResult(sealed = false).onDoneSent())
        // The same after a close that follows DONE.
        assertEquals(UploadResult.Outcome.Pending, UploadResult(sealed = true).onClosedAfterDone())

        // The sealed ok decides, before or after the clear hint.
        val after = UploadResult(sealed = true)
        assertEquals(UploadResult.Outcome.Pending, after.onClear(true, null))
        assertEquals(ok, after.onSealed(true, null))
        assertEquals(ok, UploadResult(sealed = true).onSealed(true, null))

        // A failure from either side fails the transfer; a sealed ok:false carries its error.
        assertEquals("hash-mismatch", (UploadResult(sealed = true).onClear(false, "hash-mismatch") as UploadResult.Outcome.Failed).error)
        assertEquals("size-mismatch", (UploadResult(sealed = true).onSealed(false, "size-mismatch") as UploadResult.Outcome.Failed).error)

        // Unsealed sessions behave as before: the clear RESULT ends the upload, a close fails it.
        assertEquals(ok, UploadResult(sealed = false).onClear(true, null))
        assertEquals(FileTransfers.ERR_CONNECTION, (UploadResult(sealed = false).onClosedAfterDone() as UploadResult.Outcome.Failed).error)

        // The message both directions use.
        val id = "0123456789abcdef0123456789abcdef"
        val parsed = FileWire.parseFileResult(JSONObject(FileWire.fileResultMessage(id, 3, false, "hash-mismatch").toString()))
        assertNotNull(parsed)
        assertEquals(FileWire.FileResult(id, 3, false, "hash-mismatch"), parsed)
        assertNull(FileWire.parseFileResult(JSONObject(FileWire.fileResultMessage("short", 3, true, null).toString())))
        assertTrue(FileTransfers.ERR_NOT_CONFIRMED.isNotEmpty())
    }
}
