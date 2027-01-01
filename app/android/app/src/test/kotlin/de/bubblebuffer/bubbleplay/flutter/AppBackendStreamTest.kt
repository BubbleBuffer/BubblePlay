package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.auth.PairLink
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.net.ApprovalState
import de.bubblebuffer.bubbleplay.net.PairingListener
import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.net.SessionProblem
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.pcs.PcListStore
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId

/** Session actions of the app contract against a fake session boundary (no network, no Android). */
class AppBackendStreamTest {
    private class FakeHost : StreamHost {
        val log = ArrayList<String>()
        var events: StreamEvents? = null
        var stats: StreamStats? = null
        var gamePc = ""
        override fun open(pc: PcEntry, key: DeviceKey, label: String, events: StreamEvents) {
            log += "open ${pc.id} $label"
            this.events = events
        }

        override fun close() {
            log += "close"
        }

        override fun requestMonitor(selector: String) {
            log += "monitor $selector"
        }

        override fun gameMode(pcId: String) = gamePc == pcId

        override fun setGameMode(game: Boolean) {
            log += "game $game"
        }

        override fun setSoundMuted(muted: Boolean) {
            log += "muted $muted"
        }

        override fun stats() = stats
    }

    private class Holder : AppBackend.UnlockedHolder {
        var key: DeviceKey? = null
        override fun get() = key
        override fun set(key: DeviceKey) {
            this.key = key
        }
        override fun clear() = Unit
    }

    private class MemoryKeys : KeyStorage {
        var text: String? = null
        override fun load() = text
        override fun save(text: String) {
            this.text = text
        }
        override fun remove() = Unit
    }

    private val noPairing = object : PairingRunner {
        override fun start(key: DeviceKey, link: PairLink, name: String, listener: PairingListener): () -> Unit = {}
    }
    private val pcsText = arrayOf<String?>(null)
    private val pcs = PcListStore(object : PcListStore.Backing {
        override fun read() = pcsText[0]
        override fun write(text: String) {
            pcsText[0] = text
        }
    })
    private val host = FakeHost()
    private var notified = 0
    private val pcId = "77VH-7M56-8GJK-Y12J"
    private val secure = SecurePrompt({ it() }, {}, {})
    private val backend = AppBackend(
        MemoryKeys(), pcs, noPairing, "Test phone", "App storage", { 1_000_000_000_000L }, ZoneId.of("UTC"), Holder(), host, secure,
    ).also { it.setNotifier { notified++ } }

    private fun connect(): StreamEvents {
        pcs.put(PcEntry(pcId, "k", "https://relay.example", "Studio", 0))
        backend.act("\"CreateKey\"")
        backend.act("\"CancelFlow\"")
        backend.act("""{"Connect":{"pc_id":"$pcId"}}""")
        return host.events!!
    }

    private fun session() = JSONObject(backend.snapshot()).getJSONObject("session")

    private fun noSession() = JSONObject(backend.snapshot()).isNull("session")

    private fun flow() = JSONObject(backend.snapshot()).optJSONObject("flow")

    private fun linkedStage() = session().getJSONObject("link").getJSONObject("Connecting").getString("stage")

    private data class FailureCase(
        val problem: String,
        val live: Boolean = false,
        val kind: String,
        val error: String? = null,
        val outcome: String? = null,
    )

    private fun monitors(vararg picked: Boolean) =
        picked.mapIndexed { i, p -> Session.Monitor("DISPLAY${i + 1}", "Display ${i + 1}", 1920, 1080, p) }

    @Test
    fun connectOpensTheSessionWithTheDeviceLabelAndDisconnectClosesIt() {
        connect()
        assertEquals(listOf("close", "open $pcId Test phone"), host.log)
        assertEquals("Studio", session().getString("pc_name"))
        backend.act("\"Disconnect\"")
        assertEquals("close", host.log.last())
        assertTrue(noSession())
    }

    @Test
    fun theAdminPromptNoticeGoesWhenThePromptCloses() {
        connect()
        secure.show(SecureDesktop("uac", emptySet()))
        assertEquals("Uac", session().getJSONObject("secure").getString("kind"))
        assertEquals("SecureDesktop", session().getString("notice"))
        secure.show(null)
        assertTrue(session().isNull("secure"))
        assertTrue(session().isNull("notice"))
    }

    @Test
    fun aSessionStartsInTheModeThePcHadLast() {
        connect()
        assertEquals("Work", session().getString("mode"))
        host.gamePc = pcId
        connect()
        assertEquals("Game", session().getString("mode"))
    }

