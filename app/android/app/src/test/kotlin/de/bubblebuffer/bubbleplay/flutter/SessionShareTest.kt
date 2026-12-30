package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.auth.PairLink
import de.bubblebuffer.bubbleplay.files.FileTransfers
import de.bubblebuffer.bubbleplay.files.FileTransfers.Direction
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.net.PairingListener
import de.bubblebuffer.bubbleplay.pcs.PcListStore
import de.bubblebuffer.bubbleplay.protocol.FileWire
import de.bubblebuffer.bubbleplay.ui.Prefs
import de.bubblebuffer.bubbleplay.ui.PrefStore
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** When the clipboard is written and files are sent or fetched, against fakes of the phone and the transfers. */
class SessionShareTest {
    private class Store : PrefStore, PrefStore.Editor {
        val values = HashMap<String, Any>()
        override fun getString(key: String) = values[key] as? String
        override fun getBoolean(key: String) = values[key] as? Boolean
        override fun getInt(key: String) = values[key] as? Int
        override fun edit(block: PrefStore.Editor.() -> Unit) = block()
        override fun putString(key: String, value: String) { values[key] = value }
        override fun putBoolean(key: String, value: Boolean) { values[key] = value }
        override fun putInt(key: String, value: Int) { values[key] = value }
        override fun remove(key: String) { values.remove(key) }
    }

    private class Phone : PhoneClipboard {
        override var timestamp: Long? = 1
        val written = ArrayList<String>()
        override fun write(text: String) {
            written += text
            timestamp = timestamp!! + 1
        }

        /** Something else on the phone copies. */
        fun copy() {
            timestamp = timestamp!! + 1
        }
    }

    private class FakeTransfers(val log: MutableList<String>) : Transfers<String> {
        override fun setEnabled(value: Boolean) = Unit
        override fun upload(uris: List<String>, purpose: String) { log += "upload $uris $purpose" }
        override fun download(offer: FileWire.Offer) { log += "download ${offer.offerId}" }
        override fun epochChanged() { log += "epoch" }
        override fun cancel(direction: Direction) { log += "cancel $direction" }
        override fun cancelAll() { log += "cancelAll" }
        override fun batchAck(ack: FileWire.BatchAck) = Unit
        override fun fileResult(result: FileWire.FileResult) = Unit
    }

    private val phone = Phone()
    private val prefs = Prefs(Store())
    private val log = ArrayList<String>()
    private val notices = ArrayList<FileNotice>()
    private val awake = TransferAwake(object : TransferAwake.Lock {
        override fun acquire() { log += "awake" }
        override fun release() { log += "asleep" }
    })
    private val share = SessionShare(
        main = { it() }, notify = {}, askNotifications = { log += "ask" },
        clipboard = { changed -> SessionClipboard(prefs, phone, changed) },
        files = { changed -> SessionFiles<String>({ FakeTransfers(log) }, changed, notices::add, awake::busy) },
    )
    private val clipboard = share.clipboard
    private val files = share.files

    private fun offer(id: String, count: Int = 1) =
        FileWire.Offer(id, (1L..count).map { FileWire.Item(it, "a$it.txt", 10, "text/plain", 0, "") }, "clipboard")

    private fun view() = StateJson.state("id", "path", emptyList(), null, StateJson.session("pc", "PC", "Work", "Auto", true))
        .also(share::fill)

    private fun rows() = view().getJSONObject("session").getJSONObject("files").getJSONArray("rows").let { list ->
        (0 until list.length()).map { list.getJSONObject(it) }
    }

    // ---- clipboard -------------------------------------------------------------------------

    @Test
    fun textFromThePcIsWrittenOnlyWhileTheAppIsInFront() {
        share.onRemoteClipboard("secret")
        assertEquals(emptyList<String>(), phone.written)
        clipboard.copy()
        assertEquals("the button does not work from the background either", emptyList<String>(), phone.written)
        clipboard.setForeground(true)
        assertEquals(listOf("secret"), phone.written)
        assertFalse(clipboard.pending)
    }

    @Test
    fun aNewerCopyOnThePhoneOrTheEndOfTheSessionDropsThePcsText() {
        clipboard.setForeground(true)
        clipboard.setForeground(false)
        share.onRemoteClipboard("old")
        phone.copy()
        clipboard.setForeground(true)
        assertEquals(emptyList<String>(), phone.written)

        clipboard.setForeground(false)
        share.onRemoteClipboard("of this session")
        share.closed()
        clipboard.setForeground(true)
        assertEquals(emptyList<String>(), phone.written)
    }

    @Test
    fun withoutAutoCopyTheTextWaitsForTheButton() {
        clipboard.setForeground(true)
        share.act("SetAutoCopy", JSONObject().put("value", false))
        assertFalse(prefs.autoCopyRemoteClipboard)
        assertFalse(view().getJSONObject("settings").getBoolean("clipboard_auto_copy"))
        share.onRemoteClipboard("text")
        assertEquals(emptyList<String>(), phone.written)
        assertTrue(view().getJSONObject("session").getBoolean("clipboard_pending"))
        share.act("CopyRemoteClipboard", JSONObject())
        assertEquals(listOf("text"), phone.written)
        assertFalse(view().getJSONObject("session").getBoolean("clipboard_pending"))
    }

