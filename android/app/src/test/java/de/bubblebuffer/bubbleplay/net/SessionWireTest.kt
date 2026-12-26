package de.bubblebuffer.bubbleplay.net

import de.bubblebuffer.bubbleplay.Fixtures
import de.bubblebuffer.bubbleplay.auth.ControlKeys
import de.bubblebuffer.bubbleplay.auth.CtlChannel
import de.bubblebuffer.bubbleplay.auth.Handshake
import de.bubblebuffer.bubbleplay.auth.ViewerAuth
import de.bubblebuffer.bubbleplay.auth.authHostText
import de.bubblebuffer.bubbleplay.auth.b64
import de.bubblebuffer.bubbleplay.auth.contract
import de.bubblebuffer.bubbleplay.auth.fixtureRandom
import de.bubblebuffer.bubbleplay.auth.handshakeVectors
import de.bubblebuffer.bubbleplay.auth.hex
import de.bubblebuffer.bubbleplay.auth.normalMode
import de.bubblebuffer.bubbleplay.auth.pcId
import de.bubblebuffer.bubbleplay.auth.pcKey
import de.bubblebuffer.bubbleplay.auth.pcPublic
import de.bubblebuffer.bubbleplay.auth.viewerKey
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.security.MessageDigest

class SessionWireTest {
    /** Fixture keys/nonces, with the relay's opaque hex epoch and a freshly signed transcript. */
    internal class Script(val epoch: String = "f".repeat(32), resume: String? = null, announceMediaAead: Boolean = false, announceFileAead: Boolean = false) {
        val sent = mutableListOf<String>()
        var rejectType: String? = null
        val viewer = viewerKey()
        val origin = handshakeVectors.getString("relayOrigin")
        val wire = SessionWire(viewer, origin, pcId(), pcPublic(), "Phone\n\t\u0000" + "x".repeat(90), ViewerApp.FLUTTER,
            send = { text ->
                val accepted = JSONObject(text).getString("type") != rejectType
                if (accepted) sent.add(text)
                accepted
            }, random = fixtureRandom(), resume = resume, announceMediaAead = announceMediaAead, announceFileAead = announceFileAead)
        private val transcript = Handshake.start(viewer, origin, epoch, normalMode(), fixtureRandom()).transcriptFor(
            pcId(), pcPublic(), b64(handshakeVectors.getJSONObject("pc").getString("nonce")),
            b64(handshakeVectors.getJSONObject("pc").getString("ephemeral")),
        )
        private val hash = MessageDigest.getInstance("SHA-256").digest(transcript)
        val pcChannel: CtlChannel = ControlKeys.derive(hex(handshakeVectors.getString("sharedSecretHex")), hash)
            .let { keys -> keys.pcChannel().also { keys.wipe() } }
        val authHost: String = JSONObject(authHostText()).put("signature", pcKey().use {
            b64(it.sign(Handshake.pcSignedBytes(hash)))
        }).toString()

        fun challenge() {
            assertTrue(wire.start())
            val vector = Fixtures.objects(contract.getJSONObject("relayProof").getJSONArray("vectors"))
                .first { it.getString("name") == "viewer" }
            wire.receive(JSONObject().put("type", "register-challenge").put("nonce", vector.getString("nonce")).toString())
        }

        fun helloOk() = JSONObject().put("type", "hello-ok").put("pc", pcId()).put("mediaEpoch", epoch)
            .put("ticket", b64(ByteArray(32) { 5 })).put("iceServers", JSONArray())

        fun admit() {
            challenge()
            val event = wire.receive(helloOk().toString())
            assertTrue(event is SessionWire.Event.Admitted)
            assertEquals(epoch, (event as SessionWire.Event.Admitted).hello.mediaEpoch)
        }

        fun authenticate() {
            admit()
            assertEquals(SessionWire.Event.Authenticated, wire.receive(authHost))
        }

        fun pcCaps(caps: List<String> = listOf("control-aead-v1")): String =
            pcChannel.seal("caps", """{"type":"caps","caps":[${caps.joinToString(",") { "\"$it\"" }}]}""".toByteArray())
    }

