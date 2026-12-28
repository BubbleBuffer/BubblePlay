package de.bubblebuffer.bubbleplay.flutter

import android.view.KeyEvent
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A mouse in Game mode: when it is captured, what reaches the PC, and the keys that give it back. */
class MouseCaptureTest {
    private val sink = FakeSink()
    private val timers = FakeTimers()
    private val prefs = Prefs(MapStore())
    private val asked = ArrayList<String>()
    private val escapes = ArrayList<Boolean>()
    private val grab = object : MouseGrab {
        override fun request() {
            asked += "request"
        }

        override fun release() {
            asked += "release"
        }
    }
    private val mouse = MouseCapture(
        { sink }, timers, prefs, grab, { it() }, { escapes += it }, { asked += "game $it" }, {}, {}, {},
    )

    private fun sent() = sink.calls.toList().also { sink.calls.clear() }
    private fun keep(value: Boolean) = mouse.act("SetKeyboardLock", JSONObject().put("value", value))
    private fun escape(down: Boolean, first: Boolean = true) = mouse.key(KeyEvent.KEYCODE_ESCAPE, down, first, false)

    private fun capture() {
        prefs.setGameModeFor("pc", true)
        mouse.open("pc")
        mouse.pointed(press = true, mask = 1)
        mouse.captureChanged(true)
        asked.clear()
    }

    @Test
    fun aClickCapturesInGameModeAndOnlyWhatFollowsReachesThePc() {
        mouse.open("pc")
        assertFalse("Work mode points", mouse.pointed(press = true, mask = 1))
        mouse.setGame(true)
        assertTrue("movement over the picture does not point", mouse.pointed(press = false, mask = 0))
        assertEquals(emptyList<String>(), asked)
        mouse.pointed(press = true, mask = 1)
        assertEquals(listOf("request"), asked)
        mouse.captureChanged(true)
        mouse.moved(4, -3, 0f, 0f, 1)
        assertEquals("the click that captured stays here", listOf("motion 4 -3 0 0"), sent())
        mouse.moved(0, 0, 0f, 0f, 0)
        mouse.moved(0, 0, 0f, 1f, 0)
        mouse.moved(0, 0, 0f, 0f, 9)
        assertEquals(listOf("motion 0 0 0 120", "flush", "buttonmask 9"), sent())
        mouse.captureChanged(false)
        assertEquals("nothing stays held", listOf("flush", "buttonmask 0"), sent())
    }

    @Test
    fun workModeAndTheEndOfTheSessionGiveTheMouseBackAndTheModeIsKeptPerPc() {
        capture()
        mouse.setGame(false)
        assertEquals(listOf("release"), asked)
        mouse.setGame(true)
        mouse.close()
        assertEquals(listOf("release", "release"), asked)
        mouse.open("other")
        assertFalse(mouse.game)
        mouse.open("pc")
        assertTrue(mouse.game)
    }

    @Test
    fun withTheKeyboardLockEscGoesToThePcAndHoldingItReleases() {
        capture()
        assertTrue(escape(down = true))
        assertTrue(escape(down = false))
        assertEquals(listOf(true, false), escapes)
        assertEquals("a tap keeps the mouse", null, timers.scheduled)
        escape(down = true)
        assertEquals(timers.time + 1_000, timers.scheduled!!.first)
        timers.scheduled!!.second.run()
        assertEquals(listOf("release"), asked)
        mouse.captureChanged(false)
        assertTrue("its up still reaches the PC", escape(down = false))
        assertEquals(listOf(true, false, true, false), escapes)
        assertFalse("not captured: an ordinary key", escape(down = true))
    }

    @Test
    fun withoutTheKeyboardLockEscReleasesAndStaysHere() {
        capture()
        keep(false)
        assertTrue(escape(down = true))
        assertEquals(listOf("release"), asked)
        mouse.captureChanged(false)
        assertTrue(escape(down = true, first = false))
        assertTrue(escape(down = false))
        assertEquals(emptyList<Boolean>(), escapes)
        assertFalse(prefs.keyboardLock)
    }

    @Test
    fun theModeChordSwitchesOnceAndNeverReachesThePc() {
        mouse.open("pc")
        fun m(down: Boolean, first: Boolean, chord: Boolean) = mouse.key(KeyEvent.KEYCODE_M, down, first, chord)
        assertTrue(m(down = true, first = true, chord = true))
        assertTrue(m(down = true, first = false, chord = true))
        assertTrue("also when Ctrl came up first", m(down = false, first = true, chord = false))
        assertEquals(listOf("game true"), asked)
        assertFalse("a plain M is typed", m(down = true, first = true, chord = false))
        assertFalse(m(down = false, first = true, chord = false))
    }
}
