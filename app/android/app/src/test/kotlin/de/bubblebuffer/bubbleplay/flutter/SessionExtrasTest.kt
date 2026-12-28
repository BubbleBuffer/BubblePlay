package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.ui.KeepAlive
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Around the session: Deny on the PC's prompt, the notification that keeps it open, links from other apps. */
class SessionExtrasTest {
    private var denied = 0
    private val secure = SecurePrompt({ it() }, { denied++ }, {})

    private fun shown(): JSONObject? =
        JSONObject().put("session", JSONObject()).also(secure::fill).getJSONObject("session").optJSONObject("secure")

    private fun deny() = secure.act("DenySecurePrompt", JSONObject())

    @Test
    fun denyIsAskedOnceAndOnlyWhenThePcOffersIt() {
        deny()
        secure.show(SecureDesktop("lock", setOf("view")))
        deny()
        assertEquals("nothing to deny", 0, denied)
        secure.show(SecureDesktop("uac", setOf("view", "deny")))
        deny()
        deny()
        assertEquals(1, denied)
        assertTrue(shown()!!.getBoolean("deny_pending"))
        secure.result(false, "")
        assertEquals("failed", shown()!!.getString("deny_error"))
        assertFalse(shown()!!.getBoolean("deny_pending"))
        secure.show(SecureDesktop("lock", setOf("view", "deny")))
        assertTrue("another screen forgets the last answer", shown()!!.isNull("deny_error"))
        assertEquals("Lock", shown()!!.getString("kind"))
        secure.show(null)
        assertNull(shown())
    }

    private val calls = ArrayList<String>()
    private var wanted = true
    private val notice = object : SessionNotice {
        override fun start(host: String) {
            calls += "start $host"
            KeepAlive.requested()
        }

        override fun stop() {
            calls += "stop"
            KeepAlive.stopped()
        }
    }
    private val background = BackgroundSession({ wanted }, notice, { calls += "front $it" }, { calls += "disconnect" })
        .also { KeepAlive.owner = it }

    @After
    fun reset() {
        KeepAlive.stopped()
        KeepAlive.owner = null
    }

    @Test
    fun theNotificationKeepsTheSessionInFullUntilAndroidEndsIt() {
        background.opened("relay.example")
        background.hidden()
        assertEquals("the session does not learn that the app is behind", listOf("start relay.example"), calls)
        KeepAlive.ended()
        assertEquals("front false", calls.last())
        background.shown()
        assertEquals("front true", calls.last())
        background.closed()
        assertFalse("already gone", "stop" in calls)
    }

    @Test
    fun disconnectOnTheNotificationEndsTheSessionAndWithoutItTheGraceApplies() {
        background.opened("r")
        KeepAlive.disconnectRequested()
        background.closed()
        assertEquals(listOf("start r", "disconnect"), calls)
        calls.clear()
        wanted = false
        background.opened("r")
        background.hidden()
        assertEquals(listOf("front false"), calls)
    }

    @Test
    fun switchingStayConnectedActsOnTheRunningSession() {
        wanted = false
        background.settingChanged()
        background.opened("r")
        assertEquals("nothing runs yet, then it is off", emptyList<String>(), calls)
        wanted = true
        background.settingChanged()
        wanted = false
        background.settingChanged()
        assertEquals(listOf("start r", "stop"), calls)
        background.closed()
        wanted = true
        background.settingChanged()
        assertEquals("no session to keep", 2, calls.size)
    }

    @Test
    fun aPairLinkIsHandedOverOnceAndABadOneOnlySaysSo() {
        var arrived = 0
        val inbox = LinkInbox { arrived++ }
        val pc = "pc=77VH-7M56-8GJK-Y12J"
        inbox.offer("bubbleplay://pair?relay=https%3A%2F%2Frelay.example&$pc&code=70Q1K9MXR1")
        assertEquals(
            mapOf("pcId" to "77VH-7M56-8GJK-Y12J", "code" to "70Q1K-9MXR1", "relay" to "https://relay.example"),
            inbox.handle("take"),
        )
        assertNull(inbox.handle("take"))
        for (bad in listOf("bubbleplay://pair?$pc", "https://relay.example/", "bubbleplay://pair?relay=file%3A%2F%2Fx&$pc&code=70Q1K9MXR1")) {
            inbox.offer(bad)
            assertEquals(bad, emptyMap<String, String>(), inbox.handle("take"))
        }
        assertEquals(4, arrived)
    }
}
