package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.keys.DeviceKeyException
import de.bubblebuffer.bubbleplay.keys.KeyFileCodec

/**
 * Sets, changes or removes the passphrase of the stored key, by the rules of the native app's
 * `DeviceKeyActivity`: a protected key takes its passphrase first, and the key itself never changes. A
 * passphrase is neither kept nor logged, and no error text quotes one. Argon2id: not on the main thread.
 */
internal class KeyPassphrase(private val keys: KeyStorage, private val remove: () -> Unit = keys::remove) {
    /** The `bubbleplay/key` calls. */
    fun handle(method: String, args: Map<String, Any?>?): Any? = when (method) {
        "protected" -> keys.load()?.let(KeyFileCodec::parse)?.isProtected == true
        "remove" -> {
            remove()
            null
        }
        "change" -> change(args?.get("current") as? String, args?.get("next") as? String)
        else -> StreamChannelRouter.NOT_IMPLEMENTED
    }

    /** Null when it is done, else what the person reads. An empty [next] leaves the key without one. */
    private fun change(current: String?, next: String?): String? {
        try {
            val file = KeyFileCodec.parse(keys.load() ?: return FAILED)
            KeyFileCodec.unlock(file, if (file.isProtected) current.orEmpty() else null).use { key ->
                keys.save(KeyFileCodec.serialize(KeyFileCodec.rewrap(file, key, next?.ifEmpty { null })))
            }
            return null
        } catch (e: DeviceKeyException) {
            return if (e.reason == DeviceKeyException.Reason.AUTHENTICATION_FAILED) WRONG else FAILED
        } catch (_: Exception) {
            return FAILED // the store has logged why
        }
    }

    companion object {
        const val WRONG = "That passphrase did not open the key."
        private const val FAILED = "The passphrase could not be changed."
    }
}
