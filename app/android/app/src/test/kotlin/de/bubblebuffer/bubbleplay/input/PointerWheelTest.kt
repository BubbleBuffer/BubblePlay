package de.bubblebuffer.bubbleplay.input

import org.junit.Assert.assertEquals
import org.junit.Test

class PointerWheelTest {
    @Test
    fun notchesBecomeWheelDeltaUnits() {
        assertEquals(120f, PointerWheel.units(1f), 0f)
        assertEquals(-240f, PointerWheel.units(-2f), 0f)
        assertEquals(30f, PointerWheel.units(0.25f), 1e-6f)
    }
}
