package de.bubblebuffer.bubbleplay.ui

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import de.bubblebuffer.bubbleplay.R

/**
 * Share-sheet target ("BubblePlay" for any MIME type). No UI: it hands the shared URIs to the PC
 * list ([MainActivity]), which keeps them until the user picks a PC; the stream screen then uploads
 * them (purpose "save") once connected. The device key gate and pairing happen there, so a share
 * never skips them.
 *
 * Read access to the URIs was granted to this activity; every hop forwards it
 * with FLAG_GRANT_READ_URI_PERMISSION + ClipData ([PendingShares]).
 */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val result = PendingShares.collect(intent, packageName)
        if (result.items.isEmpty()) {
            Toast.makeText(this, R.string.file_nothing, Toast.LENGTH_LONG).show()
            finish(); return
        }
        if (result.dropped > 0) Toast.makeText(this, resources.getQuantityString(R.plurals.file_too_many, result.dropped, result.dropped), Toast.LENGTH_LONG).show()
        // Into BubblePlay's own task: an open PC list gets onNewIntent.
        val forward = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        startActivity(PendingShares.attach(forward, result.items))
        finish()
    }
}
