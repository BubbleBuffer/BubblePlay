package de.bubblebuffer.bubbleplay.flutter

import android.graphics.Bitmap
import android.os.Handler
import android.util.Log
import android.view.PixelCopy
import android.view.Surface
import java.io.ByteArrayOutputStream
import kotlin.math.roundToInt

/** Copies the picture on the decoder's [Surface], as JPEG and no larger than [max] on its long side. */
internal class VideoPicture(private val main: Handler, private val max: Int) {
    /** [done] runs on the main thread, with null when there is no picture to copy. */
    fun copy(surface: Surface?, width: Int, height: Int, done: (ByteArray?) -> Unit) {
        if (surface?.isValid != true || width <= 0 || height <= 0) return done(null)
        val scale = minOf(1f, max.toFloat() / maxOf(width, height))
        try {
            val bitmap = Bitmap.createBitmap(
                (width * scale).roundToInt().coerceAtLeast(1), (height * scale).roundToInt().coerceAtLeast(1),
                Bitmap.Config.ARGB_8888,
            )
            PixelCopy.request(surface, bitmap, { result ->
                if (result == PixelCopy.SUCCESS) compress(bitmap, done)
                else {
                    Log.i(TAG, "the last frame could not be copied: $result")
                    done(null)
                }
            }, main)
        } catch (e: IllegalArgumentException) {
            Log.i(TAG, "the last frame could not be copied", e)
            done(null)
        } catch (_: OutOfMemoryError) {
            done(null)
        }
    }

    private fun compress(bitmap: Bitmap, done: (ByteArray?) -> Unit) = Thread({
        val out = ByteArrayOutputStream()
        val ok = bitmap.compress(Bitmap.CompressFormat.JPEG, QUALITY, out)
        bitmap.recycle()
        main.post { done(if (ok) out.toByteArray() else null) }
    }, "bp-last-frame").start()

    private companion object {
        const val TAG = "BubblePlay"
        const val QUALITY = 85
    }
}
