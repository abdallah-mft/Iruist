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

data class Host(val name: String, val address: String, val port: Int, val usb: Boolean)

data class Status(
    val phase: Phase = Phase.Idle,
    val host: Host? = null,
    val message: String? = null,
)

enum class Phase { Idle, Connecting, Live, Reconnecting }

/** Preview geometry for the UI overlay. */
data class PreviewInfo(val width: Int = 1920, val height: Int = 1080, val rotation: Int = 0, val front: Boolean = false)

/**
 * The streaming pipeline. One instance per process; the foreground service keeps
 * the process alive, the UI only observes and sends changes.
 * All pipeline mutations run on [handler].
 */
object Engine {
    private const val TAG = "IruistEngine"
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
        if (::app.isInitialized) return
        app = context.applicationContext
        camera = CameraEngine(app, handler)
        camera.onError = { msg ->
            _status.value = _status.value.copy(message = "$msg. Retrying")
            scheduleRestart(2000)
        }
        camera.onStarted = { _status.value = _status.value.copy(message = null); requestKeyframe() }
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

    fun connect(host: Host) = handler.post {
        userStopped = false
        disconnectNow()
        _status.value = Status(Phase.Connecting, host)
        val name = URLEncoder.encode(Build.MODEL ?: "Android", "UTF-8")
        link = Link("ws://${host.address}:${host.port}/ws?role=phone&name=$name", object : Link.Listener {
            override fun onOpen() { handler.post { onLinkOpen() } }
            override fun onClosed() {
                handler.post {
                    _status.value = _status.value.copy(phase = Phase.Reconnecting)
                    needKey = true
                }
            }
            override fun onMessage(m: JSONObject) { handler.post { handleMessage(m) } }
        }).also { it.start() }
        if (!started) startPipeline(fromState = false)
        startService()
    }

    fun disconnect() = handler.post { userStopped = true; disconnectNow(); stopService() }

    private fun disconnectNow() {
        link?.close()
        link = null
        audio.stop()
        camera.close()
        encoder?.release()
        encoder = null
        started = false
        applied = JSONObject()
        _status.value = Status()
        _stats.value = null
    }

    private fun onLinkOpen() {
        _status.value = _status.value.copy(phase = Phase.Live)
        sentCodec = null
        needKey = true
        sendCaps()
        requestKeyframe()
    }

    private fun handleMessage(m: JSONObject) {
        when (m.optString("t")) {
            "state" -> m.optJSONObject("v")?.let { applyState(it, remote = true) }
            // Keep sending frames: dropping them here breaks the reference chain and the
            // receiver would fail again and ask for another keyframe (a stutter loop).
            "kf" -> requestKeyframe()
            // The PC pressed Disconnect.
            "bye" -> disconnect()
            "stats" -> _stats.value = m.optJSONObject("v")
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
        applied = JSONObject(next.toString())
        if (restart) {
            startPipeline(fromState = true)
            return
        }
        if (bitrate) encoder?.setBitrate(next.optInt("bitrate", 8000))
        if (micMode && audio.isRunning) audio.stop()
        if (mic || micMode) syncAudio()
        camera.update(captureParams())
    }

    private fun captureParams(): CaptureParams {
        val s = _state.value
        val fps = s.optInt("fps", 30)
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
        )
    }

    private fun currentLens(): Lens? = camera.lens(_state.value.optString("deviceId").takeIf { it.isNotEmpty() && it != "null" })

    /** (Re)open camera + encoder for the current lens and mode, correcting unsupported values. */
    private fun startPipeline(fromState: Boolean) {
        val s = _state.value
        val lens = currentLens() ?: camera.defaultLens() ?: run {
            _status.value = _status.value.copy(message = "No camera found"); return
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
            _status.value = _status.value.copy(message = "Video encoder unavailable for ${mode.h}p${mode.fps}")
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
        camera.open(lens, mode, enc.inputSurface, previewTexture, captureParams().copy(fps = mode.fps))
        syncAudio()
        sendCaps(lens)
        if (fixes.isNotEmpty()) set(fixes)
        if (lens.id != previousLens) autoRotate(lens)
    }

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

    private fun rotationFor(l: Lens): Int =
        if (l.front) (l.sensorOrientation + displayRotation) % 360 else (l.sensorOrientation - displayRotation + 360) % 360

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
        val rot = rotationFor(l)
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
                val enc = encoder
                l.sendText(JSONObject().put("t", "pstats").put("v", JSONObject()
                    .put("encFps", sentFrames).put("dropped", droppedFrames)
                    .put("codec", enc?.codecString).put("w", enc?.width).put("h", enc?.height)
                    .put("hw", if (enc?.hardware == true) "prefer-hardware" else "software")
                    .put("battery", level).put("charging", plugged).put("tempC", temp).put("thermal", thermal)
                    .put("rtt", l.rttMs.toDouble())))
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
