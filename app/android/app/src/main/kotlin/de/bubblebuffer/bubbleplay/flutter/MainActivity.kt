package de.bubblebuffer.bubbleplay.flutter

import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Bundle
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore
import de.bubblebuffer.bubbleplay.keys.UnlockedKey
import de.bubblebuffer.bubbleplay.log.BpLog
import de.bubblebuffer.bubbleplay.net.AppPlace
import de.bubblebuffer.bubbleplay.net.ServerConfig
import de.bubblebuffer.bubbleplay.pcs.PcStore
import de.bubblebuffer.bubbleplay.ui.KeepAlive
import de.bubblebuffer.bubbleplay.ui.Prefs
import de.bubblebuffer.bubbleplay.ui.SessionService
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import java.util.concurrent.Executor
import java.util.concurrent.Executors

/** The app's one screen. The manifest names its subclass `ui.MainActivity`, the name home screens know; launchers drop an icon whose component is gone. */
open class MainActivity : FlutterActivity() {
    // Key work (Argon2id, Keystore) must not run on the main thread: actions go to one worker.
    private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "bp-app-backend") }
    private val main = Handler(Looper.getMainLooper())
    private var backend: AppBackend? = null
    private var stream: StreamController? = null
    private var keyboard: SoftKeyboard? = null
    private var share: PhoneShare? = null
    private var runner: ActRunner? = null
    private var background: BackgroundSession? = null
    private var links: LinkInbox? = null
    private val mouse = PointerGrab(this, { keyboard }) { stream?.mouse }

    // While a session is open the snapshot's live numbers (fps, RTT, ...) are refreshed once a second.
    private val statsTick = object : Runnable {
        override fun run() {
            val current = backend ?: return
            current.refreshStats()
            if (current.hasSession) main.postDelayed(this, STATS_MS)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // First thing: the log and the crash handler must exist before anything else can fail.
        BpLog.init(applicationContext)
        super.onCreate(savedInstanceState)
        // The picture may use the strip beside the camera, also before Android 15 draws edge to edge by itself.
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        // A restored activity, or one reopened from Recents, gets the old intent again: its files and link were taken then.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            share?.take(intent)
            takeLink(intent)
        }
    }

    private fun takeLink(intent: Intent) {
        intent.getStringExtra(PairLinkActivity.EXTRA_LINK)?.let { links?.offer(it) }
        intent.removeExtra(PairLinkActivity.EXTRA_LINK)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val context = applicationContext
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        // The log upload's ctl bridge: events go to Dart on the main thread, calls come from it.
        val ctlFlutterApi = CtlFlutterApi(messenger)
        val ctlShell = CtlShell { kind, json ->
            CoroutineScope(Dispatchers.Main).launch {
                try {
                    ctlFlutterApi.ctlEvent(kind, json)
                } catch (_: Throwable) {
                }
            }
        }
        val keysChannel = MethodChannel(messenger, "bubbleplay/keys")
        lateinit var keysRouter: KeysRouter
        lateinit var controller: StreamController
        val keysChanged = { keysChannel.invokeMethod("state", keysRouter.state()) }
        val soft = SoftKeyboard(this, { controller.keys }, keysChanged)
        val pointerChannel = MethodChannel(messenger, "bubbleplay/pointer")
        val pointer = object : PointerListener {
            override fun onPointerSettings(settings: PointerSettings) =
                pointerChannel.invokeMethod("settings", PointerRouter.map(settings))

            override fun onPointerView(view: PointerView) = pointerChannel.invokeMethod("view", PointerRouter.map(view))

            override fun onLongPressArmed() {
                window.decorView.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            }
        }
        val flutterApi = AppFlutterApi(messenger)
        val prefs = Prefs(context)
        val filesChannel = MethodChannel(messenger, "bubbleplay/files")
        val phone = PhoneShare(
            this, prefs, link = { controller.files }, notify = { changed(flutterApi) },
            notice = { filesChannel.invokeMethod("notice", it.map()) },
        )
        val coversChannel = MethodChannel(messenger, "bubbleplay/covers")
        val covers = object : CoverListener {
            override fun onFrozen(jpeg: ByteArray?) =
                coversChannel.invokeMethod("frozen", mapOf("jpeg" to jpeg))

            override fun onPreview(jpeg: ByteArray?) = coversChannel.invokeMethod("preview", mapOf("jpeg" to jpeg))
        }
        lateinit var settings: PhoneSettings
        controller = StreamController(
            flutterEngine.renderer, onCtl = ctlShell::attach, soft = soft, onKeysChanged = keysChanged,
            prefs = prefs, pointer = pointer, density = resources.displayMetrics.density, share = phone.session,
            grab = mouse, switchTo = { game -> ask("{\"SetMode\":\"${if (game) "Game" else "Work"}\"}") },
            pickMonitor = { index -> ask("{\"SetMonitor\":$index}") }, defaultMonitorChanged = { settings.changed() },
            cover = covers, picture = VideoPicture(main, resources.displayMetrics.run { maxOf(widthPixels, heightPixels) }),
            changed = { changed(flutterApi) },
            onSession = { pc ->
                settings.session(open = pc != null)
                if (pc == null) background?.closed()
                else background?.opened(ServerConfig.parseServer(pc.relay)?.host.orEmpty())
            },
        )
        val session = object : SessionNotice {
            override fun start(host: String) {
                phone.askNotifications()
                SessionService.start(this@MainActivity, host)
            }

            override fun stop() = SessionService.stop(this@MainActivity)
        }
        val place: (AppPlace) -> Unit = {
            controller.setForeground(it)
            phone.behind(it != AppPlace.FRONT)
        }
        background = BackgroundSession({ prefs.stayConnected }, session, place) { ask(DISCONNECT) }
            .also { KeepAlive.owner = it }
        val settingsChannel = MethodChannel(messenger, "bubbleplay/settings")
        settings = PhoneSettings(
            prefs, ::holdScreen, { background?.settingChanged() }, controller::codecChanged,
        ) { settingsChannel.invokeMethod("changed", it) }
        keysRouter = KeysRouter(controller.keys, soft, soft::clipboardText, phone::paste, ::getString)
        val linksChannel = MethodChannel(messenger, "bubbleplay/links")
        links = LinkInbox { linksChannel.invokeMethod("arrived", null) }.also { inbox ->
            linksChannel.answer("links", { method, _ -> inbox.handle(method) })
        }
        share = phone
        keyboard = soft
        stream = controller
        val keyStorage = StoreKeyStorage(DeviceKeyStore(context))
        val backend = try {
            AppBackend(
                keys = keyStorage,
                pcs = PcStore.from(context),
                pairing = ClientPairingRunner,
                deviceLabel = Build.MODEL?.takeIf { it.isNotBlank() } ?: "Android viewer",
                keyPathText = "App storage, protected by the Android Keystore",
                stream = controller,
                extras = AllExtras(phone.session, controller.secure, controller.mouse, controller.monitors),
            )
        } catch (e: Throwable) {
            // Not swallowed: the engine setup fails as before, but the cause is now in the log.
            BpLog.e("MainActivity", "the app backend could not start", null, emptyMap(), e)
            BpLog.current()?.flush()
            throw e
        }
        this.backend = backend
        val runner = ActRunner(backend, worker)
        this.runner = runner
        backend.setNotifier { changed(flutterApi) }
        AppHostApi.setUp(
            messenger,
            object : AppHostApi {
                override fun snapshot(): String = backend.snapshot()

                override suspend fun act(actionJson: String) = runner.act(actionJson)

                override fun exportKey(passphrase: String?): String = backend.exportKey(passphrase)
            },
        )
        CtlHostApi.setUp(
            messenger,
            object : CtlHostApi {
                override suspend fun ctlSend(json: String): Boolean = ctlShell.send(json)

                override fun ctlState(): CtlState = ctlShell.state()
            },
        )
        // The video seam (app/lib/src/session/stream_channel.dart): the texture id of the session
        // video, and touch and key input from Dart.
        MethodChannel(messenger, "bubbleplay/stream").answer("stream", controller::handle)
        // The soft keyboard and the key bar (app/lib/src/session/session_keys.dart).
        keysChannel.answer("keys", keysRouter::handle)
        // Touch mode, pointer speed, zoom and the PC's cursor (app/lib/src/session/session_pointer.dart).
        pointerChannel.answer("pointer", controller.pointer::handle)
        // The file picker, Open and Share, and what became of a file (app/lib/src/session/session_files.dart).
        filesChannel.answer("files", phone::handle)
        // Full screen, screen on, background, codec (app/lib/src/session/phone_settings.dart).
        settingsChannel.answer("settings", settings::handle)
        // The passphrase of the key (app/lib/src/key_passphrase.dart).
        MethodChannel(messenger, "bubbleplay/key").answer("key", KeyPassphrase(keyStorage, backend::removeKey)::handle, worker)
    }

    /** The screen stays on, or goes dark after the phone's own time. */
    private fun holdScreen(on: Boolean) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    /** Dart reads the snapshot again. */
    private fun changed(api: AppFlutterApi) {
        CoroutineScope(Dispatchers.Main).launch {
            api.changed()
            if (backend?.hasSession == true) {
                main.removeCallbacks(statsTick)
                main.postDelayed(statsTick, STATS_MS)
            }
        }
    }

    /** Files from the share sheet, or a pairing link. A share ends an open session: the person picks their PC. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeLink(intent)
        if (share?.take(intent) == true && backend?.hasSession == true) ask(DISCONNECT)
    }

    private fun ask(action: String) {
        val asked = runner ?: return
        CoroutineScope(Dispatchers.Main).launch { asked.act(action) }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (share?.picked(requestCode, resultCode, data) != true) super.onActivityResult(requestCode, resultCode, data)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        share?.focus(hasFocus)
    }

    override fun onResume() {
        super.onResume()
        share?.resumed(true)
    }

    /** Calls run on the main thread; with [on] they run there, and only the answer comes back to it. */
    private fun MethodChannel.answer(name: String, handle: (String, Map<String, Any?>?) -> Any?, on: Executor? = null) =
        setMethodCallHandler { call, result ->
            val args = (call.arguments as? Map<*, *>)?.entries?.associate { it.key.toString() to it.value }
            fun reply(answer: () -> Unit) {
                if (on == null) answer() else main.post(answer)
            }
            val work = Runnable {
                try {
                    val value = handle(call.method, args)
                    reply { if (value === StreamChannelRouter.NOT_IMPLEMENTED) result.notImplemented() else result.success(value) }
                } catch (e: Exception) {
                    reply { result.error(name, e.javaClass.simpleName, null) }
                }
            }
            if (on == null) work.run() else on.execute(work)
        }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        stream?.keys?.metaHeld = event.isMetaPressed
        return mouse.key(event) || keyboard?.forward(event) == true || super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        mouse.touch(event)
        return super.dispatchTouchEvent(event)
    }

    override fun onPointerCaptureChanged(hasCapture: Boolean) {
        super.onPointerCaptureChanged(hasCapture)
        stream?.mouse?.captureChanged(hasCapture)
    }

    override fun onPause() {
        share?.resumed(false)
        super.onPause()
        stream?.letGo()
    }

    // In the background picture and sound stop (BackgroundGrace). The session stays connected as long as its
    // notification is there (BackgroundSession); without it, for 5 minutes, and then it disconnects. The
    // stats timer stops in both cases.
    override fun onStart() {
        super.onStart()
        background?.shown()
        if (backend?.hasSession == true) {
            main.removeCallbacks(statsTick)
            main.postDelayed(statsTick, STATS_MS)
        }
    }

    override fun onStop() {
        main.removeCallbacks(statsTick)
        background?.hidden()
        super.onStop()
    }

    override fun onDestroy() {
        main.removeCallbacks(statsTick)
        stream?.close() // a session does not outlive its screen, nor its notification the session
        if (KeepAlive.owner === background) KeepAlive.owner = null
        if (isFinishing) UnlockedKey.clear() // the app is closed, not recreated
        share?.destroy()
        super.onDestroy()
    }

    private companion object {
        const val STATS_MS = 1000L
        const val DISCONNECT = "\"Disconnect\""
    }
}
