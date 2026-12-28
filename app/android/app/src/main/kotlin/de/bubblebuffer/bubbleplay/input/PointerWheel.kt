package de.bubblebuffer.bubbleplay.input

/** Units for pointer wheel and touchpad scroll (ACTION_SCROLL). */
object PointerWheel {
    /** WHEEL_DELTA: one notch. */
    const val NOTCH_UNITS = 120f

    /** Axis value in notches to WHEEL_DELTA units. */
    fun units(notches: Float): Float = notches * NOTCH_UNITS
}