    @Test
    fun signedHelloChallengeProofPrecedeThePinnedHandshakeAndFirstCaps() {
        val s = Script()
        s.admit()
        val hello = JSONObject(s.sent[0])
        assertEquals("viewer", hello.getString("role"))
        assertEquals(s.viewer.id, hello.getString("id"))
        val proof = JSONObject(s.sent[1])
        val vector = Fixtures.objects(contract.getJSONObject("relayProof").getJSONArray("vectors"))
            .first { it.getString("name") == "viewer" }
        assertEquals("register-proof", proof.getString("type"))
        assertEquals(vector.getString("signature"), proof.getString("signature"))
        assertEquals("auth-hello", JSONObject(s.sent[2]).getString("type"))
        assertFalse(s.wire.sendJson("""{"type":"media-control","action":"start"}"""))
        assertFalse(s.wire.sendJson("""{"type":"ping"}"""))
        assertFalse(s.wire.sendInput(byteArrayOf(1)))
        assertEquals(3, s.sent.size)

        assertEquals(SessionWire.Event.Authenticated, s.wire.receive(s.authHost))
        assertEquals("auth-finish", JSONObject(s.sent[3]).getString("type"))
        assertEquals(0, JSONObject(s.sent[4]).getInt("seq"))
        val first = s.pcChannel.open(s.sent[4])
        assertEquals("caps", first.kind)
        val caps = JSONObject(first.text())
        assertEquals("control-aead-v1", caps.getJSONArray("caps").getString(0))
        assertEquals(64, caps.getString("name").length)
        assertEquals("android-flutter", caps.getString("client"))
        assertFalse(caps.getString("name").any { Character.isISOControl(it) })
    }

    @Test
    fun allApplicationSendersUseCtlAndBinaryInputKeepsItsExactBytes() {
        val s = Script().apply { authenticate() }
        s.pcChannel.open(s.sent.last()) // viewer caps, seq 0
        s.wire.receive(s.pcCaps()) // a PC that asks nobody lets the viewer in with its caps
        val types = listOf("media-control", "first-frame", "clipboard", "secure-action", "file-control", "stats", "caps")
        for (type in types) {
            val message = JSONObject().put("type", type).put("marker", type).toString()
            assertTrue(s.wire.sendJson(message))
            val frame = JSONObject(s.sent.last())
            assertEquals("ctl", frame.getString("type"))
            val opened = s.pcChannel.open(frame.toString())
            assertEquals(type, opened.kind)
            assertEquals(message, opened.text())
        }
        val input = byteArrayOf(1, 0, 0xff.toByte(), 13, 10)
        assertTrue(s.wire.sendInput(input))
        val opened = s.pcChannel.open(s.sent.last())
        assertEquals("input", opened.kind)
        assertArrayEquals(input, opened.plaintext)
        assertTrue(s.wire.sendJson("""{"type":"ping"}"""))
        assertEquals("ping", JSONObject(s.sent.last()).getString("type"))
    }

    @Test
    fun plaintextEndpointMessagesAreDroppedAndCtlCursorIsDecodedOnlyAfterPcCaps() {
        val s = Script().apply { authenticate() }
        val endpoints = listOf("host-capabilities", "input-capabilities", "desktop-state", "clipboard", "monitor-list", "first-frame", "cursor", "caps")
        for (type in endpoints) assertEquals(SessionWire.Event.Ignored, s.wire.receive("""{"type":"$type"}"""))
        assertTrue(s.wire.receive(s.pcCaps()) is SessionWire.Event.Endpoint)
        val clipboard = """{"type":"clipboard","text":"test"}"""
        assertEquals(SessionWire.Event.Endpoint(clipboard), s.wire.receive(s.pcChannel.seal("clipboard", clipboard.toByteArray())))
        val bytes = byteArrayOf(0x80.toByte(), 0, 1, 0, 2, 0, 0, 0)
        val cursor = s.wire.receive(s.pcChannel.seal("cursor", bytes)) as SessionWire.Event.Cursor
        assertArrayEquals(bytes, cursor.bytes)
        for (type in listOf("ping", "pong", "peer-left", "peer-joined", "error", "pair-closed")) {
            assertTrue(s.wire.receive("""{"type":"$type"}""") is SessionWire.Event.Relay)
        }
    }

