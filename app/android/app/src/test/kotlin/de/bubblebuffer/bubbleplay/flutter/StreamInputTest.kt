package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.protocol.KeyMap
import de.bubblebuffer.bubbleplay.protocol.CursorState
import de.bubblebuffer.bubbleplay.ui.PrefStore
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Records what reaches the PC, one line per call. */
internal class FakeSink : InputSink {
    val calls = ArrayList<String>()
    var open = true
    override fun inputOpen() = open
    override fun text(value: String): Boolean {
        calls += "text $value"
        return true
    }

    override fun paste(text: String): Boolean {
        calls += "paste $text"
        return true
    }

    override var buttonMask = 0
    override fun buttons(mask: Int): Boolean {
        calls += "buttonmask $mask"
        buttonMask = mask
        return true
    }

    override fun key(code: String, up: Boolean): Boolean {
        calls += "key $code ${if (up) "up" else "down"}"
        return true
    }

    override fun absoluteNormalized(nx: Float, ny: Float) {
        calls += "abs %.3f %.3f".format(java.util.Locale.US, nx, ny)
    }

    override fun buttonsAt(x: Int, y: Int, mask: Int): Boolean {
        calls += "buttons $x $y $mask"
        buttonMask = mask
        return true
    }

    override fun motion(dx: Int, dy: Int, wheelX: Int, wheelY: Int) {
        calls += "motion $dx $dy $wheelX $wheelY"
    }

    override fun flushMotion(): Boolean {
        calls += "flush"
        return true
    }

    override fun hasPendingInput() = false
    override fun hasPendingCursorMotion() = false
    override fun inputReady() = Unit
    override fun inputLost() = Unit
    override fun releaseAll() {
        calls += "releaseAll"
        buttonMask = 0
    }
}

internal class FakeTimers : InputTimers {
    var time = 1_000L
    val frames = ArrayList<Runnable>()
    var scheduled: Pair<Long, Runnable>? = null
    override fun now() = time
    override fun postFrame(task: Runnable) {
        frames += task
    }

    override fun postAt(uptimeMillis: Long, task: Runnable) {
        scheduled = uptimeMillis to task
    }

    override fun cancel(task: Runnable) {
        if (scheduled?.second === task) scheduled = null
    }
}

internal class MapStore : PrefStore, PrefStore.Editor {
    val values = HashMap<String, Any>()
    override fun getString(key: String) = values[key] as? String
    override fun getBoolean(key: String) = values[key] as? Boolean
    override fun getInt(key: String) = values[key] as? Int
    override fun edit(block: PrefStore.Editor.() -> Unit) = block()
    override fun putString(key: String, value: String) { values[key] = value }
    override fun putBoolean(key: String, value: Boolean) { values[key] = value }
    override fun putInt(key: String, value: Int) { values[key] = value }
    override fun remove(key: String) { values.remove(key) }
}

/** Pointer and key mapping from Dart events to the Kotlin input path, against fakes. */
class StreamInputTest {
    private val sink = FakeSink()
    private val timers = FakeTimers()
    private var live: FakeSink? = sink
    private val keys = SessionKeys({ live }, SoftInput.None) {}
    private val prefs = Prefs(MapStore())
    private val views = ArrayList<PointerView>()
    private var clicks = 0
    private val listener = object : PointerListener {
        override fun onPointerView(view: PointerView) {
            views += view
        }

        override fun onButtons() {
            clicks++
        }
    }
    private val input = StreamInput({ live }, timers, prefs, listener, withModifiers = keys::buttons).also {
        prefs.setDirectTouchFor("pc", true)
        it.open("pc")
        it.videoSize(1920, 1080)
    }

    private fun pointer(kind: String, x: Double, y: Double, id: Int = 1, areaW: Double = 960.0, areaH: Double = 540.0) =
        input.pointer(
            mapOf("kind" to kind, "id" to id, "x" to x, "y" to y, "areaWidth" to areaW, "areaHeight" to areaH),
        )

    private fun scroll(dy: Double) = input.pointer(
        mapOf(
            "kind" to "scroll", "id" to 0, "x" to 10.0, "y" to 10.0,
            "areaWidth" to 960.0, "areaHeight" to 540.0, "dx" to 0.0, "dy" to dy,
        ),
    )

    @Test
    fun tapClicksWhereTheFingerIsInStreamCoordinates() {
        pointer("down", 480.0, 270.0)
        timers.time += 50
        pointer("up", 480.0, 270.0)
        // The middle of the area is the middle of the picture; left button down, then up.
        assertTrue(sink.calls.toString(), sink.calls.contains("abs 0.500 0.500"))
        val buttons = sink.calls.filter { it.startsWith("buttons") }
        assertEquals(listOf("buttons 32768 32768 1", "buttons 32768 32768 0"), buttons)
    }

