package app.iruist

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.SurfaceTexture
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import kotlin.math.roundToInt

/** `fp`: SHA-256 of the PC's TLS key as announced over mDNS, used until a pairing saves its own. */
data class Host(val name: String, val address: String, val port: Int, val usb: Boolean, val fp: String? = null)

data class Status(
    val phase: Phase = Phase.Idle,
    val host: Host? = null,
    val message: String? = null,
)

enum class Phase { Idle, Connecting, Live, Reconnecting, Pairing }

/** Preview geometry for the UI overlay. */
data class PreviewInfo(val width: Int = 1920, val height: Int = 1080, val rotation: Int = 0, val front: Boolean = false)

/**
 * The streaming pipeline. One instance per process; the foreground service keeps
 * the process alive, the UI only observes and sends changes.
 * All pipeline mutations run on [handler].
 */
object Engine {
    private const val TAG = "IruistEngine"
    private const val STANDBY_FPS = 10
    private const val STANDBY_KBPS = 800
    private lateinit var app: Context
    private val thread = HandlerThread("engine").apply { start() }
    val handler = Handler(thread.looper)
    private lateinit var camera: CameraEngine

    private val _state = MutableStateFlow(JSONObject())
    val state: StateFlow<JSONObject> = _state
    private val _caps = MutableStateFlow<JSONObject?>(null)
    val caps: StateFlow<JSONObject?> = _caps
    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status
    private val _stats = MutableStateFlow<JSONObject?>(null)
    val stats: StateFlow<JSONObject?> = _stats
    private val _preview = MutableStateFlow(PreviewInfo())
    val preview: StateFlow<PreviewInfo> = _preview

    private var link: Link? = null
    private var encoder: Encoder? = null
    private val audio = AudioEngine(::onAudio)
    private var applied = JSONObject()
    private var previewTexture: SurfaceTexture? = null
    private var displayRotation = 90
    private var started = false

    @Volatile private var needKey = true
    @Volatile private var lastKeyRequest = 0L
    @Volatile private var sentFrames = 0
    @Volatile private var droppedFrames = 0
    @Volatile private var sentCodec: String? = null
    private var packet = ByteArray(512 * 1024)
    private val audioPacket = ByteArray(13 + 960)

    fun init(context: Context) {
        Pairs.init(context)
        if (::app.isInitialized) return
        app = context.applicationContext
        camera = CameraEngine(app, handler)
        camera.onError = { msg ->
            _status.value = _status.value.copy(message = "$msg. Retrying")
            scheduleRestart(2000)
        }
        camera.onStarted = { _status.value = _status.value.copy(message = null); requestKeyframe() }
        camera.onFace = { f ->
            val v: Any = f?.let { org.json.JSONArray(it.map { x -> (x * 1000).roundToInt() / 1000.0 }) } ?: JSONObject.NULL
            link?.sendText(JSONObject().put("t", "face").put("v", v))
        }
    }

    val lenses get() = camera.lenses

    private var restartPending = false

    /** Rebuilds camera + encoder after a failure (camera taken by another app, codec crash). */
    private fun scheduleRestart(delayMs: Long) {
        if (restartPending) return
        restartPending = true
        handler.postDelayed({
            restartPending = false
            if (started) startPipeline(fromState = true)
        }, delayMs)
    }

    // ---------- connection ----------

    /** Set when the user (or the PC) chose to disconnect: auto-connect stays off until the next manual connect. */
    @Volatile var userStopped = false
        private set

    fun connect(host: Host, why: String = "connect") = handler.post {
        userStopped = false
        if (link?.isOpen == true) noteDrop("app reconnected: $why")
        disconnectNow()
        _status.value = Status(Phase.Connecting, host)
        openLink(host, why)
        if (!started) startPipeline(fromState = false)
        startService()
        watchNetwork()
    }

    /** Pair with the code from the PC's QR code, pinned to the key it carried. */
    fun connectWithCode(host: Host, code: String) {
        Pairs.forget(host.name)
        pairCode = code.filter { it.isDigit() }
        connect(host)
    }

    /** Same PC found at a new address (sleep, DHCP, other Wi-Fi): move the link, keep the camera. */
    fun retarget(host: Host) = handler.post {
        val cur = _status.value.host ?: return@post
        if (cur == host || link == null) return@post
        Log.i(TAG, "PC moved: ${cur.address} -> ${host.address}")
        link?.close()
        _status.value = _status.value.copy(phase = Phase.Connecting, host = host)
        openLink(host, "PC moved")
    }

