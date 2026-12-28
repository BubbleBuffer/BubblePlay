package de.bubblebuffer.bubbleplay.net

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class SecureDesktopTest {
    private fun msg(kind: String?, vararg caps: String) = JSONObject().put("type", "desktop-state").put("desktop", "secure").apply {
        if (kind != null) put("secureKind", kind)
        put("secureCapabilities", JSONArray(caps.toList()))
    }

    @Test fun parsesKindAndKnownCapabilities() {
        assertEquals(SecureDesktop("uac", setOf("view", "deny")), SecureDesktop.parse(msg("uac", "view", "deny", "approve")))
    }

    @Test fun unknownOrMissingKindIsOtherWithoutCapabilities() {
        assertEquals(SecureDesktop("other", emptySet()), SecureDesktop.parse(JSONObject().put("desktop", "secure")))
        assertEquals("other", SecureDesktop.parse(msg("weird")).kind)
    }
}
