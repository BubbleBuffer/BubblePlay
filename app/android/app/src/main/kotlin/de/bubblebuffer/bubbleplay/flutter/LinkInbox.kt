package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.auth.PairLink
import de.bubblebuffer.bubbleplay.auth.PairingCode

/**
 * The pairing link another app opened, for the form (app/lib/src/pairing/incoming_link.dart). It comes
 * from outside: only what [PairLink] accepts gets through, it is kept in memory until the form takes it
 * once, and nothing here pairs or stores. Main thread only.
 */
internal class LinkInbox(private val arrived: () -> Unit) {
    private var waiting: Map<String, String>? = null

    /** [text] as the other app sent it. A link that does not parse only says so. */
    fun offer(text: String) {
        val link = PairLink.parse(text)
        waiting = if (link == null) emptyMap()
        else mapOf("pcId" to link.pcId, "code" to PairingCode.display(link.code), "relay" to link.relay)
        arrived()
    }

    /** The `bubbleplay/links` method calls: `take` gives the link once; an empty one could not be read. */
    fun handle(method: String): Any? =
        if (method == "take") waiting.also { waiting = null } else StreamChannelRouter.NOT_IMPLEMENTED
}
