package de.bubblebuffer.bubbleplay.flutter

/**
 * Keeps the CPU awake for file transfers while the app is away: the running sound used to do that,
 * and it stops there. Held only while the app is behind and a transfer runs or waits. Main thread only.
 */
internal class TransferAwake(private val lock: Lock) {
    /** A partial wake lock; a fake in tests. */
    interface Lock {
        fun acquire()
        fun release()
    }

    private var behind = false
    private var busy = false
    private var held = false

    /** The app left the screen (true) or is on it again. */
    fun behind(value: Boolean) {
        behind = value
        update()
    }

    /** An upload or download runs or is queued. */
    fun busy(value: Boolean) {
        busy = value
        update()
    }

    private fun update() {
        val wanted = behind && busy
        if (wanted == held) return
        held = wanted
        if (wanted) lock.acquire() else lock.release()
    }
}
