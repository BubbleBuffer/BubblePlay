package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.ui.ImeDispatchCoordinator.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Soft keyboard, key bar and hardware keys on one set of sticky modifiers. */
class SessionKeysTest {
    private class FakeSoft : SoftInput {
        val calls = ArrayList<String>()
        override var shown = false
        override fun show(value: Boolean) {
            shown = value
        }

        override fun resetContext() {
            calls += "reset"
        }

        override fun resetContextAfterEdit() {
            calls += "reset after edit"
        }
    }

    private val sink = FakeSink()
    private val soft = FakeSoft()
    private var live: InputSink? = sink
    private val keys = SessionKeys({ live }, soft) {}

    private fun sent() = sink.calls.toList().also { sink.calls.clear() }

    @Test
    fun aLatchedModifierGoesWithTheNextTypedCharacterOnly() {
        keys.setModifier("ControlLeft", "once")
        assertEquals("nothing goes out before the key", emptyList<String>(), sent())
        assertTrue(keys.imeEdit(0, "c"))
        assertEquals(listOf("key ControlLeft down", "key KeyC down", "key KeyC up", "key ControlLeft up"), sent())
        assertEquals(emptySet<String>(), keys.latched)
        // The shortcut was no text: the keyboard must not take it for a letter of the word.
        assertEquals(listOf("reset after edit"), soft.calls)
        assertTrue(keys.imeEdit(1, "\u00fcber\n"))
        assertEquals(
            listOf("key Backspace down", "key Backspace up", "text \u00fcber", "key Enter down", "key Enter up"),
            sent(),
        )
    }

    /** Android keeps the Win key itself; the PC still gets Win+E while the lock is on. */
    @Test
    fun winHeldOnTheHardwareGoesWithTheKeyWhenTheLockIsOn() {
        var lock = true
        val keys = SessionKeys({ live }, soft, { lock }) {}
        fun e() {
            keys.hardware(0x70008, true)
            keys.hardware(0x70008, false)
        }
        keys.metaHeld = true
        e()
        assertEquals(listOf("key MetaLeft down", "key KeyE down", "key KeyE up", "key MetaLeft up"), sent())
        lock = false
        e()
        assertEquals(listOf("key KeyE down", "key KeyE up"), sent())
    }

    @Test
    fun aLockedModifierStaysDownUntilItIsReleasedOrInputIsLost() {
        keys.setModifier("ShiftLeft", "locked")
        keys.barKey("ArrowRight", "down")
        keys.barKey("ArrowRight", "repeat")
        keys.barKey("ArrowRight", "up")
        keys.setModifier("ShiftLeft", "off")
        assertEquals(
            listOf(
                "key ShiftLeft down", "key ArrowRight down", "key ArrowRight down", "key ArrowRight up",
                "key ShiftLeft up",
            ),
            sent(),
        )
        keys.setModifier("AltLeft", "locked")
        sent()
        keys.releaseModifiers(send = false)
        assertEquals("the PC let go by itself", emptyList<String>(), sent())
        assertEquals(emptySet<String>(), keys.locked)
    }

    @Test
    fun hardwareKeysTakeTheLatchAndRepeatAsThePcNeedsIt() {
        keys.setModifier("AltLeft", "once")
        keys.hardware(0x2B, isDown = true)
        keys.hardware(0x2B, isDown = true)
        keys.hardware(0x2B, isDown = false)
        assertEquals(
            listOf("key AltLeft down", "key Tab down", "key Tab down", "key Tab up", "key AltLeft up"),
            sent(),
        )
        repeat(2) { keys.hardware(0x2A, isDown = true) }
        keys.hardware(0x2A, isDown = false)
        assertEquals("each repeat is a whole tap", List(2) { listOf("key Backspace down", "key Backspace up") }.flatten(), sent())
    }

    @Test
    fun aKeyEventOfTheSoftKeyboardIsItsCharacterUnlessItIsAShortcut() {
        fun press(code: String?, char: Char?, chorded: Boolean = false) =
            keys.imeKey(code, char?.code ?: 0, chorded, Action.DOWN, 0, null)
        // The Z key of a German layout sits where the US one has Y.
        assertTrue(press("KeyY", 'z'))
        assertTrue(press("KeyC", 'c', chorded = true))
        assertTrue(press("Backspace", null))
        assertEquals(listOf("text z", "key KeyC down", "key Backspace down", "key Backspace up"), sent())
        sink.open = false
        assertFalse("nothing is taken while the PC takes no input", press("KeyY", 'z'))
        assertFalse(keys.imeEdit(0, "word"))
        assertEquals(emptyList<String>(), sent())
    }

    @Test
    fun theShortcutsListSendsWhatItShows() {
        val router = KeysRouter(keys, soft, { null })
        val rows = (router.handle("shortcuts", null) as List<*>).map { (it as Map<*, *>)["keys"] }
        assertEquals(19, rows.size)
        router.handle("shortcut", mapOf("index" to rows.indexOf(listOf("Ctrl", "Shift", "T"))))
        assertEquals(
            listOf("key ControlLeft down", "key ShiftLeft down", "key KeyT down", "key KeyT up", "key ShiftLeft up", "key ControlLeft up"),
            sent(),
        )
        assertEquals("a chord is no text of the word being typed", listOf("reset"), soft.calls)
        router.handle("shortcut", mapOf("index" to 19))
        assertEquals(emptyList<String>(), sent())
    }

    @Test
    fun thePasteAnswersWhatBecameOfIt() {
        var clip: String? = null
        var picture = false
        val router = KeysRouter(keys, soft, { clip }, pasteFile = { picture })
        assertEquals("empty", router.handle("paste", null))
        clip = "copied"
        assertEquals("sent", router.handle("paste", null))
        assertEquals(listOf("paste copied"), sent())
        picture = true
        assertEquals("a picture goes as a file, its text is not typed", "sent", router.handle("paste", null))
        assertEquals(emptyList<String>(), sent().drop(1))
        picture = false
        live = null
        assertEquals("failed", router.handle("paste", null))
    }
}