    private fun Script.pcSends(kind: String, json: String) = wire.receive(pcChannel.seal(kind, json.toByteArray()))

    /** A PC that asks its owner: its caps offer approval-v1 and the connection waits. */
    private fun Script.heldByThePc() {
        authenticate()
        pcChannel.open(sent.last()) // viewer caps
        assertTrue(wire.receive(pcChannel.seal("caps", """{"type":"caps","caps":["control-aead-v1","approval-v1"]}""".toByteArray())) is SessionWire.Event.Endpoint)
    }

    @Test
    fun nothingButCapsPingAndByeLeavesBeforeTheOwnerAllows() {
        val s = Script().apply { heldByThePc() }
        val before = s.sent.size
        for (type in listOf("media-control", "first-frame", "clipboard", "secure-action", "file-control", "stats", "offer", "ice")) {
            assertFalse(type, s.wire.sendJson("""{"type":"$type"}"""))
        }
        assertFalse(s.wire.sendInput(byteArrayOf(1)))
        assertEquals(before, s.sent.size)
        // Waiting changes nothing.
        assertEquals(SessionWire.Event.Approval(ApprovalState.Waiting(30)), s.pcSends("approval", """{"type":"approval","state":"waiting","seconds":30}"""))
        assertFalse(s.wire.sendJson("""{"type":"media-control"}"""))
        assertFalse(s.wire.approvalOpen)
        assertTrue(s.wire.sendJson("""{"type":"ping"}"""))
        assertTrue(s.wire.bye())
        assertEquals("bye", s.pcChannel.open(s.sent.last()).kind)

        assertEquals(SessionWire.Event.Approval(ApprovalState.Allowed("tok")), s.pcSends("approval", """{"type":"approval","state":"allowed","resume":"tok"}"""))
        assertTrue(s.wire.approvalOpen)
        assertTrue(s.wire.sendJson("""{"type":"media-control"}"""))
        assertTrue(s.wire.sendInput(byteArrayOf(1)))
    }

    @Test
    fun anOwnerAnswerOfNoOrNoAnswerEndsInItsOwnStateAndStaysClosed() {
        val denied = Script().apply { heldByThePc() }
        assertEquals(SessionWire.Event.Approval(ApprovalState.Denied(15)),
            denied.pcSends("approval", """{"type":"approval","state":"denied","retryInSecs":15}"""))
        val late = Script().apply { heldByThePc() }
        assertEquals(SessionWire.Event.Approval(ApprovalState.TimedOut(15)),
            late.pcSends("approval", """{"type":"approval","state":"timeout","retryInSecs":15}"""))
        for (s in listOf(denied, late)) {
            assertFalse(s.wire.approvalOpen)
            assertFalse(s.wire.sendJson("""{"type":"media-control"}"""))
            // A stray allowed after the end does not open it.
            assertEquals(SessionWire.Event.Ignored, s.pcSends("approval", """{"type":"approval","state":"allowed"}"""))
            assertFalse(s.wire.approvalOpen)
        }
    }

    @Test
    fun theResumeTokenRidesTheNextConnectionsFirstCapsUntilTheUserCancelsOrTheOwnerRefuses() {
        val memory = ApprovalMemory()
        memory.onApproval(ApprovalState.Waiting(30))
        assertNull(memory.token)
        memory.onApproval(ApprovalState.Allowed("tok-1"))
        val reconnect = Script(resume = memory.token).apply { authenticate() }
        val caps = JSONObject(reconnect.pcChannel.open(reconnect.sent.last()).text())
        assertEquals("tok-1", caps.getString("resume"))
        assertTrue(caps.getJSONArray("caps").toString().contains("approval-v1"))
        // The host rotates it on an accepted resume.
        memory.onApproval(ApprovalState.Allowed("tok-2"))
        assertEquals("tok-2", memory.token)

        // Cancel (the user leaves): the PC hears bye, and the next first caps carries no token.
        val live = Script().apply { heldByThePc() }
        memory.cancel(live.wire)
        assertEquals("bye", live.pcChannel.open(live.sent.last()).kind)
        assertNull(memory.token)
        val fresh = Script(resume = memory.token).apply { authenticate() }
        assertFalse(JSONObject(fresh.pcChannel.open(fresh.sent.last()).text()).has("resume"))

        for (refusal in listOf(ApprovalState.Denied(15), ApprovalState.TimedOut(15))) {
            memory.onApproval(ApprovalState.Allowed("tok-3"))
            memory.onApproval(refusal)
            assertNull(memory.token)
        }
    }

