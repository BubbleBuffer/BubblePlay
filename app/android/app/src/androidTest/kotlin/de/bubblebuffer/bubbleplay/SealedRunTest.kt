package de.bubblebuffer.bubbleplay

import android.content.ContentValues
import android.content.Context
import android.graphics.ImageFormat
import android.media.ImageReader
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.bubblebuffer.bubbleplay.files.FileTransfers
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.log.BpLog
import de.bubblebuffer.bubbleplay.net.ApprovalState
import de.bubblebuffer.bubbleplay.net.MonitorPreviews
import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.net.ServerConfig
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.net.ViewerApp
import de.bubblebuffer.bubbleplay.net.ViewerGrant
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.protocol.CursorKind
import de.bubblebuffer.bubbleplay.protocol.CursorState
import de.bubblebuffer.bubbleplay.protocol.FileWire
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * One real run of sealed media and files: the app's Session and FileTransfers in an emulator, against the real relay and a
 * PC stand-in written with node:crypto (worker/test-e2e/android-standin.mjs, started by
 * .github/workflows/android-sealed-emulator.yml). Sealing is switched on through Session's constructor, for this run only.
 * The stand-in checks its side (what it opened, the sealed file-results); this test checks the app's.
 */
@RunWith(AndroidJUnit4::class)
class SealedRunTest {
    private val args = InstrumentationRegistry.getArguments()
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext

    private class Events : Session.Listener {
        val grant = AtomicReference<ViewerGrant>(ViewerGrant.NONE)
        val epoch = AtomicReference<String?>(null)
        val offers = LinkedBlockingQueue<FileWire.Offer>()
        @Volatile var files: FileTransfers? = null

        override fun onStatus(status: Session.Status) {}
        override fun onCursor(state: CursorState) {}
        override fun onCursorType(kind: CursorKind) {}
        override fun onRemoteClipboard(text: String) {}
        override fun onMonitors(monitors: List<Session.Monitor>, error: String?) {}
        override fun onVideoSize(width: Int, height: Int) {}
        override fun onLiveFrame() {}
        override fun onInputReady() {}
        override fun onSecureDesktop(state: SecureDesktop?) {}
        override fun onSecureActionResult(ok: Boolean, reason: String) {}
        override fun onDesktopChanged() {}
        override fun onInputLost() {}
        override fun onFileCapability(enabled: Boolean?, parts: Boolean) { files?.setEnabled(enabled == true) }
        override fun onFileEpoch(epoch: String?) { this.epoch.set(epoch); files?.epochChanged() }
        override fun onViewerGrant(grant: ViewerGrant) { this.grant.set(grant) }
        override fun onApproval(state: ApprovalState) {}
        override fun onSoundCapability(enabled: Boolean) {}
        override fun onFileOffer(offer: FileWire.Offer) { if (offer.items.isNotEmpty()) offers.add(offer) }
        override fun onFileBatchAck(ack: FileWire.BatchAck) { files?.onBatchAck(ack) }
        override fun onFileResult(result: FileWire.FileResult) { files?.onFileResult(result) }
        override fun onFollowCapability(enabled: Boolean) {}
        override fun onFollowState(follow: Boolean) {}
        override fun onMonitorPreview(picture: MonitorPreviews.Picture) {}
    }

    private class Transfers : FileTransfers.Listener {
        val uploads = LinkedBlockingQueue<Pair<Int, Int>>()
        val downloads = LinkedBlockingQueue<Pair<String, Uri>>()
        val failures = LinkedBlockingQueue<String>()
        override fun onProgress(up: FileTransfers.Row?, down: FileTransfers.Row?) {}
        override fun onUploadBatchDone(purpose: String, saved: Int, failed: Int) { uploads.add(saved to failed) }
        override fun onDownloaded(name: String, uri: Uri, mime: String) { downloads.add(name to uri) }
        override fun onFailed(direction: FileTransfers.Direction, name: String, error: String) { failures.add("$direction $name $error") }
    }

