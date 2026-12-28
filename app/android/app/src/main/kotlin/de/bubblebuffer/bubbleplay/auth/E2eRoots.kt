package de.bubblebuffer.bubbleplay.auth

/**
 * The end-to-end root keys of one handshake (docs/architecture/relay-e2ee.md, "Keys"): one per channel and
 * direction, `HKDF-SHA256(ikm = X25519 shared secret, salt = H, info = "bubbleplay-e2e-v1 <channel> <direction>")`.
 * The viewer receives video and audio (pc-to-viewer) and moves files both ways; the file roots join the
 * same set, so one handshake yields every key.
 */
class E2eRoots private constructor(private val roots: Map<String, ByteArray>) {
    /** A copy of the root for [channel] and [direction], or null when this handshake derived none. */
    internal fun root(channel: String, direction: String): ByteArray? = roots[name(channel, direction)]?.copyOf()

    /** An independent copy: the media socket's reader owns its own until it has opened its stream keys. */
    internal fun copy(): E2eRoots = E2eRoots(roots.mapValues { it.value.copyOf() })

    fun wipe() {
        for (root in roots.values) root.fill(0)
    }

    companion object {
        const val PC_TO_VIEWER = "pc-to-viewer"
        const val VIEWER_TO_PC = "viewer-to-pc"
        private val CHANNELS = listOf("video" to PC_TO_VIEWER, "audio" to PC_TO_VIEWER, "file" to PC_TO_VIEWER, "file" to VIEWER_TO_PC)

        private fun name(channel: String, direction: String) = "$channel $direction"

        fun derive(sharedSecret: ByteArray, transcriptHash: ByteArray): E2eRoots = E2eRoots(
            CHANNELS.associate { (channel, direction) ->
                name(channel, direction) to
                    AuthCrypto.hkdf32(sharedSecret, transcriptHash, AuthCrypto.utf8("bubbleplay-e2e-v1 $channel $direction"))
            },
        )
    }
}
