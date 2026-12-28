package de.bubblebuffer.bubbleplay.files

import de.bubblebuffer.bubbleplay.Fixtures
import de.bubblebuffer.bubbleplay.auth.E2eRoots
import de.bubblebuffer.bubbleplay.auth.authHostText
import de.bubblebuffer.bubbleplay.auth.fixtureHandshake
import de.bubblebuffer.bubbleplay.net.E2eeCheck
import de.bubblebuffer.bubbleplay.net.E2eeSession
import de.bubblebuffer.bubbleplay.net.FileMode
import de.bubblebuffer.bubbleplay.net.FileRefusal
import de.bubblebuffer.bubbleplay.net.FileSeal
import de.bubblebuffer.bubbleplay.net.FileSender
import de.bubblebuffer.bubbleplay.net.SeenSalts
import de.bubblebuffer.bubbleplay.net.SessionWireTest
import de.bubblebuffer.bubbleplay.protocol.FileWire
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.security.MessageDigest

/**
 * The viewer's side of the sealed file socket, driven by the `file` part of `fixtures/relay-e2ee-contract.json`
 * (docs/architecture/relay-e2ee.md, "File chunks"). Uploads go through the sender a transfer gets from its mode,
 * downloads through [IncomingFile], the entry point of a download.
 */
class FileE2eeTest {
    private val fixture = Fixtures.json("relay-e2ee-contract.json")
    private val file = fixture.getJSONObject("file")
    private val batchId = file.getString("batchId")
    private val index = file.getLong("batchIndex")
    private val size = file.getLong("size")
    private val content = ByteArray(size.toInt()) { (it % 251).toByte() }
    private val sha = file.getString("contentSha256Hex")
    private val fixtureSalt = Fixtures.hex(file.getString("saltHex"))
    private val mediaSalt = Fixtures.hex(fixture.getJSONObject("media").getString("saltHex"))
    private val tid = file.getLong("transferId")

    private fun roots(): E2eRoots = fixtureHandshake().onAuthHost(authHostText()).e2eRoots
    private fun header(seq: Long) = FileWire.encode(FileWire.DATA, tid, seq)
    private fun chunk(seq: Int) = content.copyOfRange(seq * FileSeal.CHUNK, minOf(size.toInt(), (seq + 1) * FileSeal.CHUNK))
    private fun sha256(bytes: ByteArray) = FileWire.hex(MessageDigest.getInstance("SHA-256").digest(bytes))

    private fun refusal(block: () -> Unit): E2eeCheck? = try { block(); null } catch (r: FileRefusal) { r.check }

    /** What the host sends: the file sealed under the pc-to-viewer root, with [salt]. */
    private fun hostPayloads(salt: ByteArray = FileMode.randomSalt(), at: Long = index): List<ByteArray> {
        val sender = FileSender(roots().root("file", E2eRoots.PC_TO_VIEWER)!!, salt, SeenSalts(), batchId, at)
        return (0..1).map { sender.seal(it.toLong(), header(it.toLong()), chunk(it), chunk(it).size) }
    }

    private class Sink : IncomingFile.Sink<String> {
        val written = ByteArrayOutputStream()
        var published = false
        var discarded = false
        override fun write(bytes: ByteArray) = written.write(bytes)
        override fun publish(): String { published = true; return "final" }
        override fun discard() { discarded = true }
    }

    private fun real() = FileWire.Meta("report.pdf", size, "application/pdf", 1, FileWire.PURPOSE_SAVE, batchId, 0, 1)

    private fun placeholder() = FileWire.Meta("file", 0, "", 0, FileWire.PURPOSE_SAVE, batchId, 0, 1)

    private class Download(val incoming: IncomingFile<String>, val sink: Sink, val mode: FileMode)

    private fun download(mode: FileMode, itemId: Long = index, sha256: String = sha): Download {
        val sink = Sink()
        val item = FileWire.Item(itemId, "report.pdf", size, "application/pdf", 1, sha256)
        return Download(IncomingFile(item, batchId, tid, mode) { sink }, sink, mode)
    }

    private fun sealedMode(salts: SeenSalts = SeenSalts()) = FileMode.Sealed(roots(), salts)

    /** The file socket's OFFER: placeholders when sealed, the real values when plain. */
    private fun Download.start() = assertNull(incoming.onOffer(if (mode is FileMode.Sealed) placeholder() else real()))