    @Test
    fun aLatchedModifierGoesWithTheNextClickOrDragOnlyAndALockStays() {
        fun sent() = sink.calls.filter { it.startsWith("key") || it.startsWith("button") }.also { sink.calls.clear() }
        fun tap() {
            pointer("down", 480.0, 270.0)
            pointer("up", 480.0, 270.0)
        }
        val click = listOf("buttons 32768 32768 1", "buttons 32768 32768 0")
        keys.setModifier("ControlLeft", "once")
        tap()
        assertEquals(listOf("key ControlLeft down") + click + "key ControlLeft up", sent())
        assertEquals(emptySet<String>(), keys.latched)
        tap()
        assertEquals(click, sent())

        keys.setModifier("ShiftLeft", "locked")
        tap()
        tap()
        assertEquals(listOf("key ShiftLeft down") + click + click, sent())
        keys.setModifier("ShiftLeft", "off")
        sent()

        // A mouse drag: Alt is held until the button comes up, or until everything is let go.
        keys.setModifier("AltLeft", "once")
        keys.buttons(1) { sink.buttons(1) }
        assertEquals(listOf("key AltLeft down", "buttonmask 1"), sent())
        keys.releaseModifiers()
        keys.buttons(0) { sink.buttons(0) }
        assertEquals(listOf("key AltLeft up", "buttonmask 0"), sent())
    }

    @Test
    fun areaWiderThanThePictureIsLetterboxed() {
        // 2000 x 540 area for a 16:9 picture: the picture is 960 wide, centred (offset 520).
        pointer("down", 520.0, 0.0, areaW = 2000.0, areaH = 540.0)
        timers.time += 50
        pointer("up", 520.0, 0.0, areaW = 2000.0, areaH = 540.0)
        assertTrue(sink.calls.toString(), sink.calls.contains("abs 0.000 0.000"))
    }

    @Test
    fun positionsOutsideThePictureAreClamped() {
        pointer("down", 2000.0, -50.0, areaW = 2000.0, areaH = 540.0)
        timers.time += 50
        pointer("up", 2000.0, -50.0, areaW = 2000.0, areaH = 540.0)
        assertTrue(sink.calls.toString(), sink.calls.contains("abs 1.000 0.000"))
    }

    @Test
    fun scrollBecomesWheelUnitsWithDownMeaningNegative() {
        // 40 logical px per notch, 120 units per notch: 40 px down is one notch down.
        scroll(40.0)
        assertEquals(listOf("motion 0 0 0 -120"), sink.calls)
    }

    @Test
    fun smallScrollsAccumulateInsteadOfGettingLost() {
        repeat(3) { scroll(5.0) }
        // 3 x 5 px = 15 px = 45 units: whole units out, nothing lost.
        val total = sink.calls.filter { it.startsWith("motion") }.sumOf { it.split(" ")[4].toInt() }
        assertEquals(-45, total)
    }

    @Test
    fun longPressIsScheduledAndLiftingItRightClicks() {
        pointer("down", 480.0, 270.0)
        val (at, task) = timers.scheduled!!
        assertTrue(at > timers.time)
        timers.time = at
        task.run()
        // Direct mode only arms the long press; the lift decides (no movement: right click).
        assertTrue(sink.calls.toString(), sink.calls.isEmpty())
        pointer("up", 480.0, 270.0)
        val buttons = sink.calls.filter { it.startsWith("buttons") }
        assertEquals(listOf("buttons 32768 32768 2", "buttons 32768 32768 0"), buttons)
    }

    /** A trackpad drag of [dx] in two moves, the finger still down. */
    private fun drag(dx: Double) {
        pointer("down", 100.0, 100.0)
        pointer("move", 100.0 + dx / 2, 100.0)
        pointer("move", 100.0 + dx, 100.0)
    }

    private fun pc(ack: Int, x: Int, y: Int, inBounds: Boolean = true) =
        input.cursor(CursorState(ack, x, y, hasAck = true, inBounds = inBounds, visible = true))

    @Test
    fun trackpadMovesTheCursorFromWhereItIsAndIsKeptForThePc() {
        input.setDirect(false)
        drag(60.0)
        // 60 px at the default gain of 1.6 over a 960 px picture: a tenth, from the middle.
        assertEquals("abs 0.600 0.500", sink.calls.last { it.startsWith("abs") })
        assertEquals(0.6f, views.last().cursorX, 1e-4f)
        assertTrue(views.last().shown)
        assertFalse(prefs.directTouchFor("pc"))
    }

    @Test
    fun theCursorRunsAheadAndSettlesOnThePcsAnswer() {
        input.setDirect(false)
        drag(60.0)
        pointer("up", 160.0, 100.0)
        input.sequenceSent(7)
        pc(ack = 6, x = 0, y = 0)
        assertEquals("an older answer does not pull it back", 0.6f, views.last().cursorX, 1e-4f)
        pc(ack = 7, x = 39000, y = 32768)
        assertEquals(39000 / 65535f, views.last().cursorX, 1e-4f)
        pc(ack = 7, x = 0, y = 0, inBounds = false)
        assertFalse("on another monitor", views.last().shown)
    }

