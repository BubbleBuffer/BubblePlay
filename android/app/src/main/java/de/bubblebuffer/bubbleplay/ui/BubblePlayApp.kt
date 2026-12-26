package de.bubblebuffer.bubbleplay.ui

import android.app.Activity
import android.app.Application
import android.os.Bundle
import de.bubblebuffer.bubbleplay.keys.UnlockedKey

/**
 * Locks the device key when the app is closed: the last screen has finished, which is also how Android
 * ends the screens of a removed task. A screen that only goes to the background, or that Android
 * recreates, keeps the key, and so does a session whose screen is still open.
 */
class BubblePlayApp : Application(), Application.ActivityLifecycleCallbacks {
    private var screens = 0

    override fun onCreate() {
        super.onCreate()
        registerActivityLifecycleCallbacks(this)
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) { screens++ }

    override fun onActivityDestroyed(activity: Activity) {
        screens--
        if (screens == 0 && activity.isFinishing) UnlockedKey.clear()
    }

    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
}