    @Test
    fun backgroundGraceExpiryDisconnectsLikeDisconnectAndTheNextConnectIsNormal() {
        val events = connect()
        events.onBackgroundExpired()
        assertEquals("close", host.log.last())
        assertTrue(noSession())
        val ended = flow()!!.getJSONObject("Failed").getJSONObject("error").getJSONObject("Ended")
        assertEquals("Disconnected after 5 minutes in the background.", ended.getString("message"))
        host.log.clear()
        backend.act("""{"Connect":{"pc_id":"$pcId"}}""")
        assertEquals(listOf("close", "open $pcId Test phone"), host.log)
        assertFalse(noSession())
        assertEquals(null, flow())
        // The expired session's late events do nothing to the new one.
        events.onBackgroundExpired()
        assertFalse(noSession())
    }

    private fun approval() = JSONObject(backend.snapshot()).getJSONObject("flow").getJSONObject("Approval")

    @Test
    fun whileThePcAsksItsOwnerTheApprovalFlowShowsInsteadOfTheSessionAndAllowBringsTheSessionBack() {
        val events = connect()
        events.onApproval(ApprovalState.Waiting(30))
        assertTrue(noSession())
        assertEquals("Waiting", approval().getString("outcome"))
        assertEquals(pcId, approval().getString("pc_id"))
        // The held session still takes the stream's events.
        events.onSoundCapability(true)
        events.onApproval(ApprovalState.Allowed("tok"))
        assertTrue(JSONObject(backend.snapshot()).isNull("flow"))
        assertTrue(session().getBoolean("audio_controls_available"))
    }

    @Test
    fun cancelOrDisconnectWhileWaitingClosesTheSessionSoThePcHearsBye() {
        for (action in listOf("CancelFlow", "Disconnect")) { // Disconnect: files came from the share sheet
            val events = connect()
            events.onApproval(ApprovalState.Waiting(30))
            assertTrue(backend.hasSession)
            backend.act("\"$action\"")
            assertEquals("close", host.log.last())
            assertFalse(backend.hasSession)
            assertTrue(JSONObject(backend.snapshot()).isNull("flow"))
            // A late answer of the cancelled attempt changes nothing.
            events.onApproval(ApprovalState.Allowed("tok"))
            assertTrue(noSession())
        }
    }

    @Test
    fun anOwnerAnswerOfNoOrNoAnswerShowsItsOutcomeAndEndsTheSession() {
        for ((state, outcome) in listOf(ApprovalState.Denied(15) to "Denied", ApprovalState.TimedOut(15) to "TimedOut")) {
            val events = connect()
            events.onApproval(ApprovalState.Waiting(30))
            events.onApproval(state)
            assertTrue(noSession())
            assertEquals("close", host.log.last())
            val shown = approval().get("outcome")
            if (outcome == "Denied") assertEquals("Pc", (shown as JSONObject).getJSONObject("Denied").getString("by"))
            else assertEquals(outcome, shown)
            backend.act("\"CancelFlow\"")
            assertTrue(JSONObject(backend.snapshot()).isNull("flow"))
        }
    }

    @Test
    fun modeAndAudioGoToTheSession() {
        connect()
        host.log.clear()
        backend.act("""{"SetMode":"Game"}""")
        backend.act("""{"SetAudio":false}""")
        assertEquals(listOf("game true", "muted true"), host.log)
        assertEquals("Game", session().getString("mode"))
        assertFalse(session().getBoolean("audio"))
    }

    @Test
    fun monitorListShowsInTheSnapshotAndAPickAsksTheHost() {
        val events = connect()
        events.onMonitors(monitors(true, false), null)
        val s = session()
        assertEquals(2, s.getJSONArray("monitors").length())
        assertEquals("DISPLAY2", s.getJSONArray("monitors").getJSONObject(1).getString("selector"))
        assertEquals(1920, s.getJSONArray("monitors").getJSONObject(1).getInt("x"))
        assertEquals(0, s.getInt("monitor"))

        backend.act("""{"SetMonitor":1}""")
        assertEquals("monitor DISPLAY2", host.log.last())
        assertTrue(session().getBoolean("monitor_pending"))
        assertEquals(1, session().getInt("monitor"))

        // A stale list that still shows the old screen keeps the pick pending.
        events.onMonitors(monitors(true, false), null)
        assertTrue(session().getBoolean("monitor_pending"))
        events.onMonitors(monitors(false, true), null)
        assertFalse(session().getBoolean("monitor_pending"))
        assertEquals(1, session().getInt("monitor"))
    }

