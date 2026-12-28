package de.bubblebuffer.bubbleplay.flutter

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import de.bubblebuffer.bubbleplay.ui.MainActivity as LauncherActivity
import de.bubblebuffer.bubbleplay.ui.PendingShares

/**
 * Share-sheet target, as in the native app: no screen of its own. It hands the shared files to
 * [MainActivity], which keeps them until the person picks a PC, so a share never skips the device
 * key or pairing.
 */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val result = PendingShares.collect(intent, packageName)
        if (result.items.isEmpty()) {
            Toast.makeText(this, R.string.file_nothing, Toast.LENGTH_LONG).show()
        } else {
            if (result.dropped > 0) {
                val text = resources.getQuantityString(R.plurals.file_too_many, result.dropped, result.dropped)
                Toast.makeText(this, text, Toast.LENGTH_LONG).show()
            }
            val forward = Intent(this, LauncherActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            startActivity(PendingShares.attach(forward, result.items))
        }
        finish()
    }
}