    /** When was the link last lost (elapsedRealtime ms), 0 while connected. */
    @Volatile var lostAt = 0L
        private set

    /** Code typed on the pairing screen; sent until the PC answers with a token. */
    @Volatile private var pairCode: String? = null

    /** The user typed the code shown on the PC. */
    fun pair(code: String) = handler.post {
        val host = _status.value.host ?: return@post
        // A new pairing replaces the old one (also after the PC's key changed).
        Pairs.forget(host.name)
        pairCode = code.filter { it.isDigit() }
        _status.value = _status.value.copy(phase = Phase.Connecting, message = null)
        openLink(host, "pairing")
    }

    /** What discovery last listed, for the report. */
    @Volatile var lastHosts: List<Host> = emptyList()

    /** The last connection error, technical and with addresses cut short, for the report. */
    @Volatile var lastError: String? = null
        private set

    /** The last connection-failure text shown, cleared once the link is up. */
    private var linkMessage: String? = null

    /** Why the PC could not be reached, in words that point at the fix. Null: say nothing. */
    private fun failureReason(host: Host, t: Throwable, httpCode: Int?): String? {
        if (host.usb) return null // The cable tunnel comes and goes; Wi-Fi takes over.
        val text = generateSequence(t) { it.cause }.joinToString(" ") { "${it.javaClass.simpleName} ${it.message}" }
        return when {
            httpCode != null -> tr("{0} turned the connection down ({1}).", host.name, httpCode.toString())
            "ECONNREFUSED" in text || "Connection refused" in text -> tr("{0} refused the connection. Is Iruist running on the PC?", host.name)
            "ENETUNREACH" in text || "EHOSTUNREACH" in text || t is java.net.NoRouteToHostException ->
                tr("This phone has no route to {0}. Join the same Wi-Fi as the PC.", host.name)
            t is java.net.SocketTimeoutException || "ETIMEDOUT" in text || "timeout" in text.lowercase() ->
                tr("{0} does not answer. In Iruist on the PC, allow phones if it asks, and check both are on the same Wi-Fi.", host.name)
            t is javax.net.ssl.SSLException -> tr("The secure connection to {0} failed.", host.name)
            else -> null
        }
    }

    /** The last few times a link ended, newest last, for the report. */
    val drops: List<String> get() = synchronized(dropLog) { dropLog.toList() }
    private val dropLog = ArrayDeque<String>()

    private fun noteDrop(why: String) {
        val line = java.text.SimpleDateFormat("HH:mm:ss", java.util.Locale.US).format(java.util.Date()) + " " +
            why.replace(Regex("""(\d+\.\d+\.\d+)\.\d+"""), "$1.x")
        Log.i(TAG, "link ended: $line")
        synchronized(dropLog) {
            dropLog.addLast(line); while (dropLog.size > 5) dropLog.removeFirst()
            unsentDrops.addLast(line); while (unsentDrops.size > 20) unsentDrops.removeFirst()
        }
    }

    /** Drops the PC has not heard about yet: sent once the link is back, for its log and bug report. */
    private val unsentDrops = ArrayDeque<String>()

