package de.bubblebuffer.bubbleplay.flutter

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore
import de.bubblebuffer.bubbleplay.keys.KeyFileCodec
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.pcs.PcStore
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Runs inside this app after it was installed over the last native build, whose own code wrote the data
 * (tools/android-update/run.sh starts each method in the state it needs). Real files, preferences and Keystore.
 */
@RunWith(AndroidJUnit4::class)
class UpdateTest {
    private class Holder : AppBackend.UnlockedHolder {
        var key: DeviceKey? = null
        override fun get() = key
        override fun set(key: DeviceKey) {
            this.key = key
        }
        override fun clear() {
            key = null
        }
    }

    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val keyFile = File(context.filesDir, "device-key.bpkey")
    private val expected by lazy { JSONObject(File(context.filesDir, "update-expected.json").readText()) }

    /** The app's backend as after a start of the app: nothing unlocked yet. */
    private fun backend(holder: Holder = Holder()) = AppBackend(
        StoreKeyStorage(DeviceKeyStore(context)), PcStore.from(context), ClientPairingRunner, "Test phone", "App storage",
        unlocked = holder,
    )

    private fun AppBackend.state() = JSONObject(snapshot())
    private fun AppBackend.id() = state().getJSONObject("this_device").getString("id")
    private fun AppBackend.enroll() = state().getJSONObject("flow").get("Enroll")
    private fun AppBackend.unlock(passphrase: String) =
        act(JSONObject().put("UnlockImport", JSONObject().put("passphrase", passphrase)).toString())

    @Test
    fun theKeyThePcsAndTheSettingsAreTheOnesOfTheOldApp() {
        val holder = Holder()
        val backend = backend(holder)
        assertTrue(backend.state().isNull("flow"))
        assertEquals(expected.getString("id"), backend.id())
        assertEquals(expected.getString("id"), holder.key?.id) // the private key opens, not only its header

        val shown = backend.state().getJSONArray("pcs")
        assertEquals(
            listOf(
                listOf("AAAA-BBBB-CCCC-DDDD", "Studio PC", "https://relay-one.test", null),
                listOf("EEEE-FFFF-GGGG-HHHH", "Laptop", "https://relay-two.test:8443", "KeyChanged"),
            ),
            (0 until shown.length()).map { shown.getJSONObject(it) }.map { pc ->
                listOf(pc.getString("id"), pc.getString("name"), pc.getString("relay"), pc.opt("problem") as? String)
            },
        )
        val public = "A".repeat(43) // the pinned keys: without them a PC would have to be paired again
        assertEquals(
            listOf(
                PcEntry("AAAA-BBBB-CCCC-DDDD", public, "https://relay-one.test", "Studio PC", 1_700_000_000_000),
                PcEntry(
                    "EEEE-FFFF-GGGG-HHHH", public, "https://relay-two.test:8443", "Laptop", 1_710_000_000_000,
                    lastSeen = 1_720_000_000_000, problem = "session_pc_key_changed",
                ),
            ),
            PcStore.from(context).list(),
        )

        val prefs = Prefs(context)
        assertEquals(
            listOf<Any>("h264", true, 1, false, true, false, false, false, false, true, false, false, false, "monitor-2", "Left screen"),
            prefs.run {
                val pc = "AAAA-BBBB-CCCC-DDDD"
                listOf(
                    codec, directTouch, pointerSpeed, tapToClick, gameMode, directTouchFor(pc), gameModeFor(pc), stayConnected,
                    keyboardLock, followWindow, startFullscreen, keepScreenOn, autoCopyRemoteClipboard, defaultMonitor,
                    defaultMonitorName,
                )
            },
        )
        // Nothing the old app stored was dropped or rewritten.
        val stored = expected.getJSONObject("prefs")
        for (name in stored.keys()) {
            val now = context.getSharedPreferences(name, Context.MODE_PRIVATE).all
            for (key in stored.getJSONObject(name).keys()) {
                assertEquals("$name/$key", stored.getJSONObject(name).get(key).toString(), now[key].toString())
            }
        }
    }

    @Test
    fun aKeyWithAPassphraseAsksForItAndStaysTheSame() {
        val before = keyFile.readBytes()
        val holder = Holder()
        val backend = backend(holder)
        assertTrue((backend.enroll() as JSONObject).has("ImportUnlock"))
        backend.unlock("not the passphrase")
        assertEquals(null, holder.key)
        backend.unlock("made for this test")
        assertEquals(expected.getString("id"), holder.key?.id)
        assertTrue(backend.state().isNull("flow"))
        assertArrayEquals(before, keyFile.readBytes())
    }

    /** What a write that was cut off leaves behind: the unfinished new file, or the backup of older Android versions. */
    @Test
    fun aWriteThatWasCutOffLosesNoKey() {
        val good = keyFile.readBytes()
        val unfinished = File(keyFile.path + ".new").apply { writeBytes(good.copyOf(good.size / 2)) }
        assertEquals(expected.getString("id"), backend().id())
        unfinished.delete()

        File(keyFile.path + ".bak").writeBytes(good)
        keyFile.writeBytes(good.copyOf(good.size / 2))
        assertEquals(expected.getString("id"), backend().id())
        assertArrayEquals(good, keyFile.readBytes())
    }

    @Test
    fun aKeyThatCannotBeOpenedIsKeptAndTriedAgain() {
        val good = keyFile.readBytes()
        val damaged = good.copyOf().also { it[it.size - 1] = (it[it.size - 1].toInt() xor 1).toByte() }
        try {
            keyFile.writeBytes(damaged)
            val backend = backend()
            val other = KeyFileCodec.create("Other phone", null).also { it.key.close() }
            val import = JSONObject().put("file_name", "other.bpkey").put("text", KeyFileCodec.serialize(other.file))
            for (action in listOf("\"CreateKey\"", JSONObject().put("ImportKeyText", import).toString(), "\"CancelFlow\"")) {
                assertTrue(action.take(14), (backend.enroll() as JSONObject).has("ImportRefused"))
                backend.act(action)
                assertArrayEquals(damaged, keyFile.readBytes())
            }
            assertTrue((backend.enroll() as JSONObject).has("ImportRefused"))

            keyFile.writeBytes(good)
            backend.act("\"CancelFlow\"") // Back: the key opens again, and it is the same one
            assertTrue(backend.state().isNull("flow"))
            assertEquals(expected.getString("id"), backend.id())
        } finally {
            keyFile.writeBytes(good)
        }
    }

    @Test
    fun aFreshInstallHasNoKeyAndAsksForOne() {
        assertEquals("Choose", backend().enroll())
        assertFalse(keyFile.exists())
        assertEquals(0, PcStore.from(context).list().size)
    }
}
