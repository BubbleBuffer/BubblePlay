package de.bubblebuffer.bubbleplay.flutter

import android.view.Surface
import de.bubblebuffer.bubbleplay.input.RemoteInput
import de.bubblebuffer.bubbleplay.keys.DeviceKey
import de.bubblebuffer.bubbleplay.log.BpLog
import de.bubblebuffer.bubbleplay.net.AppPlace
import de.bubblebuffer.bubbleplay.net.ApprovalState
import de.bubblebuffer.bubbleplay.net.BackgroundGrace
import de.bubblebuffer.bubbleplay.net.MonitorPreviews
import de.bubblebuffer.bubbleplay.net.ServerConfig
import de.bubblebuffer.bubbleplay.net.Session
import de.bubblebuffer.bubbleplay.pcs.PcEntry
import de.bubblebuffer.bubbleplay.protocol.CursorKind
import de.bubblebuffer.bubbleplay.protocol.CursorState
import de.bubblebuffer.bubbleplay.protocol.FileWire
import de.bubblebuffer.bubbleplay.net.SecureDesktop
import de.bubblebuffer.bubbleplay.net.ViewerApp
import de.bubblebuffer.bubbleplay.net.ViewerGrant
import de.bubblebuffer.bubbleplay.ui.Prefs
import org.json.JSONObject

/** The real [Session], built with the app's codec and saved settings. */
internal class RealStreamOpener(private val prefs: Prefs) : StreamOpener {
    override fun open(
        pc: PcEntry,
        key: DeviceKey,
        label: String,
        events: StreamEvents,
        onDeferredInput: () -> Unit,
    ): StreamPort {
        val relay = ServerConfig.parseServer(pc.relay) ?: throw IllegalArgumentException("bad relay address")
        val config = ServerConfig(relay, pc.id)
        val adapter = Adapter(events)
        // Codec and follow come from the settings; the label is the device name.
        val session = Session(
            config, pc, key, label.filterNot { Character.isISOControl(it) }.take(64), ViewerApp.FLUTTER,
            Session.chooseCodec(prefs.codec), adapter,
            backgroundGraceMs = BackgroundGrace.GRACE_MS, onPcState = events::onPcState,
        )
        val sink = RemoteInputSink(RemoteInput(session, events::onInputSequence, onDeferredInput), session)
        adapter.bind(session, sink)
        session.setFollow(prefs.followWindow)
        return RealStreamPort(session, sink, config, prefs)
    }

    /** Session callbacks to [StreamEvents]; what a Flutter texture has no use for is dropped. */
    private class Adapter(private val events: StreamEvents) : Session.Listener {
        private var session: Session? = null
        private var sink: InputSink? = null

        fun bind(session: Session, sink: InputSink) {
            this.session = session
            this.sink = sink
        }

        override fun onStatus(status: Session.Status) = events.onStatus(status)
        override fun onMonitors(monitors: List<Session.Monitor>, error: String?) = events.onMonitors(monitors, error)
        override fun onVideoSize(width: Int, height: Int) {
            events.onVideoSize(width, height)
            // A screen switch usually changes the frame: refresh which monitor is current.
            session?.requestMonitorList()
        }

        override fun onLiveFrame() = events.onLiveFrame()
        override fun onSecureDesktop(state: SecureDesktop?) = events.onSecureDesktop(state)
        override fun onSoundCapability(enabled: Boolean) = events.onSoundCapability(enabled)

        override fun onInputReady() {
            events.onInputReady()
            sink?.inputReady()
            session?.requestMonitorList()
        }

        override fun onBackgroundExpired() = events.onBackgroundExpired()
        override fun onApproval(state: ApprovalState) = events.onApproval(state)

        override fun onInputLost() {
            // The host drops held input with its session; mirror that so nothing stays down.
            sink?.inputLost()
            events.onInputLost()
        }

        override fun onDesktopChanged() = events.onTypingMoved()

        override fun onCursor(state: CursorState) = events.onCursor(state)
        override fun onCursorType(kind: CursorKind) = events.onCursorType(kind)

        override fun onRemoteClipboard(text: String) = events.share.onRemoteClipboard(text)
        override fun onSecureActionResult(ok: Boolean, reason: String) = events.onSecureActionResult(ok, reason)
        override fun onFileCapability(enabled: Boolean?, parts: Boolean) = events.share.onFileCapability(enabled, parts)
        override fun onFileEpoch(epoch: String?) = events.share.onFileEpoch(epoch)
        override fun onFileOffer(offer: FileWire.Offer) = events.share.onFileOffer(offer)
        override fun onFileBatchAck(ack: FileWire.BatchAck) = events.share.onFileBatchAck(ack)
        override fun onFileResult(result: FileWire.FileResult) = events.share.onFileResult(result)
        override fun onViewerGrant(grant: ViewerGrant) = events.share.onViewerGrant(grant)
        override fun onFollowCapability(enabled: Boolean) = events.onFollowCapability(enabled)
        override fun onFollowState(follow: Boolean) = events.onFollowState(follow)
        override fun onMonitorPreview(picture: MonitorPreviews.Picture) = events.onMonitorPreview(picture.jpeg)
        override fun onMonitorPreviewEnd() = events.onMonitorPreview(null)
    }
}

internal class RealStreamPort(
    private val session: Session,
    override val input: InputSink,
    private val config: ServerConfig,
    private val prefs: Prefs,
) : StreamPort {
    override val ctl get() = session.ctl
    override val files = object : FileLink {
        override fun url(epoch: String) = config.fileUrl(epoch)
        override fun send(message: JSONObject) = session.sendFileControl(message)
        override fun mode() = session.fileMode()
    }
    private val latency = LatencyStats {
        BpLog.i(
            "stream.latency",
            if (it.final) "stream latency, session end" else "stream latency",
            fields = mapOf(
                "p50_ms" to it.p50Ms, "p95_ms" to it.p95Ms, "max_ms" to it.maxMs,
                "frames" to it.frames, "dropped" to it.dropped,
            ),
        )
    }

    override fun start() {
        session.decoder.onPresentLatency = { ns -> latency.record(ns, session.decoder.skippedFrames) }
        session.start()
    }

    override fun stop() {
        session.stop()
        session.decoder.onPresentLatency = null
        latency.finish()
    }

    override fun requestMonitor(selector: String) {
        session.requestMonitor(selector)
    }

    override fun setFollow(enabled: Boolean) {
        session.setFollow(enabled)
    }

    override val codecOutdated: Boolean get() = Session.chooseCodec(prefs.codec) != session.preferredCodec

    override fun setGameMode(game: Boolean) {
        session.setStreamMode(game)
    }

    override fun setSoundMuted(muted: Boolean) = session.setSoundMuted(muted)

    override fun denySecurePrompt() {
        session.denySecurePrompt()
    }

    override fun setForeground(place: AppPlace) {
        session.setForeground(place)
        session.setSoundForeground(place == AppPlace.FRONT)
    }

    override fun stats(): StreamStats {
        val d = session.diagnostics
        return StreamStats(d.width, d.height, d.fps, d.kbps, d.rttMs, d.codec, session.decoder.skippedFrames, d.sealed)
    }

    override fun attachSurface(surface: Surface) {
        session.decoder.setSurface(surface)
    }

    override fun detachSurfaceBlocking() = session.decoder.detachSurfaceBlocking()
}
