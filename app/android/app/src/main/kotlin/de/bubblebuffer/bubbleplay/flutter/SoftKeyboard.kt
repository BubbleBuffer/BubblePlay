package de.bubblebuffer.bubbleplay.flutter

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.view.KeyEvent
import android.view.View
import android.view.WindowInsets
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import de.bubblebuffer.bubbleplay.protocol.KeyMap
import de.bubblebuffer.bubbleplay.ui.ImeDispatchCoordinator.Action
import de.bubblebuffer.bubbleplay.ui.KeyboardInputView
import io.flutter.embedding.android.FlutterActivity

/**
 * The phone's keyboard over the session. It types into the native app's invisible editor
 * ([KeyboardInputView]) beside the Flutter view, so suggestions, corrections, swipe typing and
 * deletion behave as they do there. The Flutter view gets the focus back when it closes.
 */
internal class SoftKeyboard(private val activity: Activity, private val keys: () -> SessionKeys, private val changed: () -> Unit) :
    SoftInput, KeyboardInputView.Sink {
    private var view: KeyboardInputView? = null
    private val imm get() = activity.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
    private val flutterView: View? get() = activity.findViewById(FlutterActivity.FLUTTER_VIEW_ID)

    /** The keyboard was on screen since [show]; only then can the person have closed it. */
    private var seen = false

    override var shown = false
        private set

    override fun show(value: Boolean) {
        if (value == shown) return
        shown = value
        seen = false
        if (value) {
            val existing = view
            val target = existing ?: create()
            // A new view takes the focus only once it has been laid out.
            if (existing != null) open(target) else target.post { if (shown) open(target) }
        } else close()
        changed()
    }

    private fun open(target: KeyboardInputView) {
        target.requestFocus()
        imm.restartInput(target)
        imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT)
    }

    private fun close() {
        val target = view ?: return
        target.resetContext()
        imm.hideSoftInputFromWindow(target.windowToken, 0)
        target.clearFocus()
        flutterView?.requestFocus()
    }

    override fun resetContext() {
        view?.resetContext()
    }

    override fun resetContextAfterEdit() {
        view?.requestDeferredResetContext()
    }

    /** Hardware keys belong to the Flutter view also while the editor has the focus. */
    fun forward(event: KeyEvent): Boolean =
        view?.isFocused == true && event.keyCode != KeyEvent.KEYCODE_BACK && flutterView?.dispatchKeyEvent(event) == true

    /** The phone's clipboard as text. */
    fun clipboardText(): String? {
        val clip = (activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip
        return clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(activity)?.toString()
    }

    private fun create(): KeyboardInputView {
        val created = KeyboardInputView(activity, this)
        view = created
        // The person can close the keyboard with the system's Back.
        created.setOnApplyWindowInsetsListener { target, insets ->
            if (imeVisible(insets)) seen = true
            else if (shown && seen && target.isAttachedToWindow && activity.hasWindowFocus()) target.post { show(false) }
            insets
        }
        activity.addContentView(created, FrameLayout.LayoutParams(1, 1))
        return created
    }

    /** Before Android 11 only the size of the bottom inset tells, with calls that are deprecated since. */
    private fun imeVisible(insets: WindowInsets): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) insets.isVisible(WindowInsets.Type.ime())
        else insets.systemWindowInsetBottom > insets.stableInsetBottom

    // ---- KeyboardInputView.Sink --------------------------------------------------------------

    @SuppressLint("GestureBackNavigation") // Back is not handled here, only passed keys are read.
    // ACTION_MULTIPLE is deprecated, but still arrives from some keyboards.
    override fun onImeKey(event: KeyEvent): Boolean = keys().imeKey(
        code = KeyMap.ANDROID_TO_CODE[event.keyCode],
        unicode = event.getUnicodeChar(event.metaState),
        chorded = event.isCtrlPressed || event.isAltPressed,
        action = when (event.action) {
            KeyEvent.ACTION_DOWN -> Action.DOWN
            KeyEvent.ACTION_UP -> Action.UP
            KeyEvent.ACTION_MULTIPLE -> Action.MULTIPLE
            else -> Action.OTHER
        },
        repeats = event.repeatCount,
        characters = event.characters,
    )

    override fun onImeEdit(deleteCount: Int, insert: String): Boolean = keys().imeEdit(deleteCount, insert)

    override fun onImeDeleteForward(count: Int): Boolean = keys().imeDeleteForward(count)
}