    @Test
    fun pinchKeepsThePointUnderTheFingersAndTheTrackpadViewFollowsTheCursor() {
        // Direct touch: fingers 100 px apart around (240, 135) spread to 200 px.
        pointer("down", 190.0, 135.0, id = 1)
        pointer("down", 290.0, 135.0, id = 2)
        // In turns of a pixel, as fingers do: a jump of one finger moves the middle, which pans.
        for (step in 1..50) {
            pointer("move", 190.0 - step, 135.0, id = 1)
            pointer("move", 290.0 + step, 135.0, id = 2)
        }
        val pinched = views.last()
        assertEquals(2f, pinched.zoom, 1e-3f)
        assertEquals(240f, pinched.x + 240f * pinched.zoom, 1f)
        pointer("cancel", 0.0, 0.0)

        input.setDirect(false)
        input.resetZoom()
        input.zoomBy(4.0)
        drag(120.0)
        val followed = views.last()
        assertEquals("the cursor is in the middle", 480f, followed.x + followed.cursorX * 960f * 4f, 0.5f)
    }

    @Test
    fun switchingTheModeOrLeavingTheAppEndsADrag() {
        input.setDirect(false)
        fun hold() {
            pointer("down", 100.0, 100.0)
            timers.time = timers.scheduled!!.first
            timers.scheduled!!.second.run()
            assertEquals(1, sink.buttonMask)
        }
        hold()
        input.setDirect(true)
        assertEquals("buttons 32768 32768 0", sink.calls.last())
        pointer("up", 100.0, 100.0)

        input.setDirect(false)
        hold()
        assertEquals("every press resets the typing context", 3, clicks)
        input.letGo()
        assertEquals("releaseAll", sink.calls.last())
        pointer("up", 100.0, 100.0)
        assertEquals("the finger that lifts later clicks nothing", "releaseAll", sink.calls.last())
    }

    @Test
    fun aMousePointsWhereItIsInTrackpadModeToo() {
        input.setDirect(false)
        fun mouse(kind: String, buttons: Int) = input.pointer(
            mapOf(
                "kind" to kind, "id" to 9, "x" to 240.0, "y" to 135.0, "mouse" to true, "buttons" to buttons,
                "areaWidth" to 960.0, "areaHeight" to 540.0,
            ),
        )
        mouse("down", 2)
        mouse("up", 0)
        assertEquals(listOf("buttons 16384 16384 2", "buttons 16384 16384 0"), sink.calls.filter { it.startsWith("buttons") })
    }

    @Test
    fun pointerWithNoSessionIsIgnored() {
        live = null
        pointer("down", 1.0, 1.0)
        assertTrue(sink.calls.isEmpty())
    }

    @Test
    fun keyUsageGoesToTheDomCodeAndDownIsNotUp() {
        keys.hardware(0x70004, isDown = true)
        keys.hardware(0x70004, isDown = false)
        keys.hardware(0x700E1, isDown = true)
        keys.hardware(0x70052, isDown = true)
        assertEquals(listOf("key KeyA down", "key KeyA up", "key ShiftLeft down", "key ArrowUp down"), sink.calls)
    }

    @Test
    fun unknownKeyUsageIsDropped() {
        keys.hardware(0x70001, isDown = true)
        keys.hardware(0x7FFFF, isDown = true)
        assertTrue(sink.calls.isEmpty())
    }

    @Test
    fun hidTableCoversTheMainBlock() {
        assertEquals("Digit1", HidKeys.code(0x1E))
        assertEquals("Digit0", HidKeys.code(0x27))
        assertEquals("F1", HidKeys.code(0x3A))
        assertEquals("F12", HidKeys.code(0x45))
        assertEquals("F13", HidKeys.code(0x68))
        assertEquals("Numpad1", HidKeys.code(0x59))
        assertEquals("Numpad0", HidKeys.code(0x62))
        assertEquals("NumpadEnter", HidKeys.code(0x58))
        assertEquals("MetaRight", HidKeys.code(0xE7))
        assertNull(HidKeys.code(0x00))
    }

    @Test
    fun everyMappedCodeIsKnownToTheKeyMap() {
        for (usage in 0..0xFF) {
            val code = HidKeys.code(usage) ?: continue
            assertTrue("$code (usage $usage)", KeyMap.descriptor(code) != null)
        }
    }

    @Test
    fun routerAnswersTheChannelMethods() {
        var texture: Int? = null
        val router = StreamChannelRouter(input, keys) { texture }
        assertNull(router.handle("textureId", null))
        texture = 7
        assertEquals(7, router.handle("textureId", null))
        assertNull(router.handle("videoRect", mapOf("x" to 0.0)))
        router.handle("key", mapOf("usage" to 0x70004, "down" to true, "modifiers" to 0))
        assertEquals(listOf("key KeyA down"), sink.calls)
        assertTrue(router.handle("nope", null) === StreamChannelRouter.NOT_IMPLEMENTED)
        val pointer = PointerRouter(input)
        pointer.handle("speed", mapOf("value" to 9))
        pointer.handle("tapToClick", mapOf("value" to false))
        pointer.handle("direct", mapOf("value" to false))
        assertEquals(Triple(9, false, false), Triple(prefs.pointerSpeed, prefs.tapToClick, prefs.directTouchFor("pc")))
    }
}
