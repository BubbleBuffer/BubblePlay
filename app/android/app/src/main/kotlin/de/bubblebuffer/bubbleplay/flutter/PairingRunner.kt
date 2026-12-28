package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.auth.PairLink
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.net.PairingClient
import de.bubblebuffer.bubbleplay.net.PairingListener

/** Starts one pairing at a PC. Production is [PairingClient]; the returned function cancels it. */
internal fun interface PairingRunner {
    fun start(key: DeviceKey, link: PairLink, name: String, listener: PairingListener): () -> Unit
}

internal object ClientPairingRunner : PairingRunner {
    override fun start(key: DeviceKey, link: PairLink, name: String, listener: PairingListener): () -> Unit {
        val client = PairingClient(key, link, name, listener)
        client.start()
        return client::cancel
    }
}
