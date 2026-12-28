package de.bubblebuffer.bubbleplay.ui

import android.content.Intent
import android.net.Uri
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Files from the share sheet are read from the launch intent once; consume marks them as taken. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PendingSharesTest {
    private val file = Uri.parse("content://gallery/1")

    /** A new copy each time, as Android keeps the launch intent and hands it out again. */
    private fun shared() = PendingShares.attach(Intent(), listOf(file))

    @Test
    fun aRestoredListSendsOnlyWhatWasNotSentYet() {
        val launch = shared()
        assertEquals("not sent yet", listOf(file), PendingShares.read(launch))
        PendingShares.consume(launch)
        assertEquals("sent", emptyList<Uri>(), PendingShares.read(launch))
        val newer = Uri.parse("content://gallery/2")
        assertEquals("newer files came", listOf(newer), PendingShares.read(PendingShares.attach(Intent(), listOf(newer))))
    }

    @Test
    fun theListReopenedFromRecentsForgetsThem() {
        val again = shared().addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        PendingShares.consume(again)
        assertEquals(emptyList<Uri>(), PendingShares.read(again))
    }
}
