package de.bubblebuffer.bubbleplay.flutter

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import de.bubblebuffer.bubbleplay.ui.MainActivity as LauncherActivity

/**
 * Target of `bubbleplay://pair` links, for example scanned with the camera app: no screen of its own. It
 * hands the link to [MainActivity], which only fills the pairing form with it; the person presses Pair.
 */
class PairLinkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val link = intent.takeIf { it.action == Intent.ACTION_VIEW }?.dataString
        if (link != null && savedInstanceState == null) {
            startActivity(
                Intent(this, LauncherActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                    .putExtra(EXTRA_LINK, link),
            )
        }
        finish()
    }

    internal companion object {
        const val EXTRA_LINK = "de.bubblebuffer.bubbleplay.flutter.link"
    }
}
