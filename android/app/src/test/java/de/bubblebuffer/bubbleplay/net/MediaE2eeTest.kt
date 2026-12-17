package de.bubblebuffer.bubbleplay.net

import de.bubblebuffer.bubbleplay.Fixtures
import de.bubblebuffer.bubbleplay.auth.E2eRoots
import de.bubblebuffer.bubbleplay.auth.authHostText
import de.bubblebuffer.bubbleplay.auth.fixtureHandshake
import de.bubblebuffer.bubbleplay.auth.hex
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The viewer's side of the sealed media socket, driven by `fixtures/relay-e2ee-contract.json`
 * (docs/architecture/relay-e2ee.md). Everything goes through public entry points: a handshake
 * derives the root keys, a session hands out a reader per media socket, and the reader answers
 * one message at a time.
 */
class MediaE2eeTest {
    private val fixture = Fixtures.json("relay-e2ee-contract.json")
    private val inputs = fixture.getJSONObject("inputs")
    private val media = fixture.getJSONObject("media")
    private val records = Fixtures.objects(media.getJSONArray("records"))

    private val open = Fixtures.hex(media.getString("openRecordHex"))
    private fun record(index: Int) = Fixtures.hex(records[index].getString("recordHex"))
    private fun plain(index: Int) = Fixtures.hex(records[index].getString("plaintextHex"))

    /** The roots the viewer's real handshake (the contract's inputs) derives. */
    private fun handshakeRoots(): E2eRoots = fixtureHandshake().onAuthHost(authHostText()).e2eRoots

    /** The viewer's e2e state of one handshake; the host listed [peerCaps] in its first caps. */
    private fun session(roots: E2eRoots = handshakeRoots(), announced: Boolean = true, peerCaps: List<String> = listOf(E2eeSession.CAP)) =
        E2eeSession(roots, announced).also { it.onPcCaps(peerCaps) }

    private fun check(read: MediaRead): E2eeCheck? = (read as? MediaRead.Refused)?.check

    /** Delivers [messages] to a new socket of [session]; the last one must refuse with [expected] and every earlier one must not. */
    private fun assertRefusedAtTheEnd(name: String, expected: E2eeCheck, messages: List<ByteArray>, session: E2eeSession = session()) {
        val reader = session.mediaReader()!!
        for (message in messages.dropLast(1)) assertNull("$name: setup", check(reader.read(message)))
        assertEquals(name, expected, check(reader.read(messages.last())))
        // The socket is closing: what still arrives must neither deliver nor count a second refusal.
        assertEquals("$name: dead", MediaRead.Skip, reader.read(record(0)))
    }