    private fun openLink(host: Host, why: String) {
        // Also called while a link is up: say so, it ends that link.
        if (link?.isOpen == true) noteDrop("app opened a new link ($why)")
        link?.close()
        val name = URLEncoder.encode(Build.MODEL ?: "Android", "UTF-8")
        // USB rides the adb tunnel (trusted, plain). Wi-Fi is TLS, paired and pinned.
        val tls = !host.usb
        val url = {
            val q = StringBuilder("role=phone&name=$name")
            if (tls) {
                Pairs.token(host.name)?.let { q.append("&token=").append(it) }
                pairCode?.let { q.append("&code=").append(it) }
            }
            "${if (tls) "wss" else "ws"}://${host.address}:${host.port}/ws?$q"
        }
        link = Link(url, object : Link.Listener {
            override fun onPinMismatch() {
                handler.post {
                    link = null
                    _status.value = _status.value.copy(
                        phase = Phase.Pairing,
                        message = tr("This PC's security key changed. If Iruist was reinstalled there, enter its new code. If not, someone may be pretending to be your PC."),
                    )
                }
            }
            override fun onOpen() {
                handler.post {
                    if (_status.value.message != null && _status.value.message == linkMessage) _status.value = _status.value.copy(message = null)
                    linkMessage = null
                    if (link != null && _status.value.phase != Phase.Pairing) { lostAt = 0; onLinkOpen() }
                }
            }
            override fun onClosed() {
                handler.post {
                    // The PC closes the socket right after need_code: keep the code dialog up.
                    if (link == null || _status.value.phase == Phase.Pairing) return@post
                    if (lostAt == 0L) lostAt = android.os.SystemClock.elapsedRealtime()
                    _status.value = _status.value.copy(phase = Phase.Reconnecting)
                    needKey = true
                }
            }
            override fun onMessage(m: JSONObject) { handler.post { handleMessage(m) } }
            override fun onDropped(why: String) = noteDrop(why)
            override fun onAttemptFailed(t: Throwable, httpCode: Int?) {
                lastError = ("${if (host.usb) "USB" else "Wi-Fi"}: ${t.javaClass.simpleName}: ${t.message}" + (httpCode?.let { " (HTTP $it)" } ?: ""))
                    .replace(Regex("""(\d+\.\d+\.\d+)\.\d+"""), "$1.x")
                val why = failureReason(host, t, httpCode) ?: return
                handler.post {
                    if (link == null || _status.value.phase == Phase.Pairing || _status.value.phase == Phase.Live) return@post
                    linkMessage = why
                    _status.value = _status.value.copy(message = why)
                }
            }
        }, tls = tls, pin = if (tls) Pairs.pin(host.name) ?: host.fp else null).also { it.start() }
    }

    private var netCallback: android.net.ConnectivityManager.NetworkCallback? = null

