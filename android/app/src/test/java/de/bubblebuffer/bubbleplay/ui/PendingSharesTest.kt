package de.bubblebuffer.bubbleplay.ui

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config

/** Files from the share sheet go to the PC once, also when Android ends the process and restores the screen. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PendingSharesTest {
    private val file = Uri.parse("content://gallery/1")

    /** A new copy each time, as Android keeps the launch intent and hands it out again. */
    private fun shared() = PendingShares.attach(Intent(), listOf(file))

    /** What is still to be sent after [used] ran and Android restored the screen from its launch intent. */
    private fun afterRestore(used: (ActivityController<MainActivity>) -> Unit): List<Uri> {
        val state = Bundle()
        val first = Robolectric.buildActivity(MainActivity::class.java, shared()).create()
        used(first)
        first.saveInstanceState(state)
        return PendingShares.read(Robolectric.buildActivity(MainActivity::class.java, shared()).create(state).get().intent)
    }

    @Test
    fun aRestoredListSendsOnlyWhatWasNotSentYet() {
        assertEquals("not sent yet", listOf(file), afterRestore {})
        val pc = PcEntry("77VH-7M56-8GJK-Y12J", "k", "https://relay.example", "Studio", 0)
        assertEquals("sent", emptyList<Uri>(), afterRestore { it.get().connect(pc) })
        assertEquals("newer files came", emptyList<Uri>(), afterRestore { it.newIntent(shared()) })
    }

    @Test
    fun theListReopenedFromRecentsForgetsThem() {
        val again = shared().addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        val screen = Robolectric.buildActivity(MainActivity::class.java, again).create().get()
        assertEquals(emptyList<Uri>(), PendingShares.read(screen.intent))
    }
}
