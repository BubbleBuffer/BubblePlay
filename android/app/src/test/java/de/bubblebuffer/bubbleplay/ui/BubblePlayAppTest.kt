package de.bubblebuffer.bubbleplay.ui

import android.app.Activity
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.keys.UnlockedKey
import org.junit.After
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** How long the unlocked device key lives, through the application class the manifest names. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class BubblePlayAppTest {
    @After fun tearDown() = UnlockedKey.clear()

    @Test
    fun theKeyIsLockedWhenTheLastScreenFinishesAndNotBefore() {
        UnlockedKey.set(DeviceKey.fromSeed(ByteArray(32) { it.toByte() }))
        val list = Robolectric.buildActivity(MainActivity::class.java).setup()
        list.recreate()
        assertNotNull("a rotation keeps the key", UnlockedKey.get())

        val second = Robolectric.buildActivity(Activity::class.java).setup()
        @Suppress("DEPRECATION")
        list.get().onBackPressed()
        list.pause().stop().destroy()
        assertNotNull("another screen is still open", UnlockedKey.get())

        second.get().finish()
        second.pause().stop().destroy()
        assertNull("the app is closed", UnlockedKey.get())
    }
}