    @Test
    fun sealedPictureSoundFilesAndOneRefusedFrame() {
        BpLog.init(context)
        val port = args.getString("relayPort")!!
        val pcId = args.getString("pcId")!!
        val pcPublic = args.getString("pcPublic")!!
        val key = DeviceKey.fromSeed(hex(args.getString("viewerSeed")!!))
        assertEquals("the viewer key matches the fixture's id", args.getString("viewerId"), key.id)

        val origin = "http://127.0.0.1:$port"
        val config = ServerConfig(origin.toHttpUrl().newBuilder().encodedPath("/").build(), pcId)
        val entry = PcEntry(pcId, pcPublic, origin, "stand-in", 0)
        val events = Events()
        val transfers = Transfers()
        val files = FileTransfers(
            context,
            { events.epoch.get()?.let { config.fileUrl(it) } },
            transfers,
            { events.grant.get() },
            { sent -> session?.sendFileControl(sent) ?: false },
            { session?.fileMode() },
        )
        events.files = files

        // Decoded pictures land in an ImageReader, which also counts them independently of the decoder's own counter.
        val imageThread = HandlerThread("emu-images").apply { start() }
        val images = AtomicInteger()
        val reader = ImageReader.newInstance(320, 240, ImageFormat.YUV_420_888, 4)
        reader.setOnImageAvailableListener({ r -> r.acquireLatestImage()?.let { it.close(); images.incrementAndGet() } }, Handler(imageThread.looper))

        val s = Session(config, entry, key, "emulator", ViewerApp.FLUTTER, "h264", events, null)
        session = s
        try {
            s.decoder.setSurface(reader.surface)
            s.start()

            // 1. A sealed session: the Encryption row says End to end, and pictures are decoded.
            await("30 decoded frames") { s.decoder.decodedFrames >= 30 }
            assertEquals("the Encryption row (End to end)", true, s.diagnostics.sealed)
            await("pictures in the image reader") { images.get() >= 10 }

            // 2. Sealed sound: the audio decoder opened on records the app opened.
            await("the audio decoder to open on sealed audio") { log("BubblePlayAudio:I").contains("audio decoder") }

            // 3. A file each way, with the sealed file-result.
            val up = pattern(150_000, 31)
            val upUri = saveToDownloads("bp-emu-up.bin", up)
            files.upload(listOf(upUri), "save")
            val upDone = transfers.uploads.poll(90, TimeUnit.SECONDS)
            assertNotNull("the upload finished", upDone)
            assertEquals("the upload counted as saved only on the PC's sealed ok, none failed (${transfers.failures})", 1 to 0, upDone)

            val offer = events.offers.poll(60, TimeUnit.SECONDS)
            assertNotNull("the PC's file offer arrived", offer)
            files.download(offer!!)
            val down = transfers.downloads.poll(90, TimeUnit.SECONDS)
            assertNotNull("the download finished (${transfers.failures})", down)
            val saved = context.contentResolver.openInputStream(down!!.second)!!.use { it.readBytes() }
            assertTrue("the downloaded file is intact", saved.contentEquals(pattern(130_000, 17)))
            assertTrue("no transfer failed: ${transfers.failures}", transfers.failures.isEmpty())

            // 4. One refused frame: the stand-in tampers a record once both files are done.
            await("the refusal in the log") { log("BubblePlay:W").let { it.contains("media socket refused") && it.contains("e2ee-open") } }
            val before = s.decoder.decodedFrames
            await("pictures again on the reconnected media socket") { s.decoder.decodedFrames >= before + 30 }
            assertEquals("still sealed after the reconnect", true, s.diagnostics.sealed)

            // 5. Sound was opened and decoded, not only the decoder created: the stand-in sent 189 in the reference run.
            await("at least 120 sealed sound packets decoded") { s.audioPacketsDecoded >= 120 }
            android.util.Log.i("SealedRun", "audio packets opened and decoded: ${s.audioPacketsDecoded}")
        } finally {
            s.stop()
            files.shutdown()
            reader.close()
            imageThread.quitSafely()
            session = null
        }
    }

    @Volatile private var session: Session? = null

    private fun await(what: String, timeoutMs: Long = 90_000, check: () -> Boolean) {
        val end = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < end) {
            if (check()) return
            Thread.sleep(100)
        }
        throw AssertionError("timed out waiting for $what; session=${session?.diagnostics}; log:\n${log("*:W").takeLast(3000)}")
    }

    /** The app's own logcat lines of one filter (an app can read its own log). */
    private fun log(filter: String): String {
        val process = ProcessBuilder("logcat", "-d", "-s", filter).redirectErrorStream(true).start()
        return process.inputStream.bufferedReader().readText().also { process.waitFor() }
    }

    private fun saveToDownloads(name: String, bytes: ByteArray): Uri {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "application/octet-stream")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)!!
        resolver.openOutputStream(uri)!!.use { it.write(bytes) }
        resolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        return uri
    }

    private fun pattern(size: Int, step: Int) = ByteArray(size) { ((it * step + 7) and 0xff).toByte() }

    private fun hex(text: String) = ByteArray(text.length / 2) { text.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
}