    /** Retry right away when Wi-Fi comes back or changes. */
    private fun watchNetwork() {
        if (netCallback != null) return
        val cm = app.getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val cb = object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) { link?.retryNow() }
            override fun onLinkPropertiesChanged(network: android.net.Network, lp: android.net.LinkProperties) { link?.retryNow() }
        }
        runCatching { cm.registerDefaultNetworkCallback(cb); netCallback = cb }
    }

    fun disconnect() = handler.post { userStopped = true; disconnectNow(); stopService() }

    private fun disconnectNow() {
        link?.close()
        link = null
        audio.stop()
        camera.close()
        encoder?.release()
        encoder = null
        watchTilt(false)
        started = false
        applied = JSONObject()
        _status.value = Status()
        _stats.value = null
    }

    private fun onLinkOpen() {
        java.io.File(app.filesDir, "crash.txt").takeIf { it.exists() }?.let { f ->
            if (link?.sendText(JSONObject().put("t", "crash").put("v", f.readText().take(16000))) == true) {
                // Sent; kept under another name for the phone's own report.
                f.renameTo(java.io.File(app.filesDir, "last_crash.txt"))
            }
        }
        synchronized(dropLog) {
            if (unsentDrops.isNotEmpty() && link?.sendText(JSONObject().put("t", "drops").put("v", org.json.JSONArray(unsentDrops.toList()))) == true) {
                unsentDrops.clear()
            }
        }
        _status.value = _status.value.copy(phase = Phase.Live)
        sentCodec = null
        needKey = true
        // Each connection starts at full quality; the PC asks for standby again if needed.
        if (standby) {
            standby = false
            abrKbps = 0
            if (started) camera.update(captureParams())
        }
        sendCaps()
        requestKeyframe()
    }

    private fun handleMessage(m: JSONObject) {
        when (m.optString("t")) {
            "state" -> m.optJSONObject("v")?.let { applyState(it, remote = true) }
            // Keep sending frames: dropping them here breaks the reference chain and the
            // receiver would fail again and ask for another keyframe (a stutter loop).
            "kf" -> requestKeyframe()
            // No app uses the camera and no PC window shows video: idle at a low rate.
            "standby" -> {
                val on = m.optBoolean("v")
                if (on != standby) {
                    standby = on
                    Log.i(TAG, "standby $on")
                    if (started) camera.update(captureParams())
                    // Waking up: straight back to the full bitrate, not the slow climb.
                    if (!on) abrKbps = 0
                    link?.let { adaptBitrate(it, lastThermal) }
                    encoder?.setBitrate(abrKbps.coerceAtLeast(300))
                    if (!on) requestKeyframe()
                }
            }
            // The PC pressed Disconnect.
            "bye" -> disconnect()
            // Tap to focus/expose from the PC preview (frame coords; negative = back to auto).
            "tap" -> {
                meterX = m.optDouble("x", -1.0).toFloat(); meterY = m.optDouble("y", -1.0).toFloat()
                if (meterX < 0 || meterY < 0) { meterX = -1f; meterY = -1f }
                if (started) camera.update(captureParams())
            }
            "stats" -> _stats.value = m.optJSONObject("v")
            // Wi-Fi and not paired yet (or the token was forgotten on the PC).
            "need_code" -> {
                link?.close()
                link = null
                pairCode = null
                val locked = m.optInt("locked", 0)
                _status.value = _status.value.copy(
                    phase = Phase.Pairing,
                    message = when {
                        locked > 0 -> tr("Too many wrong codes. Wait {0} s, then enter the new code shown on the PC.", locked)
                        m.optBoolean("bad") -> tr("Wrong code. Check the code in Iruist on the PC.")
                        else -> null
                    },
                )
            }
            "paired" -> {
                val host = _status.value.host
                if (host != null) Pairs.save(host.name, m.optString("token"), link?.seenFp ?: m.optString("fp").ifEmpty { null })
                pairCode = null
            }
        }
    }

    // ---------- state ----------

    /** Local change from this phone's UI. */
    fun set(patch: Map<String, Any?>) = handler.post {
        val next = JSONObject(_state.value.toString())
        val v = JSONObject()
        for ((k, value) in patch) {
            val j = value ?: JSONObject.NULL
            next.put(k, j); v.put(k, j)
        }
        applyState(next, remote = false)
        link?.sendText(JSONObject().put("t", "set").put("v", v))
    }

    private fun applyState(next: JSONObject, remote: Boolean) {
        // The desktop starts without a lens: keep the one this phone already opened.
        val local = applied.optString("deviceId")
        if (remote && started && local.isNotEmpty() && local != "null" &&
            (next.isNull("deviceId") || next.optString("deviceId").isEmpty())
        ) {
            next.put("deviceId", local)
            link?.sendText(JSONObject().put("t", "set").put("v", JSONObject().put("deviceId", local)))
        }
        _state.value = next
        if (!started) return
        fun changed(vararg ks: String) = ks.any { applied.opt(it)?.toString() != next.opt(it)?.toString() }
        val restart = changed("deviceId", "width", "height", "fps")
        val micMode = changed("noise")
        val bitrate = changed("bitrate")
        val mic = changed("mic")
        val upright = changed("upright")
        applied = JSONObject(next.toString())
        if (upright) onUprightChanged()
        if (restart) {
            meterX = -1f; meterY = -1f
            startPipeline(fromState = true)
            return
        }
        if (bitrate) { abrKbps = next.optInt("bitrate", 8000); encoder?.setBitrate(abrKbps) }
        if (micMode && audio.isRunning) audio.stop()
        if (mic || micMode) syncAudio()
        camera.update(captureParams())
    }

    @Volatile private var meterX = -1f
    @Volatile private var meterY = -1f

    private fun captureParams(): CaptureParams {
        val s = _state.value
        // Standby: nobody watches on the PC, so a low rate keeps the phone cool.
        val fps = s.optInt("fps", 30).let { if (standby) minOf(it, STANDBY_FPS) else it }
        val step = currentLens()?.chars?.get(android.hardware.camera2.CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)?.toFloat() ?: 1f
        return CaptureParams(
            fps = fps,
            zoom = if (s.isNull("zoom")) null else s.optDouble("zoom", 1.0).toFloat(),
            torch = s.optBoolean("torch"),
            evIndex = if (step > 0) (s.optDouble("ev", 0.0) / step).roundToInt() else 0,
            aeLock = s.optBoolean("aeLock"),
            iso = s.optDouble("iso", 0.0).roundToInt(),
            shutterNs = CameraEngine.shutterNs(s.optDouble("shutter", 0.0)),
            focusManual = s.optString("focus") == "manual",
            focusDiopters = s.optDouble("focusDistance", 0.0).toFloat(),
            awbMode = if (s.optString("wb") == "manual") CameraEngine.awbForKelvin(s.optInt("kelvin", 5500))
            else android.hardware.camera2.CameraMetadata.CONTROL_AWB_MODE_AUTO,
            antibanding = CameraEngine.ANTIBANDING[s.optString("flicker", "auto")] ?: CameraEngine.ANTIBANDING.getValue("auto"),
            ois = s.optBoolean("ois", true),
            eis = s.optBoolean("eis", false),
            noiseReduction = CameraEngine.QUALITY[s.optString("nr", "fast")] ?: 1,
            edge = CameraEngine.QUALITY[s.optString("sharp", "fast")] ?: 1,
            fpsLock = s.optBoolean("fpsLock", true),
            meterX = meterX, meterY = meterY,
            faces = s.optBoolean("autoframe", false),
        )
    }

    private fun currentLens(): Lens? = camera.lens(_state.value.optString("deviceId").takeIf { it.isNotEmpty() && it != "null" })

    /** (Re)open camera + encoder for the current lens and mode, correcting unsupported values. */
    private fun startPipeline(fromState: Boolean) {
        abrKbps = 0; goodSeconds = 0
        val s = _state.value
        val lens = currentLens() ?: camera.defaultLens() ?: run {
            _status.value = _status.value.copy(message = tr("No camera found")); return
        }
        val modes = camera.modes(lens)
        val want = Mode(s.optInt("width", 1920), s.optInt("height", 1080), s.optInt("fps", 30))
        val mode = modes.firstOrNull { it == want }
            ?: modes.minByOrNull { (if (it.fps == want.fps) 0 else 1_000_000) + kotlin.math.abs(it.w * it.h - want.w * want.h) / 1000 }
            ?: Mode(1280, 720, 30)
        val fixes = mutableMapOf<String, Any?>()
        if (lens.id != s.optString("deviceId")) fixes["deviceId"] = lens.id
        if (mode != want) { fixes["width"] = mode.w; fixes["height"] = mode.h; fixes["fps"] = mode.fps }

        camera.close()
        encoder?.release()
        val bitrate = s.optInt("bitrate", 8000).coerceIn(500, maxBitrate(mode))
        encoder = try {
            Encoder(mode.w, mode.h, mode.fps, bitrate, ::onEncoded)
        } catch (e: Exception) {
            Log.w(TAG, "encoder", e)
            _status.value = _status.value.copy(message = tr("Video encoder unavailable for {0}", "${mode.h}p${mode.fps}"))
            null
        }
        val enc = encoder ?: return
        enc.onFatal = { handler.post { scheduleRestart(500) } }
        started = true
        needKey = true
        val previousLens = applied.optString("deviceId")
        applied = JSONObject(s.toString())
        fixes.forEach { (k, v) -> applied.put(k, v ?: JSONObject.NULL) }
        _preview.value = PreviewInfo(mode.w, mode.h, rotationFor(lens), lens.front)
        watchTilt(true)
        camera.open(lens, mode, enc.inputSurface, previewTexture, captureParams().copy(fps = mode.fps))
        syncAudio()
        sendCaps(lens)
        if (fixes.isNotEmpty()) set(fixes)
        if (lens.id != previousLens) autoRotate(lens)
    }

    /** Stream rotation follows the phone only while "Keep upright" is on. */
    private fun onUprightChanged() { currentLens()?.let { autoRotate(it) } }

    private fun maxBitrate(m: Mode) = when {
        m.w >= 3840 -> if (m.fps > 30) 80_000 else 60_000
        m.w >= 2560 -> 50_000
        else -> if (m.fps > 30) 40_000 else 30_000
    }

    private fun sendCaps(lens: Lens? = currentLens()) {
        val l = lens ?: return
        val m = Mode(applied.optInt("width", 1920), applied.optInt("height", 1080), applied.optInt("fps", 30))
        val caps = camera.capsJson(l, maxBitrate(m))
        _caps.value = caps
        link?.sendText(JSONObject().put("t", "caps").put("v", caps))
    }

    // ---------- orientation ----------

    private fun rotationFor(l: Lens, display: Int = displayRotation): Int =
        if (l.front) (l.sensorOrientation + display) % 360 else (l.sensorOrientation - display + 360) % 360

    /**
     * How the phone is held, from gravity, as the display rotation that would match it
     * (0, 90, 180, 270); -1 until known. The app itself stays in landscape, so the display
     * cannot say when the phone stands upright or the screen is off.
     */
    private var heldRotation = -1
    private var tiltQuadrant = -1
    private val tilt by lazy {
        object : android.view.OrientationEventListener(app) {
            override fun onOrientationChanged(o: Int) {
                if (o != ORIENTATION_UNKNOWN) handler.post { onTilt(o) }
            }
        }
    }

    /** Snap to the nearest quarter turn, only once 15 degrees past the halfway line. */
    private fun onTilt(deg: Int) {
        val q = ((deg + 45) / 90 % 4) * 90
        if (q == tiltQuadrant) return
        val off = kotlin.math.abs(((deg - q + 540) % 360) - 180)
        if (tiltQuadrant >= 0 && off > 30) return
        tiltQuadrant = q
        // Device turned clockwise by q = display rotated the other way.
        heldRotation = (360 - q) % 360
        currentLens()?.let { autoRotate(it) }
    }

    private fun watchTilt(on: Boolean) {
        runCatching { if (on && tilt.canDetectOrientation()) tilt.enable() else tilt.disable() }
        if (!on) { tiltQuadrant = -1; heldRotation = -1 }
    }

    /** Called by the activity with the display rotation in degrees (90 or 270 in landscape). */
    fun onDisplayRotation(deg: Int) = handler.post {
        if (deg == displayRotation) return@post
        displayRotation = deg
        currentLens()?.let {
            _preview.value = _preview.value.copy(rotation = rotationFor(it))
            autoRotate(it)
        }
    }

    private fun autoRotate(l: Lens) {
        // "Keep upright" off: the rotation is whatever was set by hand.
        if (!_state.value.optBoolean("upright", true)) return
        val rot = rotationFor(l, if (heldRotation >= 0) heldRotation else displayRotation)
        if (_state.value.optInt("rot", 0) != rot) set(mapOf("rot" to rot))
    }

    // ---------- preview ----------

    fun setPreview(texture: SurfaceTexture?) = handler.post {
        previewTexture = texture
        if (started) camera.setPreview(texture)
    }

    // ---------- media ----------

    fun requestKeyframe() {
        val now = System.currentTimeMillis()
        if (now - lastKeyRequest < 250) return
        lastKeyRequest = now
        encoder?.requestKeyframe()
    }

    /** Encoder thread. Drops encoded frames only up to the next keyframe, so the stream never corrupts. */
    private fun onEncoded(data: ByteArray, len: Int, key: Boolean, ptsUs: Long) {
        val l = link
        if (l == null || !l.isOpen) { needKey = true; return }
        val enc = encoder ?: return
        if (enc.codecString != sentCodec) {
            sentCodec = enc.codecString
            l.sendText(JSONObject().put("t", "codec").put("v", enc.codecString))
        }
        val budget = (_state.value.optInt("bitrate", 8000) * 1000L / 8 / 4).coerceAtLeast(256 * 1024)
        if (l.queued() > budget) {
            needKey = true; droppedFrames++; requestKeyframe(); return
        }
        if (needKey && !key) { droppedFrames++; requestKeyframe(); return }
        if (key) needKey = false
        val capture = if (camera.timestampRealtime && ptsUs > 0) ptsUs else nowUs()
        val total = 10 + len
        if (packet.size < total) packet = ByteArray(total + total / 2)
        packet[0] = 1
        packet[1] = if (key) 1 else 0
        putLong(packet, 2, l.serverUs(capture))
        System.arraycopy(data, 0, packet, 10, len)
        if (l.sendBin(packet, total)) sentFrames++ else needKey = true
    }

    private fun onAudio(pcm: ByteArray, len: Int, rate: Int, captureUs: Long) {
        val l = link ?: return
        if (!l.isOpen || !_state.value.optBoolean("mic", true)) return
        val p = audioPacket
        p[0] = 2
        p[1] = (rate ushr 24).toByte(); p[2] = (rate ushr 16).toByte(); p[3] = (rate ushr 8).toByte(); p[4] = rate.toByte()
        putLong(p, 5, l.serverUs(captureUs))
        System.arraycopy(pcm, 0, p, 13, len)
        l.sendBin(p, 13 + len)
    }

    private fun putLong(b: ByteArray, off: Int, v: Long) {
        for (i in 0 until 8) b[off + i] = (v ushr (56 - 8 * i)).toByte()
    }

    private fun syncAudio() {
        val want = started && _state.value.optBoolean("mic", true)
        if (want && !audio.isRunning) audio.start(_state.value.optBoolean("noise", true))
        if (!want && audio.isRunning) audio.stop()
    }

    // ---------- adaptive bitrate ----------

    /** Bitrate the encoder runs at now (kbps); the user's setting is the ceiling. */
    @Volatile private var abrKbps = 0
    /** Set by the PC while nothing watches the video. */
    @Volatile private var standby = false
    @Volatile private var lastThermal = 0
    private var goodSeconds = 0

    /**
     * Once a second: back off 30% when frames were dropped or the send queue grows (weak Wi-Fi),
     * climb 15% after 5 calm seconds. A hot phone (thermal SEVERE+) is capped lower to cool down.
     */
    private fun adaptBitrate(l: Link, thermal: Int) {
        val enc = encoder ?: return
        val s = _state.value
        val target = s.optInt("bitrate", 8000)
        val cap = when {
            thermal >= PowerManager.THERMAL_STATUS_CRITICAL -> target * 4 / 10
            thermal >= PowerManager.THERMAL_STATUS_SEVERE -> target * 6 / 10
            else -> target
        }.let { if (standby) minOf(it, STANDBY_KBPS) else it }
        if (abrKbps <= 0) abrKbps = cap
        val next = if (!s.optBoolean("abr", true)) cap else {
            val budget = target * 1000L / 8 / 8
            val congested = droppedFrames > 0 || l.queued() > budget
            if (congested) { goodSeconds = 0; (abrKbps * 7 / 10).coerceAtLeast(target / 4) }
            else if (++goodSeconds >= 5) { goodSeconds = 0; (abrKbps * 115 / 100).coerceAtMost(cap) }
            else abrKbps.coerceAtMost(cap)
        }.coerceIn(300, cap.coerceAtLeast(300))
        if (next != abrKbps) {
            abrKbps = next
            enc.setBitrate(next)
        }
    }

    // ---------- stats ----------

    private val statsTask = object : Runnable {
        override fun run() {
            val l = link
            if (l != null && l.isOpen) {
                val battery = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
                val level = battery?.let { it.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) * 100 / it.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1) }
                val plugged = (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
                val temp = (battery?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0) / 10.0
                val thermal = app.getSystemService(PowerManager::class.java)?.currentThermalStatus ?: 0
                lastThermal = thermal
                val enc = encoder
                // Wi-Fi signal for the PC's diagnostics; the network name is never read.
                @Suppress("DEPRECATION")
                val wifi = runCatching { app.applicationContext.getSystemService(android.net.wifi.WifiManager::class.java)?.connectionInfo }.getOrNull()
                    ?.takeIf { it.frequency > 0 && it.rssi > -127 }
                adaptBitrate(l, thermal)
                l.sendText(JSONObject().put("t", "pstats").put("v", JSONObject()
                    .put("encFps", sentFrames).put("dropped", droppedFrames)
                    .put("codec", enc?.codecString).put("w", enc?.width).put("h", enc?.height)
                    .put("hw", if (enc?.hardware == true) "prefer-hardware" else "software")
                    .put("battery", level).put("charging", plugged).put("tempC", temp).put("thermal", thermal)
                    .put("rtt", l.rttMs.toDouble()).put("kbps", abrKbps)
                    .put("standby", standby)
                    .put("rssi", wifi?.rssi).put("freq", wifi?.frequency).put("wifiMbps", wifi?.linkSpeed)))
            }
            sentFrames = 0
            droppedFrames = 0
            handler.postDelayed(this, 1000)
        }
    }

    init { handler.postDelayed(statsTask, 1000) }

    // ---------- service ----------

    private fun startService() {
        val i = Intent(app, StreamService::class.java)
        runCatching { app.startForegroundService(i) }.onFailure { Log.w(TAG, "foreground service", it) }
    }

    private fun stopService() {
        app.stopService(Intent(app, StreamService::class.java))
    }

    fun presets(): JSONArray = _state.value.optJSONArray("presets") ?: JSONArray()
}
