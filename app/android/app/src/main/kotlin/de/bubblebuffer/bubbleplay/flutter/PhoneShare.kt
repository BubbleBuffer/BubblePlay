package de.bubblebuffer.bubbleplay.flutter

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import de.bubblebuffer.bubbleplay.files.DownloadNotifier
import de.bubblebuffer.bubbleplay.files.FileTransfers
import de.bubblebuffer.bubbleplay.protocol.FileWire
import de.bubblebuffer.bubbleplay.ui.Prefs
import de.bubblebuffer.bubbleplay.ui.PendingShares

/**
 * The Android side of [SessionShare]: the clipboard, the file picker, the share sheet, Open and
 * Share. One per activity, main thread only.
 */
internal class PhoneShare(
    private val activity: Activity,
    prefs: Prefs,
    link: () -> FileLink?,
    notify: () -> Unit,
    private val notice: (FileNotice) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private val manager = activity.getSystemService(ClipboardManager::class.java)
    private val phone = object : PhoneClipboard {
        override val timestamp: Long? get() = manager.primaryClipDescription?.timestamp
        override fun write(text: String) = manager.setPrimaryClip(ClipData.newPlainText("BubblePlay", text))
    }
    private lateinit var transfers: FileTransfers
    private var askedNotifications = false
    private var resumed = false
    private val awake = TransferAwake(object : TransferAwake.Lock {
        private val wake = activity.getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bubbleplay:transfer")
            .apply { setReferenceCounted(false) }

        // No timeout: a transfer takes as long as it takes, and every end of it releases.
        @SuppressLint("WakelockTimeout")
        override fun acquire() = wake.acquire()

        override fun release() = wake.release()
    })

    val session = SessionShare(
        { task -> main.post(task) }, notify, ::askNotifications,
        clipboard = { changed -> SessionClipboard(prefs, phone, changed) },
        files = { changed -> SessionFiles({ files -> connect(files, link) }, changed, notice, awake::busy) },
    )
    private val clipboardChanged = ClipboardManager.OnPrimaryClipChangedListener { session.clipboard.phoneChanged() }

    init {
        manager.addPrimaryClipChangedListener(clipboardChanged)
    }

    private fun connect(files: SessionFiles<Uri>, link: () -> FileLink?): Transfers<Uri> {
        val listener = object : FileTransfers.Listener {
            override fun onProgress(up: FileTransfers.Row?, down: FileTransfers.Row?) = files.progress(up, down)
            override fun onPreparing(active: Boolean) = files.preparing(active)
            override fun onUploadBatchDone(purpose: String, saved: Int, failed: Int) = files.uploaded(purpose, saved, failed)
            override fun onFailed(direction: FileTransfers.Direction, name: String, error: String) =
                files.failed(direction, name, error)

            override fun onDownloaded(name: String, uri: Uri, mime: String) {
                DownloadNotifier.notify(activity, name, uri, mime)
                files.downloaded(name, uri, mime)
            }
        }
        val native = FileTransfers(
            activity, { files.epoch?.let { epoch -> link()?.url(epoch) } }, listener,
            { files.grant }, { link()?.send(it) ?: false }, { link()?.mode() },
        )
        transfers = native
        return object : Transfers<Uri> {
            override fun setEnabled(value: Boolean) { native.setEnabled(value) }
            override fun setParts(value: Boolean) { native.setParts(value) }
            override fun upload(uris: List<Uri>, purpose: String) { native.upload(uris, purpose) }
            override fun download(offer: FileWire.Offer) { native.download(offer) }
            override fun epochChanged() { native.epochChanged() }
            override fun cancel(direction: FileTransfers.Direction) { native.cancel(direction) }
            override fun cancelAll() { native.cancelAll() }
            override fun batchAck(ack: FileWire.BatchAck) { native.onBatchAck(ack) }
            override fun fileResult(result: FileWire.FileResult) { native.onFileResult(result) }
        }
    }

    // ---- the `bubbleplay/files` channel ----------------------------------------------------

    fun handle(method: String, args: Map<String, Any?>?): Any? {
        val saved = (args?.get("id") as? Number)?.let { session.files.saved(it.toInt()) }
        when (method) {
            "pick" -> pick()
            "open" -> saved?.let { launch(DownloadNotifier.openIntent(it.uri, it.mime)) }
            "share" -> saved?.let { launch(DownloadNotifier.shareIntent(activity, it.uri, it.mime)) }
            else -> return StreamChannelRouter.NOT_IMPLEMENTED
        }
        return null
    }

    private fun launch(intent: Intent) {
        try {
            activity.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            notice(FileNotice("noApp"))
        }
    }

    private fun pick() {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        try {
            activity.startActivityForResult(pick, REQUEST_PICK)
        } catch (_: ActivityNotFoundException) {
            notice(FileNotice("noPicker"))
        }
    }

    /** The picker's answer; false for a result that is not its own. */
    fun picked(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST_PICK) return false
        if (resultCode != Activity.RESULT_OK || data == null) return true
        val clip = data.clipData
        val uris = clip?.let { (0 until it.itemCount).mapNotNull { i -> it.getItemAt(i).uri } }.orEmpty()
            .ifEmpty { listOfNotNull(data.data) }
        session.files.send(uris.distinct(), FileWire.PURPOSE_SAVE)
        return true
    }

    // ---- share sheet and paste -------------------------------------------------------------

    /** Keeps the files [intent] brings from [ShareActivity] until a PC is picked; whether there were any. */
    fun take(intent: Intent?): Boolean {
        val uris = PendingShares.read(intent)
        PendingShares.consume(intent)
        if (uris.isEmpty()) return false
        session.files.hold(uris)
        return true
    }

    /** "Paste phone clipboard": sends a picture or file there and pastes it on the PC. False: it is text. */
    fun paste(): Boolean {
        session.clipboard.localAction()
        val uri = manager.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri ?: return false
        if (!session.files.ready || uri.scheme != ContentResolver.SCHEME_CONTENT) return false
        session.files.send(listOf(uri), FileWire.PURPOSE_PASTE)
        return true
    }

    /** Android 13+: the notice of a download or an open session needs the permission; asked once per activity. */
    fun askNotifications() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || askedNotifications) return
        if (DownloadNotifier.canNotify(activity)) return
        askedNotifications = true
        activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_NOTIFY)
    }

    // ---- lifecycle -------------------------------------------------------------------------

    /** The app left the screen (true) or is on it again; transfers keep the phone awake meanwhile. */
    fun behind(value: Boolean) = awake.behind(value)

    /** The clipboard is only touched while the app is resumed and has the window's focus. */
    fun resumed(value: Boolean) {
        if (!value) session.clipboard.phoneChanged()
        resumed = value
        focus(activity.hasWindowFocus())
    }

    fun focus(value: Boolean) = session.clipboard.setForeground(resumed && value)

    fun destroy() {
        manager.removePrimaryClipChangedListener(clipboardChanged)
        session.closed()
        transfers.shutdown()
    }

    private companion object {
        // Only this activity's own; bb_files uses others.
        const val REQUEST_PICK = 0x4250
        const val REQUEST_NOTIFY = 0x4251
    }
}
