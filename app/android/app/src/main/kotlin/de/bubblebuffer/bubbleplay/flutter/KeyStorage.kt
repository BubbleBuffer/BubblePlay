package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore

/** Where the portable key text lives. Production is [DeviceKeyStore] (Keystore-wrapped). */
internal interface KeyStorage {
    /** Null only when there is no key. */
    fun load(): String?

    /** Writes the key. Only [KeyPassphrase] replaces a stored one, by the same key. */
    fun save(text: String)

    /** Deletes the stored key. Throws when a part of it is left. */
    fun remove()
}

internal class StoreKeyStorage(private val store: DeviceKeyStore) : KeyStorage {
    override fun load(): String? = store.loadPortable()
    override fun save(text: String) = store.savePortable(text)
    override fun remove() = store.remove()
}