    // ---- sending ---------------------------------------------------------------------------

    @Test
    fun thePhoneIsKeptAwakeOnlyWhileAwayWithATransferToDo() {
        share.opened()
        share.onFileCapability(true)
        val row = FileTransfers.Row(Direction.UP, "a", 0, 10, FileTransfers.Phase.ACTIVE, 0)
        files.progress(row, null)
        assertFalse("in front", "awake" in log)
        awake.behind(true)
        files.progress(null, row) // another one, still held
        files.progress(null, null)
        files.progress(row, null)
        awake.behind(false)
        awake.behind(true)
        share.closed()
        assertEquals(listOf("awake", "asleep", "awake", "asleep", "awake", "asleep"), log.filter { it == "awake" || it == "asleep" })
    }

    @Test
    fun sharedFilesGoToThePcPickedNextOnceItTakesFiles() {
        files.hold(listOf("content://a"))
        share.closed() // the session that was open ends first
        log.clear()
        share.opened()
        assertEquals(emptyList<String>(), log)
        assertEquals("waiting", notices.single().kind)
        share.onFileCapability(null)
        assertEquals(emptyList<String>(), log)
        share.onFileCapability(true)
        assertEquals(listOf("upload [content://a] save"), log)

        share.closed()
        log.clear()
        share.opened()
        share.onFileCapability(true)
        assertEquals("they are sent once", emptyList<String>(), log)
    }

    @Test
    fun whatWaitedIsDroppedWithTheSessionOrAHostWithoutFiles() {
        share.opened()
        files.send(listOf("content://a"), FileWire.PURPOSE_SAVE)
        share.closed()
        share.opened()
        files.send(listOf("content://b"), FileWire.PURPOSE_SAVE)
        share.onFileCapability(false)
        assertEquals("unsupported", notices.last().kind)
        share.onFileCapability(true)
        assertEquals(listOf("cancelAll"), log)
    }

    // ---- receiving -------------------------------------------------------------------------

    @Test
    fun anOfferIsFetchedOnlyWhenThePersonTakesIt() {
        val backend = backend()
        share.opened()
        share.onFileOffer(offer("early"))
        backend.act("""{"Files":"Download"}""")
        share.onFileCapability(true)
        share.onFileOffer(offer("one"))
        share.onFileOffer(offer("two", count = 2))
        assertEquals(emptyList<String>(), log)
        val shown = view().getJSONObject("session").getJSONObject("files").getJSONObject("offer")
        assertEquals(2, shown.getInt("count"))
        assertEquals(20, shown.getInt("bytes"))
        backend.act("""{"Files":"Download"}""")
        backend.act("""{"Files":"Download"}""")
        assertEquals(listOf("ask", "download two"), log)

        share.onFileOffer(offer("withdrawn"))
        share.onFileOffer(offer("none", count = 0))
        share.onFileOffer(offer("hidden"))
        backend.act("""{"Files":"DismissOffer"}""")
        backend.act("""{"Files":"Download"}""")
        assertEquals(listOf("ask", "download two"), log)
    }

    @Test
    fun theRowsFollowTheTransfersAndEndWithTheSession() {
        val backend = backend()
        share.opened()
        share.onFileCapability(true)
        files.progress(FileTransfers.Row(Direction.UP, "b.txt", 5, 10, FileTransfers.Phase.ACTIVE, 3), null)
        files.downloaded("a.txt", "content://a", "text/plain")
        files.failed(Direction.UP, "stopped.txt", FileTransfers.ERR_CANCELLED)
        val (up, saved) = rows()
        assertEquals("Active", up.getString("state"))
        assertEquals(3, up.getInt("queued"))
        assertEquals("Done", saved.getString("state"))
        val id = saved.getInt("id")
        assertEquals("content://a", files.saved(id)?.uri)
        backend.act("""{"Files":{"Cancel":{"id":${up.getInt("id")}}}}""")
        assertEquals("cancel UP", log.last())
        backend.act("""{"Files":{"Dismiss":{"id":$id}}}""")
        assertEquals(1, rows().size)
        assertNull(files.saved(id))

        share.closed()
        assertEquals("cancelAll", log.last())
        files.downloaded("late.txt", "content://late", "text/plain")
        share.opened()
        assertEquals(emptyList<JSONObject>(), rows())
    }

    /** The actions as Dart sends them. */
    private fun backend() = AppBackend(
        object : KeyStorage {
            override fun load(): String? = null
            override fun save(text: String) = Unit
            override fun remove() = Unit
        },
        PcListStore(object : PcListStore.Backing {
            override fun read(): String? = null
            override fun write(text: String) = Unit
        }),
        object : PairingRunner {
            override fun start(key: DeviceKey, link: PairLink, name: String, listener: PairingListener): () -> Unit = {}
        },
        "Test phone", "App storage", extras = share,
    )
}