    @Test
    fun ctlOfThePreviousSessionBeforeAuthHostIsDroppedAndTheHandshakeCompletes() {
        val s = Script().apply { admit() }
        assertEquals(SessionWire.Event.Ignored, s.wire.receive("""{"type":"ctl","kind":"cursor","seq":7,"data":"AA"}"""))
        assertEquals(SessionWire.Event.Authenticated, s.wire.receive(s.authHost))
    }

    @Test
    fun replayGapAndBadTagEndTheControlSession() {
        for (failure in listOf("replay", "gap", "tag")) {
            val s = Script().apply { authenticate() }
            val caps = s.pcCaps()
            val frame = when (failure) {
                "replay" -> { s.wire.receive(caps); caps }
                "gap" -> JSONObject(caps).put("seq", 1).toString()
                else -> JSONObject(caps).apply {
                    val data = b64(getString("data"))
                    data[0] = (data[0].toInt() xor 1).toByte()
                    put("data", b64(data))
                }.toString()
            }
            val result = s.wire.receive(frame) as SessionWire.Event.Failed
            assertEquals(SessionProblem.CONTROL_FAILED, result.problem)
            assertFalse(s.wire.sendInput(byteArrayOf(1)))
            assertFalse(s.wire.sendJson("""{"type":"media-control"}"""))
            assertEquals(SessionWire.Event.Ignored, s.wire.receive(caps))
        }
    }

    @Test
    fun missingMandatoryCapsShowThePcRefusalEvenAsTheFirstControlMessage() {
        for (code in listOf("cap-missing", "dtls-bind-required")) {
            val s = Script().apply { authenticate() }
            val refusal = JSONObject().put("type", "error").put("code", code).put("message", "Required feature missing")
            val result = s.wire.receive(s.pcChannel.seal("error", refusal.toString().toByteArray())) as SessionWire.Event.Failed
            assertEquals(SessionProblem.CAP_REFUSED, result.problem)
            assertEquals("Required feature missing", result.detail)
        }
    }

    @Test
    fun policyClosesStopAndOrdinaryDropsReconnect() {
        assertEquals(SessionProblem.RELAY_REFUSED, SessionProblem.closed(1008, admitted = false))
        assertEquals(SessionProblem.DEVICE_REMOVED, SessionProblem.closed(1008, admitted = true))
        for (code in listOf(null, 1000, 1001, 1006, 1011, 401, 403)) {
            assertNull(SessionProblem.closed(code, admitted = false))
            assertNull(SessionProblem.closed(code, admitted = true))
        }
    }

    @Test
    fun keyChangeAndAuthenticationTimeoutAreTerminalAndNeverSendApplicationControl() {
        val changed = Script().apply { admit() }
        val otherPc = JSONObject(changed.authHost).put("id", changed.viewer.id).put("public", b64(changed.viewer.publicKey))
        val result = changed.wire.receive(otherPc.toString()) as SessionWire.Event.Failed
        assertEquals(SessionProblem.PC_KEY_CHANGED, result.problem)
        assertFalse(changed.wire.sendJson("""{"type":"media-control"}"""))
        assertEquals(3, changed.sent.size)

        val timeout = Script().apply { admit() }
        assertEquals(10_000L, ViewerAuth.AUTH_HOST_TIMEOUT_MS)
        assertEquals(SessionProblem.AUTH_TIMEOUT, (timeout.wire.authHostTimedOut() as SessionWire.Event.Failed).problem)
        assertEquals(SessionWire.Event.Ignored, timeout.wire.receive(timeout.authHost))
        val ready = Script().apply { authenticate() }
        assertEquals(SessionWire.Event.Ignored, ready.wire.authHostTimedOut())
    }

