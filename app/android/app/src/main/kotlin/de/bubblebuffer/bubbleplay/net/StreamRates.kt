package de.bubblebuffer.bubbleplay.net

import java.util.Locale

/** Frame rates between two looks at a session's frame counters, for the log line every 5 s. */
internal class StreamRates {
    private var at = 0L
    private var received = 0L
    private var decoded = 0L
    private var presented = 0L
    private var skipped = 0L

    /** The rates since the last line; null while it is too early or no frame came in. */
    fun line(now: Long, received: Long, decoded: Long, presented: Long, skipped: Long): String? {
        val elapsed = now - at
        if (at != 0L && elapsed < 5_000) return null
        fun fps(frames: Long) = "%.1f".format(Locale.US, frames * 1000.0 / elapsed)
        val line = if (at == 0L || received == this.received) null else
            "recv=${fps(received - this.received)}fps decoded=${fps(decoded - this.decoded)}fps " +
                "presented=${fps(presented - this.presented)}fps skipped=${skipped - this.skipped}"
        if (at != 0L) { this.received = received; this.decoded = decoded; this.presented = presented; this.skipped = skipped }
        at = now
        return line
    }
}
