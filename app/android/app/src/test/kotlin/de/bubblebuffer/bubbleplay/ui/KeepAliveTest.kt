package de.bubblebuffer.bubbleplay.ui

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Background survival: the service state the stream screen relies on. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = android.app.Application::class)
class KeepAliveTest {
    private class Recorder : KeepAlive.Owner {
        var disconnects = 0
        var ended = 0
        override fun onKeepAliveDisconnect() { disconnects++ }
        override fun onKeepAliveEnded() { ended++ }
    }

    private val owner = Recorder().also { KeepAlive.owner = it }

    @After fun tearDown() {
        while (KeepAlive.starting) KeepAlive.started()
        KeepAlive.stopped()
        KeepAlive.owner = null
    }

    @Test fun activeFromRequestUntilStopped() {
        KeepAlive.requested()
        assertTrue(KeepAlive.active)
        KeepAlive.started()
        assertTrue(KeepAlive.active)
        KeepAlive.stopped()
        assertFalse(KeepAlive.active)
        assertEquals("a requested stop is not an end", 0, owner.ended)
    }

    /** Android ends the app when the service is stopped between startForegroundService and startForeground. */
    @Test fun aSessionThatClosesAtOnceLetsTheServiceReachTheForegroundFirst() {
        val app = RuntimeEnvironment.getApplication()
        SessionService.start(app, "relay.example")
        SessionService.stop(app)
        assertNull("not stopped before it arrived", shadowOf(app).nextStoppedService)
        val service = Robolectric.buildService(SessionService::class.java, shadowOf(app).nextStartedService)
            .create().startCommand(0, 1).get()
        assertNotEquals("it was in front", 0, shadowOf(service).lastForegroundNotificationId)
        assertTrue(shadowOf(service).isForegroundStopped)
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertFalse(KeepAlive.active)
        SessionService.start(app, "relay.example")
        KeepAlive.started()
        SessionService.stop(app)
        assertNotNull("a running one is stopped", shadowOf(app).nextStoppedService)
    }

    @Test fun refusalOrTimeoutTellsTheOwnerOnce() {
        KeepAlive.requested()
        KeepAlive.ended()
        KeepAlive.ended()
        assertFalse(KeepAlive.active)
        assertEquals(1, owner.ended)
    }

    @Test fun anEndAfterAStopIsIgnored() {
        KeepAlive.requested()
        KeepAlive.stopped()
        KeepAlive.ended()
        assertEquals(0, owner.ended)
    }

    @Test fun disconnectFromTheNotification() {
        KeepAlive.requested()
        KeepAlive.disconnectRequested()
        assertFalse(KeepAlive.active)
        assertEquals(1, owner.disconnects)
        assertEquals(0, owner.ended)
    }
}