    @Test
    fun monitorPickOutsideTheListIsIgnored() {
        val events = connect()
        events.onMonitors(monitors(true), null)
        backend.act("""{"SetMonitor":3}""")
        assertFalse(host.log.any { it.startsWith("monitor") })
    }

    @Test
    fun monitorErrorShowsAndClearsThePending() {
        val events = connect()
        events.onMonitors(monitors(true, false), null)
        backend.act("""{"SetMonitor":1}""")
        events.onMonitors(emptyList(), "The PC could not switch displays.")
        assertEquals("The PC could not switch displays.", session().getString("monitor_error"))
        assertFalse(session().getBoolean("monitor_pending"))
    }

    @Test
    fun aFirstConnectShowsItsStagesAndReconnectsOnlyAfterAPicture() {
        val events = connect()
        assertEquals("Relay", linkedStage())
        events.onStatus(Session.Status(Session.State.CONNECTING, "Waiting for the PC…", stage = Session.Stage.PC))
        assertEquals("Pc", linkedStage())
        events.onStatus(Session.Status(Session.State.CONNECTING, "Starting stream…", stage = Session.Stage.VIDEO))
        assertEquals("Video", linkedStage())
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        assertEquals("Live", session().getString("link"))
        events.onStatus(Session.Status(Session.State.CONNECTING, "Connecting…", stage = Session.Stage.PC))
        val link = session().getJSONObject("link").getJSONObject("Reconnecting")
        assertEquals(1, link.getInt("attempt"))
        events.onStatus(Session.Status(Session.State.RECONNECTING, "Reconnecting"))
        assertEquals(2, session().getJSONObject("link").getJSONObject("Reconnecting").getInt("attempt"))
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        assertEquals("Live", session().getString("link"))
    }

    @Test
    fun terminalProblemsBecomeTheirFlows() {
        val cases = listOf(
            FailureCase(SessionProblem.RELAY_REFUSED.resource, kind = "Refused"),
            FailureCase(SessionProblem.DEVICE_REMOVED.resource, kind = "Refused"),
            FailureCase(SessionProblem.PC_KEY_CHANGED.resource, kind = "Failed", error = "PcKeyChanged"),
            FailureCase(SessionProblem.AUTH_TIMEOUT.resource, kind = "Failed", error = "PcOffline"),
            FailureCase(SessionProblem.APPROVAL_DENIED.resource, kind = "Approval", outcome = "Denied"),
            FailureCase(SessionProblem.APPROVAL_TIMEOUT.resource, kind = "Approval", outcome = "TimedOut"),
            FailureCase(SessionProblem.CONTROL_FAILED.resource, kind = "Failed", error = "Other"),
            FailureCase(SessionProblem.CONTROL_FAILED.resource, live = true, kind = "Failed", error = "Ended"),
        )
        for (case in cases) {
            val events = connect()
            if (case.live) events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
            events.onStatus(Session.Status(Session.State.ERROR, "Why it ended", problem = case.problem))
            assertTrue(noSession())
            val shown = flow() ?: error("no flow for ${case.problem}")
            assertTrue("${case.problem} -> ${case.kind}", shown.has(case.kind))
            when (case.kind) {
                "Refused" -> assertEquals(pcId, shown.getJSONObject("Refused").getString("pc_id"))
                "Failed" -> {
                    val failed = shown.getJSONObject("Failed")
                    assertEquals(pcId, failed.getString("pc_id"))
                    val step = failed.getJSONArray("steps").getJSONObject(0)
                    assertEquals("Connect", step.getString("label"))
                    assertEquals("Why it ended", step.getString("detail"))
                    assertEquals("Failed", step.getString("status"))
                    if (case.error == "Other" || case.error == "Ended") {
                        val typed = failed.get("error") as JSONObject
                        assertEquals("Why it ended", typed.getJSONObject(case.error!!).getString("message"))
                    } else {
                        assertEquals(case.error, failed.get("error"))
                    }
                }
                "Approval" -> {
                    val approval = shown.getJSONObject("Approval")
                    assertEquals(pcId, approval.getString("pc_id"))
                    if (case.outcome == "Denied") {
                        val denied = approval.get("outcome") as JSONObject
                        assertEquals("Pc", denied.getJSONObject("Denied").getString("by"))
                    } else {
                        assertEquals(case.outcome, approval.get("outcome"))
                    }
                }
            }
        }
    }