    @Test
    fun sealedFilesMoveBothWaysAndEveryFailureLeavesNothingUnderTheFinalName() {
        // Upload: the sender reproduces the contract's payloads (salt first on chunk 0, one salt per transfer).
        val mode = FileMode.Sealed(roots(), SeenSalts()) { fixtureSalt }
        val sender = mode.sender(batchId, index)
        for (c in file.getJSONArray("chunks").let(Fixtures::objects)) {
            val seq = c.getLong("seq")
            assertArrayEquals(Fixtures.hex(c.getString("headerHex")), header(seq))
            val payload = sender.seal(seq, header(seq), chunk(seq.toInt()), chunk(seq.toInt()).size)
            assertEquals(c.getInt("payloadLength"), payload.size)
            assertEquals("chunk $seq", c.getString("payloadSha256Hex"), sha256(payload))
        }
        val reusedSalts = SeenSalts().apply { add(fixtureSalt) }
        assertEquals("salt-reused (upload)", E2eeCheck.SALT, refusal { FileMode.Sealed(roots(), reusedSalts) { fixtureSalt }.sender(batchId, index) })
        val mediaSalts = SeenSalts().apply { add(mediaSalt) }
        assertEquals("salt-reused-across-channels (upload)", E2eeCheck.SALT, refusal { FileMode.Sealed(roots(), mediaSalts) { mediaSalt }.sender(batchId, index) })

        // Download: the good path publishes exactly the sealed file; DONE carries zeros.
        val good = download(sealedMode())
        val payloads = hostPayloads()
        good.start()
        payloads.forEachIndexed { i, p -> assertNull(good.incoming.onData(i.toLong(), p)) }
        val verdict = good.incoming.onDone(ByteArray(FileWire.SHA256))
        assertNull(verdict.error)
        assertTrue(good.sink.published)
        assertArrayEquals(content, good.sink.written.toByteArray())

        /** Runs [steps] on a new sealed download: the last one must fail with [error] (and [check] in the log), and nothing may be published. */
        fun refused(name: String, error: String, check: E2eeCheck?, mode: FileMode = sealedMode(), item: Long = index, hash: String = sha, steps: (Download) -> String?) {
            val d = download(mode, item, hash)
            d.start()
            assertEquals(name, error, steps(d))
            assertEquals(name, check, d.incoming.refusal)
            assertFalse("$name: published", d.sink.published)
            assertTrue("$name: discarded", d.sink.discarded)
        }
        val t = hostPayloads()
        val flipped = t[1].copyOf().also { it[it.size - 1] = (it[it.size - 1].toInt() xor 1).toByte() }
        refused("tampered", FileTransfers.ERR_E2EE, E2eeCheck.OPEN) { it.incoming.onData(0, t[0]); it.incoming.onData(1, flipped) }
        refused("replayed", FileTransfers.ERR_E2EE, E2eeCheck.COUNTER) { it.incoming.onData(0, t[0]); it.incoming.onData(0, t[0]) }
        refused("reordered", FileTransfers.ERR_E2EE, E2eeCheck.COUNTER) { it.incoming.onData(1, t[1]) }
        refused("swapped", FileTransfers.ERR_E2EE, E2eeCheck.OPEN, item = 0) { it.incoming.onData(0, t[0]) }
        refused("plain-when-agreed", FileTransfers.ERR_E2EE, E2eeCheck.PLAIN) { it.incoming.onData(0, chunk(0).copyOf(4000)) }
        refused("salt-reused", FileTransfers.ERR_E2EE, E2eeCheck.SALT, mode = sealedMode(SeenSalts().apply { add(t[0].copyOf(FileSeal.SALT)) })) { it.incoming.onData(0, t[0]) }
        refused("salt-reused-across-channels", FileTransfers.ERR_E2EE, E2eeCheck.SALT, mode = sealedMode(mediaSalts)) {
            it.incoming.onData(0, hostPayloads(salt = mediaSalt)[0])
        }
        refused("truncated", ReceiveCheck.ERR_SIZE, null) { it.incoming.onData(0, t[0]); it.incoming.onDone(ByteArray(FileWire.SHA256)).error }
        refused("wrong-hash", ReceiveCheck.ERR_HASH, null, hash = "0".repeat(64)) {
            t.forEachIndexed { i, p -> it.incoming.onData(i.toLong(), p) }; it.incoming.onDone(ByteArray(FileWire.SHA256)).error
        }
        // The OFFER has to be the placeholder: real values in it are a disagreement with the sealed announcement.
        val offered = download(sealedMode())
        assertEquals(FileTransfers.ERR_PROTOCOL, offered.incoming.onOffer(real()))
        assertFalse(offered.sink.published)
    }

    @Test
    fun aDownloadThatIsCutOffNeverCountsAsCompleteAndLeavesNothingUnderTheFinalName() {
        for (mode in listOf(sealedMode(), FileMode.Plain)) {
            val d = download(mode)
            d.start()
            val first = if (mode is FileMode.Sealed) hostPayloads()[0] else chunk(0)
            assertNull(d.incoming.onData(0, first))
            // The socket closed here: the transfer is aborted, never published.
            d.incoming.abort()
            assertTrue(d.sink.discarded)
            assertFalse(d.sink.published)
        }
    }

    @Test
    fun anOldHostWithoutTheCapStillTransfersPlain() {
        val script = SessionWireTest.Script(announceFileAead = true).apply { authenticate() }
        assertNull("no mode before the host's caps", script.wire.fileMode())
        script.wire.receive(script.pcCaps())
        script.wire.receive(script.pcCaps(listOf("control-aead-v1", E2eeSession.FILE_CAP))) // a later caps changes nothing
        val mode = script.wire.fileMode()
        assertTrue(mode is FileMode.Plain)

        val d = download(mode!!)
        d.start()
        assertNull(d.incoming.onData(0, chunk(0)))
        assertNull(d.incoming.onData(1, chunk(1)))
        assertNotNull(d.incoming.onDone(Fixtures.hex(sha)).published)
        assertArrayEquals(content, d.sink.written.toByteArray())

        // Both list the cap: sealed. A viewer that does not announce it stays plain whatever the host lists, which is today's app.
        val both = SessionWireTest.Script(announceFileAead = true).apply { authenticate(); wire.receive(pcCaps(listOf("control-aead-v1", E2eeSession.FILE_CAP))) }
        assertTrue(both.wire.fileMode() is FileMode.Sealed)
        val today = SessionWireTest.Script().apply { authenticate(); wire.receive(pcCaps(listOf("control-aead-v1", E2eeSession.FILE_CAP))) }
        assertTrue(today.wire.fileMode() is FileMode.Plain)
    }
}
