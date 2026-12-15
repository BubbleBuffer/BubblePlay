package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.auth.PairLink
import java.net.URI

/** Reading what the user typed or pasted into the pairing form: a pairing link and a relay address. */
internal object PairLinks {
    fun parseLink(text: String): ParsedLink? {
        PairLink.parse(text.trim())?.let { return ParsedLink(it.relay, it.pcId, it.code) }
        // The browser's form: https://<relay>/pair#pc=<id>&code=<code>
        val uri = try {
            URI(text.trim())
        } catch (e: Exception) {
            return null
        }
        if (uri.scheme?.lowercase() !in setOf("https", "http") || uri.rawPath != "/pair") return null
        val params = (uri.rawFragment ?: "").split('&').mapNotNull {
            val parts = it.split('=', limit = 2)
            if (parts.size == 2) parts[0] to java.net.URLDecoder.decode(parts[1], "UTF-8") else null
        }.toMap()
        val origin = relayOrigin("${uri.scheme}://${uri.rawAuthority}") ?: return null
        return ParsedLink(origin, params["pc"].orEmpty(), params["code"].orEmpty())
    }

    class ParsedLink(val relay: String, val pcId: String, val code: String)

    /** The origin of a typed relay address (http only for a loopback host), or null. */
    fun relayOrigin(text: String): String? {
        val uri = try {
            URI(text.trim())
        } catch (e: Exception) {
            return null
        }
        val scheme = uri.scheme?.lowercase() ?: return null
        val host = uri.host?.lowercase() ?: return null
        if (uri.rawUserInfo != null) return null
        if (scheme == "http" && host != "localhost" && host != "127.0.0.1" && host != "[::1]") return null
        if (scheme != "http" && scheme != "https") return null
        return "$scheme://$host" + if (uri.port == -1) "" else ":${uri.port}"
    }
}