    @Test
    fun retryReconnectsFromAFailedFlowAndFromAReconnectingSession() {
        val failed = connect()
        failed.onStatus(Session.Status(Session.State.ERROR, "No", problem = SessionProblem.RELAY_REFUSED.resource))
        host.log.clear()
        backend.act("\"Retry\"")
        assertEquals(listOf("close", "open $pcId Test phone"), host.log)
        assertEquals(null, flow())
        assertFalse(noSession())

        val reconnecting = host.events!!
        reconnecting.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        reconnecting.onStatus(Session.Status(Session.State.RECONNECTING, "Reconnecting"))
        host.log.clear()
        backend.act("\"Retry\"")
        assertEquals(listOf("close", "open $pcId Test phone"), host.log)
        assertFalse(noSession())
    }

    @Test
    fun theAdminNoticeComesAndGoes() {
        val events = connect()
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        events.onStatus(
            Session.Status(
                Session.State.CONNECTED, "This window needs Admin mode",
                inputWarning = true, warningReason = "admin-required",
            ),
        )
        assertEquals("AdminRequired", session().getString("notice"))
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        assertTrue(session().isNull("notice"))
        events.onStatus(
            Session.Status(
                Session.State.CONNECTED, "Admin mode helper isn’t responding",
                inputWarning = true, warningReason = "admin-unavailable",
            ),
        )
        assertEquals("AdminUnavailable", session().getString("notice"))
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        assertTrue(session().isNull("notice"))
    }

    @Test
    fun anUnavailableDesktopKeepsTheSessionUntilThePictureIsBack() {
        val events = connect()
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        events.onStatus(Session.Status(Session.State.ERROR, "Desktop unavailable", recovers = true))
        assertTrue(session().getJSONObject("link").has("Reconnecting"))
        assertEquals("open $pcId Test phone", host.log.last())
        events.onStatus(Session.Status(Session.State.CONNECTED, "Connected"))
        assertEquals("Live", session().getString("link"))
    }

    @Test
    fun terminalErrorEndsTheSessionAndStoresTheProblemOnThePc() {
        val events = connect()
        events.onPcState(5L, "problem_offline")
        events.onStatus(Session.Status(Session.State.ERROR, "PC offline", problem = "problem_offline"))
        assertTrue(noSession())
        assertEquals("close", host.log.last())
        assertEquals("problem_offline", pcs.get(pcId)!!.problem)
    }

    @Test
    fun soundControlsShowOnceThePcOffersThem() {
        val events = connect()
        events.onSoundCapability(true)
        assertTrue(session().getBoolean("audio_controls_available"))
    }

    @Test
    fun statsComeFromTheSessionAndNotifyOnlyWhenTheyChange() {
        connect()
        host.stats = StreamStats(1920, 1080, 59.5, 12_000.0, 18, "HEVC", 3, sealed = true)
        val before = notified
        backend.refreshStats()
        assertEquals(before + 1, notified)
        backend.refreshStats()
        assertEquals(before + 1, notified)
        val s = session()
        val stats = s.getJSONObject("stats")
        assertEquals("1920x1080", stats.getString("resolution"))
        assertEquals(59.5, stats.getDouble("fps"), 0.01)
        assertEquals(12.0, stats.getDouble("bitrate_mbps"), 0.01)
        assertEquals(18, stats.getInt("rtt_ms"))
        assertEquals(18, s.getInt("rtt_ms"))
        assertEquals(3, stats.getInt("dropped"))
        assertEquals("HEVC", stats.getString("codec"))
        assertEquals("End to end", stats.getString("encryption"))
    }

    @Test
    fun eventsOfAnEndedSessionAreIgnored() {
        val old = connect()
        backend.act("\"Disconnect\"")
        val before = notified
        old.onMonitors(monitors(true), null)
        old.onStatus(Session.Status(Session.State.RECONNECTING, "x"))
        assertEquals(before, notified)
        assertTrue(noSession())
    }

    @Test
    fun aSecondConnectClosesTheFirstAndOldEventsDoNotLeakIn() {
        val first = connect()
        backend.act("""{"Connect":{"pc_id":"$pcId"}}""")
        assertEquals(listOf("close", "open", "close", "open"), host.log.map { it.split(" ")[0] })
        first.onMonitors(monitors(true, true), null)
        assertEquals(0, session().getJSONArray("monitors").length())
    }
}