    @Test
    fun theMediaSocketOpensWhatTheContractSealsAndRefusesWhatItRefuses() {
        val tampered = record(0).also { it[it.size - 1] = (it[it.size - 1].toInt() xor 1).toByte() }
        val movedCounter = record(0).also { it[15] = 1 }
        val wrongChannel = record(1).also { it[4] = 1 }
        val badTag = Fixtures.hex(media.getString("tamperedTagOpenRecordHex"))
        val badSalt = open.copyOf().also { it[20] = (it[20].toInt() xor 1).toByte() }
        // Keys of another handshake: its open key rejects this session's open record.
        val otherRoots = E2eRoots.derive(hex(inputs.getString("sharedSecretHex")), hex(inputs.getString("otherSessionTranscriptHashHex")))
        assertArrayEquals(Fixtures.hex(fixture.getString("otherSessionVideoRootKeyHex")), otherRoots.root("video", E2eRoots.PC_TO_VIEWER))
        assertRefusedAtTheEnd("tampered", E2eeCheck.OPEN, listOf(open, tampered))
        assertRefusedAtTheEnd("tampered-prefix", E2eeCheck.COUNTER, listOf(open, movedCounter))
        assertRefusedAtTheEnd("replayed", E2eeCheck.COUNTER, listOf(open, record(0), record(1), record(0)))
        assertRefusedAtTheEnd("reordered", E2eeCheck.COUNTER, listOf(open, record(2)))
        assertRefusedAtTheEnd("plain-when-agreed", E2eeCheck.PLAIN, listOf(open, plain(0)))
        assertRefusedAtTheEnd("plain-before-open", E2eeCheck.PLAIN, listOf(plain(0)))
        assertRefusedAtTheEnd("second-open", E2eeCheck.OPEN, listOf(open, record(0), open))
        assertRefusedAtTheEnd("wrong-channel", E2eeCheck.OPEN, listOf(open, wrongChannel))
        assertRefusedAtTheEnd("open-tag-tampered", E2eeCheck.OPEN, listOf(badTag))
        assertRefusedAtTheEnd("open-salt-tampered", E2eeCheck.OPEN, listOf(badSalt))
        assertRefusedAtTheEnd("open-unauthenticated", E2eeCheck.OPEN, listOf(open.copyOf(48)))
        assertRefusedAtTheEnd("cross-session", E2eeCheck.OPEN, listOf(open), session(otherRoots))

        // The good path. Sealed records that arrive before this socket's open record belong to the host's previous
        // socket: dropped without a refusal. Then every record opens, in order, to its message.
        val session = session()
        val reader = session.mediaReader()!!
        assertTrue(reader.sealed)
        assertEquals(MediaRead.Leftover, reader.read(record(0)))
        assertEquals(MediaRead.Leftover, reader.read(record(1)))
        assertEquals(MediaRead.Opened, reader.read(open))
        for (index in records.indices) {
            assertArrayEquals("record $index", plain(index), (reader.read(record(index)) as MediaRead.Message).bytes)
        }

        // The same salt on a second media socket of the session is refused; another handshake has its own salt set.
        assertRefusedAtTheEnd("salt-reused", E2eeCheck.SALT, listOf(open), session)
        assertEquals(MediaRead.Opened, session().mediaReader()!!.read(open))
    }

    @Test
    fun theFirstCapsFixTheModeAndAnOldHostStillPlays() {
        // No media byte is accepted before the host's caps: there is no reader.
        val first = SessionWireTest.Script(announceMediaAead = true).apply { authenticate() }
        assertNull(first.wire.mediaReader())
        val announced = JSONObject(first.pcChannel.open(first.sent.last()).text()).getJSONArray("caps")
        assertTrue((0 until announced.length()).any { announced.getString(it) == E2eeSession.CAP })

        // A host that lists the cap: sealed, and a later caps without it does not lower the mode.
        first.wire.receive(first.pcCaps(listOf("control-aead-v1", E2eeSession.CAP)))
        first.wire.receive(first.pcCaps())
        val sealed = first.wire.mediaReader()!!
        assertTrue(sealed.sealed)
        assertEquals(E2eeCheck.PLAIN, check(sealed.read(plain(0))))

        // An old host: plain frames keep playing, and a later caps with the cap does not raise the mode.
        val old = SessionWireTest.Script(announceMediaAead = true).apply { authenticate() }
        old.wire.receive(old.pcCaps())
        old.wire.receive(old.pcCaps(listOf("control-aead-v1", E2eeSession.CAP)))
        val plainReader = old.wire.mediaReader()!!
        assertFalse(plainReader.sealed)
        assertArrayEquals(plain(0), (plainReader.read(plain(0)) as MediaRead.Message).bytes)

        // The app announces both caps as shipped; a viewer that does not announce stays plain whatever the host lists.
        assertTrue(SessionWire.ANNOUNCE_MEDIA_AEAD && SessionWire.ANNOUNCE_FILE_AEAD)
        val today = SessionWireTest.Script(announceMediaAead = false).apply { authenticate() }
        val caps = JSONObject(today.pcChannel.open(today.sent.last()).text()).getJSONArray("caps")
        assertFalse((0 until caps.length()).any { caps.getString(it) == E2eeSession.CAP })
        today.wire.receive(today.pcCaps(listOf("control-aead-v1", E2eeSession.CAP)))
        assertFalse(today.wire.mediaReader()!!.sealed)
    }

