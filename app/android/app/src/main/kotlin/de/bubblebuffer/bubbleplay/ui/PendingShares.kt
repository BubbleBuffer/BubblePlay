package de.bubblebuffer.bubbleplay.ui

import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.util.Log
import de.bubblebuffer.bubbleplay.files.ShareParse

/** Shared URIs riding along an Intent (ClipData + read grant), from the share sheet to the stream screen. */
object PendingShares {
    private const val EXTRA = "de.bubblebuffer.bubbleplay.shares"

    /** What another app shared, by the rules of [ShareParse]. */
    @Suppress("DEPRECATION")
    fun collect(intent: Intent, applicationId: String): ShareParse.Result<Uri> {
        val stream: Uri? = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        else intent.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
        val streams: List<Uri?>? = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        else intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
        val clip = intent.clipData?.let { c -> (0 until c.itemCount).map { c.getItemAt(it).uri } }.orEmpty()
        return ShareParse.collect(intent.action, if (intent.action == Intent.ACTION_SEND) stream else null,
            if (intent.action == Intent.ACTION_SEND_MULTIPLE) streams else null, clip,
            applicationId = applicationId, uriParts = { it.scheme to it.authority },
            onRejected = { Log.w("BubblePlayShare", "share dropped: $it") })
    }

    fun attach(intent: Intent, uris: List<Uri>): Intent {
        if (uris.isEmpty()) return intent
        val clip = ClipData.newRawUri("shared", uris[0])
        for (i in 1 until uris.size) clip.addItem(ClipData.Item(uris[i]))
        intent.clipData = clip
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        intent.putExtra(EXTRA, true)
        return intent
    }

    fun read(intent: Intent?): List<Uri> {
        if (intent == null || !intent.getBooleanExtra(EXTRA, false)) return emptyList()
        val clip = intent.clipData ?: return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    }

    /** Clears the marker for as long as the screen lives; a restored screen gets its intent with the marker again. */
    fun consume(intent: Intent?) {
        intent?.removeExtra(EXTRA)
    }
}