    @Test
    fun failedTransportSendCannotPublishAuthenticationOrCaps() {
        for (type in listOf("register-proof", "auth-hello", "auth-finish", "ctl")) {
            val s = Script()
            if (type == "register-proof") {
                s.wire.start()
                s.rejectType = type
                assertEquals(SessionWire.Event.Disconnected,
                    s.wire.receive("""{"type":"register-challenge","nonce":"${b64(ByteArray(32))}"}"""))
            } else if (type == "auth-hello") {
                s.challenge()
                s.rejectType = type
                assertEquals(SessionWire.Event.Disconnected, s.wire.receive(s.helloOk().toString()))
            } else {
                s.admit()
                s.rejectType = type
                assertEquals(SessionWire.Event.Disconnected, s.wire.receive(s.authHost))
            }
            assertFalse(s.wire.sendInput(byteArrayOf(1)))
        }
    }

    @Test
    fun everyNewConnectionRestartsWithCapsAtSequenceZero() {
        for (epoch in listOf("a".repeat(32), "b".repeat(32))) {
            val s = Script(epoch).apply { authenticate() }
            assertEquals(0, JSONObject(s.sent.last()).getInt("seq"))
            assertEquals("caps", s.pcChannel.open(s.sent.last()).kind)
            assertTrue(s.wire.receive(s.pcCaps()) is SessionWire.Event.Endpoint)
        }
    }

    @Test
    fun admissionCannotSkipTheRelayChallengeOrBecomePairing() {
        val skipped = Script()
        skipped.wire.start()
        assertEquals(SessionProblem.AUTH_FAILED, (skipped.wire.receive(skipped.helloOk().toString()) as SessionWire.Event.Failed).problem)
        val pairing = Script().apply { challenge() }
        val hello = pairing.helloOk().apply { remove("ticket"); put("pairing", true) }
        assertEquals(SessionProblem.AUTH_FAILED, (pairing.wire.receive(hello.toString()) as SessionWire.Event.Failed).problem)
        assertFalse(pairing.wire.admitted)
    }

    @Test
    fun recycledSessionWaitsShortBacksOffAndRetriesUntilTheBudgetIsSpent() {
        var t = 1_000L
        val retry = RecycledRetry { t }
        // A first connection keeps the 10 s wait and the terminal timeout.
        assertEquals(10_000L, retry.authHostTimeoutMs())
        assertFalse(retry.canRetryTimeout())
        retry.authenticated()
        retry.lost()
        assertEquals(listOf(3_000L, 4_500L, 6_750L, 8_000L, 8_000L), List(5) { retry.authHostTimeoutMs() })
        t += 29_999
        assertTrue(retry.canRetryTimeout())
        t += 1
        assertFalse(retry.canRetryTimeout())
        // Established again: the budget and the backoff start over.
        retry.authenticated()
        retry.lost()
        assertEquals(3_000L, retry.authHostTimeoutMs())
        t += 29_000
        assertTrue(retry.canRetryTimeout())
    }

    @Test
    fun onlyTheAuthHostTimeoutIsRetryable() {
        assertTrue(RecycledRetry.retryable(SessionProblem.AUTH_TIMEOUT))
        for (problem in SessionProblem.values().filter { it != SessionProblem.AUTH_TIMEOUT }) {
            assertFalse(problem.name, RecycledRetry.retryable(problem))
        }
    }

    @Test
    fun recoveryIsReportedOnceWithTimeAndAttemptsAndNeverOnTheFirstConnection() {
        var t = 0L
        val retry = RecycledRetry { t }
        retry.connecting()
        assertNull(retry.recovered())
        retry.authenticated()
        assertNull(retry.recovered())
        t = 10_000
        retry.lost()
        t = 11_000; retry.connecting()
        t = 14_000; retry.connecting()
        t = 13_120 + 10_000; retry.authenticated()
        assertEquals(13_120L to 2, retry.recovered())
        assertNull(retry.recovered())
    }
}
