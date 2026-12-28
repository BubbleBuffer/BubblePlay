package de.bubblebuffer.bubbleplay.flutter

import android.app.Activity
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import io.flutter.embedding.android.FlutterActivity
import kotlin.math.roundToInt

/** Android's side of [MouseCapture]: the Flutter view captures the mouse, the activity passes its events on. */
internal class PointerGrab(private val activity: Activity, private val soft: () -> SoftInput?, private val mouse: () -> MouseCapture?) : MouseGrab {
    private val view: View? get() = activity.findViewById(FlutterActivity.FLUTTER_VIEW_ID)

    override fun request() {
        val target = view?.takeIf { activity.hasWindowFocus() } ?: return
        // Captured events go to the view that has the focus; the soft keyboard gives it up.
        soft()?.show(false)
        target.requestFocus()
        target.setOnCapturedPointerListener { _, event ->
            captured(event)
            true
        }
        target.requestPointerCapture()
    }

    override fun release() {
        view?.takeIf { it.hasPointerCapture() }?.releasePointerCapture()
    }

    private fun captured(event: MotionEvent) {
        var dx = 0f
        var dy = 0f
        if (event.actionMasked == MotionEvent.ACTION_MOVE || event.actionMasked == MotionEvent.ACTION_HOVER_MOVE) {
            dx = event.x
            dy = event.y
            for (h in 0 until event.historySize) {
                dx += event.getHistoricalX(h)
                dy += event.getHistoricalY(h)
            }
        }
        val scroll = event.actionMasked == MotionEvent.ACTION_SCROLL
        mouse()?.moved(
            dx.roundToInt(), dy.roundToInt(),
            if (scroll) event.getAxisValue(MotionEvent.AXIS_HSCROLL) else 0f,
            if (scroll) event.getAxisValue(MotionEvent.AXIS_VSCROLL) else 0f,
            // Android's first five buttons are the PC's: left, right, middle, back, forward.
            event.buttonState and ALL_BUTTONS,
        )
    }

    /** A key of a real keyboard; true when it ends here. */
    fun key(event: KeyEvent): Boolean {
        val device = event.device ?: return false
        if (device.isVirtual || event.deviceId == KeyCharacterMap.VIRTUAL_KEYBOARD) return false
        if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
        return mouse()?.key(
            event.keyCode, event.action == KeyEvent.ACTION_DOWN, event.repeatCount == 0,
            chord = event.isCtrlPressed && event.isAltPressed && event.isShiftPressed,
        ) == true
    }

    /** A finger on the screen gives the mouse back. */
    fun touch(event: MotionEvent) {
        if (!event.isFromSource(InputDevice.SOURCE_MOUSE)) release()
    }

    private companion object {
        const val ALL_BUTTONS = 0x1F
    }
}