    @Test
    fun threeRefusalsAcrossAutomaticReconnectsEndTheSessionAndOnlyAUserStartedConnectResetsTheCount() {
        val logged = mutableListOf<Pair<String, Map<String, Any?>>>()
        val refusals = E2eeRefusals { message, fields -> logged.add(message to fields) }
        fun refusedOnANewHandshake(): Boolean {
            // Each automatic reconnect authenticates afresh: a new handshake and session, the same Session's count.
            val reader = session().mediaReader()!!
            return refusals.refused((reader.read(plain(0)) as MediaRead.Refused).check)
        }
        assertFalse(refusedOnANewHandshake())
        assertFalse(refusedOnANewHandshake())
        assertTrue("the third refusal ends the session", refusedOnANewHandshake())

        refusals.userStarted()
        assertFalse(refusedOnANewHandshake())
        assertEquals(1, refusals.count)

        // The log names the check and the running count; nothing of the message.
        assertEquals(4, logged.size)
        for ((index, line) in logged.withIndex()) {
            assertEquals("media socket refused", line.first)
            assertEquals(setOf("check", "count"), line.second.keys)
            assertEquals(E2eeCheck.PLAIN.logName, line.second["check"])
            assertEquals(if (index < 3) index + 1 else 1, line.second["count"])
        }
    }

    @Test
    fun theEncryptionRowFollowsWhatTheHostsCapsFixedInTheRealWireHandling() {
        fun row(vararg hostCaps: String): Boolean? {
            val script = SessionWireTest.Script(announceMediaAead = true, announceFileAead = true).apply { authenticate() }
            script.wire.receive(script.pcCaps(listOf("control-aead-v1") + hostCaps))
            return encryptedEndToEnd(script.wire.mediaReader()!!.sealed, script.wire.filesSealed)
        }
        assertEquals(true, row(E2eeSession.CAP, E2eeSession.FILE_CAP))
        assertEquals(false, row(E2eeSession.CAP)) // media sealed, files readable
        assertEquals(false, row()) // an old host
    }

    @Test
    fun theOpenRecordMustComeWithinFiveSecondsOfTheFirstLeftoverAndLeftoversAreNotLiveness() {
        val watch = PreOpenWatch()
        assertEquals("the first leftover arms the timer", 5_000L, watch.leftover(1_000))
        assertNull("later leftovers neither re-arm nor extend it", watch.leftover(5_500))
        assertFalse(watch.due(5_999))
        assertTrue("no open record by then: the socket closes", watch.due(6_000))
        val live = PreOpenWatch()
        live.leftover(0)
        live.opened()
        assertFalse("a valid open record settles it", live.due(9_000))
        // The same through the reader: a leftover is not the open record, so the caller can tell them apart.
        val reader = session().mediaReader()!!
        assertEquals(MediaRead.Leftover, reader.read(record(0)))
        assertEquals(MediaRead.Opened, reader.read(open))
    }

    @Test
    fun theEncryptionRowSaysEndToEndOnlyWhenMediaAndFilesAreBothSealed() {
        assertEquals(true, encryptedEndToEnd(mediaSealed = true, filesSealed = true))
        assertEquals(false, encryptedEndToEnd(mediaSealed = true, filesSealed = false))
        assertEquals(false, encryptedEndToEnd(mediaSealed = true, filesSealed = null))
        assertEquals(false, encryptedEndToEnd(mediaSealed = false, filesSealed = true))
        assertEquals(false, encryptedEndToEnd(mediaSealed = false, filesSealed = false))
        assertNull("no media open, no row", encryptedEndToEnd(mediaSealed = null, filesSealed = true))
    }
}
