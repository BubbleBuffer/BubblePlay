package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The settings that act on a running session, as the native app's StreamActivity does. */
class SessionSettingsTest {
    private val prefs = Prefs(MapStore())
    private val calls = ArrayList<String>()
    private val monitors = SessionMonitors(
        prefs, { it() }, { calls += "pick $it" }, { calls += "follow $it" }, { calls += "named" }, {},
    )

    private fun list(selected: Int) =
        List(3) { Session.Monitor("M$it", "Screen $it", 1920, 1080, it == selected) }

    private fun set(name: String, value: Any) = monitors.act(name, JSONObject().put("value", value))

    private fun session() = JSONObject().put("settings", JSONObject()).put("session", JSONObject())
        .also(monitors::fill)

    @Test
    fun theDefaultMonitorIsAskedForOnceForEachSession() {
        prefs.setDefaultMonitor("M2", "Screen 2")
        monitors.listed(emptyList(), "not yet")
        monitors.listed(list(selected = 0), null)
        monitors.listed(list(selected = 0), null)
        assertEquals("a monitor the person picked later stays", listOf("pick 2"), calls)
        monitors.reset()
        monitors.listed(list(selected = 2), null)
        assertEquals("already there", 1, calls.size)
        set("SetDefaultMonitor", "M1")
        assertEquals(listOf("pick 2", "named", "pick 1"), calls)
        assertEquals("Screen 1", prefs.defaultMonitorName)
        set("SetDefaultMonitor", JSONObject.NULL)
        assertTrue(session().getJSONObject("settings").isNull("default_monitor"))
        assertEquals("the host's choice moves nothing", 4, calls.size)
    }

    @Test
    fun followingShowsWhatThePcSaysAndIsOnlyAskedOfOneThatCan() {
        fun shown() = session().getJSONObject("session").run {
            getBoolean("follow_window_available") to getBoolean("follow_window")
        }
        set("SetFollowWindow", true)
        assertEquals(false to false, shown())
        assertFalse("the PC cannot", prefs.followWindow)
        monitors.followCapability(true)
        set("SetFollowWindow", true)
        assertEquals(true to true, shown())
        monitors.followState(false)
        assertEquals("the PC turned it off", true to false, shown())
        assertTrue(prefs.followWindow)
        assertEquals(listOf("follow true"), calls)
    }

    @Test
    fun theScreenIsHeldOnlyDuringASessionAndACodecSaysWhetherItReconnects() {
        val screen = ArrayList<Boolean>()
        var outdated = false
        val settings = PhoneSettings(prefs, { screen += it }, {}, { outdated }) {}
        settings.handle("keepScreenOn", mapOf("value" to true))
        settings.session(open = true)
        settings.handle("keepScreenOn", mapOf("value" to false))
        settings.handle("keepScreenOn", mapOf("value" to true))
        settings.session(open = false)
        assertEquals(listOf(false, true, false, true, false), screen)
        assertEquals(false, settings.handle("codec", mapOf("value" to "h264")))
        outdated = true
        assertEquals(true, settings.handle("codec", mapOf("value" to "hevc")))
        assertEquals("hevc", prefs.codec)
    }

    @Test
    fun theLastFrameShowsFromTheLostSurfaceToTheNextLiveFrameAndNeverInTheNextSession() {
        val shown = ArrayList<String>()
        val covers = StreamCovers(object : CoverListener {
            override fun onFrozen(jpeg: ByteArray?, waiting: Boolean) {
                shown += if (jpeg == null) "none" else "frame waiting=$waiting"
            }

            override fun onPreview(jpeg: ByteArray?) = Unit
        })
        lateinit var copied: (ByteArray?) -> Unit
        covers.leaving { copied = it }
        covers.surfaceLost()
        copied(ByteArray(1))
        covers.status(error = true)
        covers.liveFrame()
        assertEquals(listOf("frame waiting=true", "frame waiting=false", "none"), shown)
        shown.clear()
        covers.leaving { copied = it }
        covers.clear()
        covers.surfaceLost()
        copied(ByteArray(1))
        assertEquals("a copy that comes after the session ended", emptyList<String>(), shown)
    }
}
