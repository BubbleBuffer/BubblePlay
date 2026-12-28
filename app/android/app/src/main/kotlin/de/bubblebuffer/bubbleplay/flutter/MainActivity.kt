package de.bubblebuffer.bubbleplay.flutter

import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Bundle
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import de.bubblebuffer.bubbleplay.keys.DeviceKeyStore
import de.bubblebuffer.bubbleplay.keys.UnlockedKey
import de.bubblebuffer.bubbleplay.log.BpLog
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
import java.util.concurrent.Executors

class MainActivity : FlutterActivity() {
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
        controller = StreamController(
            flutterEngine.renderer, onCtl = ctlShell::attach, soft = soft, onKeysChanged = keysChanged,
            prefs = prefs, pointer = pointer, density = resources.displayMetrics.density, share = phone.session,
            grab = mouse, switchTo = { game -> ask("{\"SetMode\":\"${if (game) "Game" else "Work"}\"}") },
            changed = { changed(flutterApi) },
            onSession = { pc ->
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
        background = BackgroundSession({ prefs.stayConnected }, session, controller::setForeground) { ask(DISCONNECT) }
            .also { KeepAlive.owner = it }
        keysRouter = KeysRouter(controller.keys, soft, soft::clipboardText, phone::paste, ::getString)
        val linksChannel = MethodChannel(messenger, "bubbleplay/links")
        links = LinkInbox { linksChannel.invokeMethod("arrived", null) }.also { inbox ->
            linksChannel.answer("links") { method, _ -> inbox.handle(method) }
        }
        share = phone
        keyboard = soft
        stream = controller
        val backend = try {
            AppBackend(
                keys = StoreKeyStorage(DeviceKeyStore(context)),
                pcs = PcStore.from(context),
                pairing = ClientPairingRunner,
                deviceLabel = Build.MODEL?.takeIf { it.isNotBlank() } ?: "Android viewer",
                keyPathText = "App storage, protected by the Android Keystore",
                stream = controller,
                extras = AllExtras(phone.session, controller.secure, controller.mouse),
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

    /** Files from the share sheet, or a pairing link. As in the native app a share ends an open session: the person picks their PC. */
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

    private fun MethodChannel.answer(name: String, handle: (String, Map<String, Any?>?) -> Any?) =
        setMethodCallHandler { call, result ->
            val args = (call.arguments as? Map<*, *>)?.entries?.associate { it.key.toString() to it.value }
            try {
                val value = handle(call.method, args)
                if (value === StreamChannelRouter.NOT_IMPLEMENTED) result.notImplemented() else result.success(value)
            } catch (e: Exception) {
                result.error(name, e.javaClass.simpleName, null)
            }
        }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean =
        mouse.key(event) || keyboard?.forward(event) == true || super.dispatchKeyEvent(event)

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

    // In the background the session runs on as long as its notification is there (BackgroundSession). Without
    // it the session closes media at once, keeps signaling for 5 minutes (BackgroundGrace) and then
    // disconnects. The stats timer stops in both cases.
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
        if (isFinishing) UnlockedKey.clear() // the app is closed, not recreated
        share?.destroy()
        super.onDestroy()
    }

    private companion object {
        const val STATS_MS = 1000L
        const val DISCONNECT = "\"Disconnect\""
    }
}
