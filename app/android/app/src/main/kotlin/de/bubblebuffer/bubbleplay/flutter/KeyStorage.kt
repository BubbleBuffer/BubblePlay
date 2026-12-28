package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore

/** Where the portable key text lives. Production is [DeviceKeyStore] (Keystore-wrapped). */
internal interface KeyStorage {
    /** Null only when there is no key. */
    fun load(): String?

    /** Writes the key. Only [KeyPassphrase] replaces a stored one, by the same key. */
    fun save(text: String)
}

internal class StoreKeyStorage(private val store: DeviceKeyStore) : KeyStorage {
    override fun load(): String? = store.loadPortable()
    override fun save(text: String) = store.savePortable(text)
}
