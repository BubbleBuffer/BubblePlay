package de.bubblebuffer.bubbleplay

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore
import de.bubblebuffer.bubbleplay.keys.KeyFileCodec
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.pcs.PcStore
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Runs inside the last native build (run.sh copies it into that checkout): the app's own classes write a key, two paired
 * PCs and every setting, none at its default. What was written is noted in `update-expected.json` for UpdateTest, without
 * the key: only its public id.
 */
@RunWith(AndroidJUnit4::class)
class OldAppWritesTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun writeEverything() {
        val passphrase = InstrumentationRegistry.getArguments().getString("passphrase")
        val fresh = KeyFileCodec.create("Test phone", passphrase)
        DeviceKeyStore(context).savePortable(KeyFileCodec.serialize(fresh.file))
        fresh.key.close()

        val pcs = PcStore.from(context)
        val public = "A".repeat(43)
        pcs.put(PcEntry("AAAA-BBBB-CCCC-DDDD", public, "https://relay-one.test", "Studio", 1_700_000_000_000))
        pcs.put(PcEntry("EEEE-FFFF-GGGG-HHHH", public, "https://relay-two.test:8443", "Laptop", 1_710_000_000_000))
        pcs.rename("AAAA-BBBB-CCCC-DDDD", "Studio PC")
        pcs.touch("EEEE-FFFF-GGGG-HHHH", 1_720_000_000_000, "session_pc_key_changed")

        Prefs(context).apply {
            codec = Prefs.CODEC_H264
            directTouch = true
            pointerSpeed = 1
            tapToClick = false
            gameMode = true
            setDirectTouchFor("AAAA-BBBB-CCCC-DDDD", false)
            setGameModeFor("AAAA-BBBB-CCCC-DDDD", false)
            stayConnected = false
            keyboardLock = false
            followWindow = true
            startFullscreen = false
            keepScreenOn = false
            autoCopyRemoteClipboard = false
            setDefaultMonitor("monitor-2", "Left screen")
        }

        // apply() writes later; commit() on the same preferences waits for what is still on its way.
        val stored = JSONObject()
        for (name in listOf("pcs", "bubbleplay")) {
            val prefs = context.getSharedPreferences(name, Context.MODE_PRIVATE)
            check(prefs.edit().commit())
            stored.put(name, JSONObject(prefs.all as Map<*, *>))
        }
        File(context.filesDir, "update-expected.json").writeText(
            JSONObject().put("id", fresh.file.id).put("prefs", stored).toString(),
        )
    }
}
