package app.iruist

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.hardware.camera2.params.MeteringRectangle
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.MediaCodec
import android.os.Build
import android.os.Handler
import android.util.Log
import android.util.Range
import android.util.Size
import android.view.Surface
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executor
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.roundToLong

data class Lens(
    val id: String,
    val label: String,
    val front: Boolean,
    val sensorOrientation: Int,
    val chars: CameraCharacteristics,
)

data class Mode(val w: Int, val h: Int, val fps: Int)

/** Everything a capture request needs, derived from the shared state. */
data class CaptureParams(
    val fps: Int = 30,
    val zoom: Float? = null,
    val torch: Boolean = false,
    val evIndex: Int = 0,
    val aeLock: Boolean = false,
    val iso: Int = 0,
    val shutterNs: Long = 0,
    val focusManual: Boolean = false,
    val focusDiopters: Float = 0f,
    val awbMode: Int = CameraMetadata.CONTROL_AWB_MODE_AUTO,
    /** CONTROL_AE_ANTIBANDING_MODE_*: stops flicker under 50/60 Hz lights. */
    val antibanding: Int = CameraMetadata.CONTROL_AE_ANTIBANDING_MODE_AUTO,
    val ois: Boolean = true,
    val eis: Boolean = false,
    val noiseReduction: Int = CameraMetadata.NOISE_REDUCTION_MODE_FAST,
    val edge: Int = CameraMetadata.EDGE_MODE_FAST,
    /** Keep the full frame rate; false lets AE lower it in dim light for a brighter image. */
    val fpsLock: Boolean = true,
    /** Tap-to-focus/expose point in frame coordinates (0..1), null = whole frame. */
    val meterX: Float = -1f,
    val meterY: Float = -1f,
    /** Run the camera's face detector (for auto-framing). */
    val faces: Boolean = false,
)

class CameraEngine(private val ctx: Context, private val handler: Handler) {
    private val manager = ctx.getSystemService(CameraManager::class.java)
    private val executor = Executor { handler.post(it) }

    val lenses: List<Lens> by lazy { enumerate() }

    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var lens: Lens? = null
    private var encoderSurface: Surface? = null
    private var previewTexture: SurfaceTexture? = null
    private var previewSurface: Surface? = null
    private var params = CaptureParams()
    private var mode = Mode(1920, 1080, 30)
    private var openToken = 0

    @Volatile var lastIso = 400
        private set
    @Volatile var lastExposureNs = 16_000_000L
        private set
    @Volatile var timestampRealtime = false
        private set
    var onError: (String) -> Unit = {}
    var onStarted: () -> Unit = {}

    // ---------- lenses & modes ----------

    private fun enumerate(): List<Lens> {
        val raw = manager.cameraIdList.mapNotNull { id ->
            val c = runCatching { manager.getCameraCharacteristics(id) }.getOrNull() ?: return@mapNotNull null
            val caps = c.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: intArrayOf()
            if (CameraMetadata.REQUEST_AVAILABLE_CAPABILITIES_BACKWARD_COMPATIBLE !in caps) return@mapNotNull null
            Triple(id, c, equivalentFocal(c))
        }
        val main = raw.filter { it.second.get(CameraCharacteristics.LENS_FACING) == CameraMetadata.LENS_FACING_BACK }
            .minByOrNull { abs(it.third - 26f) }?.third ?: 26f
        val used = mutableMapOf<String, Int>()
        return raw.map { (id, c, eq) ->
            val front = c.get(CameraCharacteristics.LENS_FACING) == CameraMetadata.LENS_FACING_FRONT
            var label = when {
                front -> "Front"
                eq < 20f -> "Ultrawide"
                eq > 40f -> "Tele ${"%.0f".format(eq / main)}x"
                else -> "Wide"
            }
            val n = (used[label] ?: 0) + 1
            used[label] = n
            if (n > 1) label = "$label $n"
            Lens(id, label, front, c.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90, c)
        }.sortedBy { if (it.front) 1 else 0 }
    }

    private fun equivalentFocal(c: CameraCharacteristics): Float {
        val f = c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull() ?: return 26f
        val s = c.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE) ?: return 26f
        val diag = hypot(s.width.toDouble(), s.height.toDouble()).toFloat()
        return if (diag > 0) f * 43.27f / diag else 26f
    }

    fun defaultLens(): Lens? = lenses.firstOrNull { !it.front && it.label == "Wide" } ?: lenses.firstOrNull { !it.front } ?: lenses.firstOrNull()
    fun lens(id: String?): Lens? = lenses.firstOrNull { it.id == id }

    fun modes(l: Lens): List<Mode> {
        val map = l.chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: return emptyList()
        val sizes = map.getOutputSizes(MediaCodec::class.java)?.toSet() ?: emptySet()
        val ranges = l.chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES) ?: emptyArray()
        return CANDIDATES.filter { m ->
            val size = Size(m.w, m.h)
            val minFrame = runCatching { map.getOutputMinFrameDuration(MediaCodec::class.java, size) }.getOrDefault(0L)
            size in sizes && ranges.any { it.upper >= m.fps } &&
                (minFrame == 0L || minFrame <= 1_000_000_000L / m.fps + 500_000L) &&
                Encoder.supports(m.w, m.h, m.fps)
        }
    }

    /** Largest face as [cx, cy, w, h] in frame coordinates (0..1), or null when none; ~5 per second. */
    var onFace: (FloatArray?) -> Unit = {}
    private var lastFaceAt = 0L

    private fun reportFaces(result: TotalCaptureResult) {
        val now = android.os.SystemClock.elapsedRealtime()
        if (now - lastFaceAt < 200) return
        lastFaceAt = now
        val l = lens ?: return
        val a = l.chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE) ?: return
        val f = result.get(CaptureResult.STATISTICS_FACES)?.filter { it.score >= 30 }?.maxByOrNull { it.bounds.width() * it.bounds.height() }
        if (f == null) { onFace(null); return }
        // Inverse of meterRegion: active-array pixels to the output frame.
        val z = (params.zoom ?: 1f).coerceAtLeast(1f)
        val fw = a.width() / z; val fh = a.height() / z
        val aspect = outW.toFloat() / outH
        val (w, h) = if (aspect > fw / fh) fw to fw / aspect else fh * aspect to fh
        val left = a.centerX() - w / 2; val top = a.centerY() - h / 2
        val b = f.bounds
        onFace(floatArrayOf((b.exactCenterX() - left) / w, (b.exactCenterY() - top) / h, b.width() / w, b.height() / h))
    }

    private var triggeredX = -1f
    private var triggeredY = -1f
    private var outW = 1920
    private var outH = 1080

    /**
     * Tap point (frame 0..1) to a rectangle in sensor active-array pixels. The output is the
     * zoomed field of view center-cropped to the output aspect; the region is 12% of it.
     */
    private fun meterRegion(l: Lens, p: CaptureParams): Rect? {
        if (p.meterX < 0) return null
        val a = l.chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE) ?: return null
        val z = (p.zoom ?: 1f).coerceAtLeast(1f)
        val fw = a.width() / z; val fh = a.height() / z
        val aspect = outW.toFloat() / outH
        val (w, h) = if (aspect > fw / fh) fw to fw / aspect else fh * aspect to fh
        val x = a.centerX() - w / 2 + p.meterX.coerceIn(0f, 1f) * w
        val y = a.centerY() - h / 2 + p.meterY.coerceIn(0f, 1f) * h
        val half = w * 0.06f
        return Rect(
            (x - half).roundToInt().coerceIn(a.left, a.right - 1), (y - half).roundToInt().coerceIn(a.top, a.bottom - 1),
            (x + half).roundToInt().coerceIn(a.left + 1, a.right), (y + half).roundToInt().coerceIn(a.top + 1, a.bottom),
        )
    }

    private fun fpsRange(l: Lens, fps: Int, lock: Boolean = true): Range<Int>? {
        val ranges = l.chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES) ?: return null
        // Not locked: the widest range ending at the rate, so AE can slow down in the dark.
        if (!lock) ranges.filter { it.upper == fps }.minByOrNull { it.lower }?.let { return it }
        // Prefer a fixed rate (smooth video); else the closest range that reaches it.
        return ranges.filter { it.upper == fps }.maxByOrNull { it.lower }
            ?: ranges.filter { it.upper >= fps }.minByOrNull { it.upper }
            ?: ranges.maxByOrNull { it.upper }
    }

    fun manualSensor(l: Lens): Boolean =
        CameraMetadata.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR in (l.chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: intArrayOf())

    /** Capabilities in the same shape the web panel expects (exposureTime in 100 us units). */
    fun capsJson(l: Lens, maxBitrateKbps: Int): JSONObject {
        val c = l.chars
        val track = JSONObject()
        zoomRange(l)?.let { r -> if (r.upper > r.lower) track.put("zoom", JSONObject().put("min", r.lower).put("max", r.upper).put("step", 0.1)) }
        if (c.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) track.put("torch", true)
        val ev = c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
        val step = c.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)?.toFloat() ?: 0f
        if (ev != null && step > 0 && ev.upper > ev.lower) {
            track.put("exposureCompensation", JSONObject().put("min", ev.lower * step).put("max", ev.upper * step).put("step", step))
        }
        track.put("exposureMode", JSONArray().put("continuous").put("manual"))
        if (manualSensor(l)) {
            c.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)?.let { track.put("iso", JSONObject().put("min", it.lower).put("max", it.upper)) }
            c.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)?.let {
                val min = (it.lower / 100_000.0).coerceAtLeast(0.1)
                val max = minOf(it.upper, 1_000_000_000L / 15) / 100_000.0
                if (max > min) track.put("exposureTime", JSONObject().put("min", min).put("max", max))
            }
        }
        val minFocus = c.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f
        val afModes = c.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES) ?: intArrayOf()
        if (minFocus > 0 && CameraMetadata.CONTROL_AF_MODE_OFF in afModes) {
            track.put("focusMode", JSONArray().put("continuous").put("manual"))
            track.put("focusDistance", JSONObject().put("min", 0).put("max", minFocus).put("step", 0.05).put("unit", " dpt"))
        }
        val awb = c.get(CameraCharacteristics.CONTROL_AWB_AVAILABLE_MODES) ?: intArrayOf()
        if (awb.size > 2) {
            track.put("whiteBalanceMode", JSONArray().put("continuous").put("manual"))
            track.put("colorTemperature", JSONObject().put("min", 2800).put("max", 7500).put("step", 100))
        }
        val ab = c.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_ANTIBANDING_MODES) ?: intArrayOf()
        if (ab.size > 1) {
            val names = JSONArray()
            ab.forEach { m -> ANTIBANDING.entries.firstOrNull { it.value == m }?.let { names.put(it.key) } }
            track.put("antibanding", names)
        }
        val ois = c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION) ?: intArrayOf()
        if (CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_ON in ois) track.put("ois", true)
        val eis = c.get(CameraCharacteristics.CONTROL_AVAILABLE_VIDEO_STABILIZATION_MODES) ?: intArrayOf()
        if (CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_ON in eis) track.put("eis", true)
        val nr = c.get(CameraCharacteristics.NOISE_REDUCTION_AVAILABLE_NOISE_REDUCTION_MODES) ?: intArrayOf()
        if (nr.size > 1) track.put("noiseReduction", JSONArray().apply { nr.forEach { m -> QUALITY.entries.firstOrNull { it.value == m && it.key != "zsl" }?.let { put(it.key) } } })
        val edge = c.get(CameraCharacteristics.EDGE_AVAILABLE_EDGE_MODES) ?: intArrayOf()
        if (edge.size > 1) track.put("edge", JSONArray().apply { edge.forEach { m -> QUALITY.entries.firstOrNull { it.value == m && it.key != "zsl" }?.let { put(it.key) } } })
        val fd = c.get(CameraCharacteristics.STATISTICS_INFO_AVAILABLE_FACE_DETECT_MODES) ?: intArrayOf()
        if (fd.any { it != CameraMetadata.STATISTICS_FACE_DETECT_MODE_OFF }) track.put("faces", true)
        if ((c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF) ?: 0) > 0 || (c.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE) ?: 0) > 0) track.put("tapFocus", true)
        // Diagnostics: what the sensor offers, so missing 60 fps can be explained.
        track.put("fpsRanges", JSONArray().apply {
            (c.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES) ?: emptyArray()).forEach { put("${it.lower}-${it.upper}") }
        })
        val devices = JSONArray()
        lenses.forEach { devices.put(JSONObject().put("id", it.id).put("label", it.label)) }
        val modes = JSONArray()
        modes(l).forEach { modes.put(JSONObject().put("w", it.w).put("h", it.h).put("fps", it.fps)) }
        return JSONObject()
            .put("devices", devices)
            .put("modes", modes)
            .put("codecs", JSONArray().put("h264"))
            .put("maxBitrate", maxBitrateKbps)
            .put("native", true)
            .put("track", track)
    }

    private fun zoomRange(l: Lens): Range<Float>? =
        if (Build.VERSION.SDK_INT >= 30) l.chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
        else l.chars.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM)?.let { Range(1f, it) }

    /** Preview buffer size: same aspect as the stream, at most 1080p. */
    fun previewSize(l: Lens, m: Mode): Size {
        val map = l.chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: return Size(m.w, m.h)
        val sizes = map.getOutputSizes(SurfaceTexture::class.java) ?: return Size(m.w, m.h)
        val aspect = m.w.toFloat() / m.h
        return sizes.filter { abs(it.width.toFloat() / it.height - aspect) < 0.01f && it.width <= 1920 && it.height <= 1080 }
            .maxByOrNull { it.width * it.height } ?: Size(minOf(m.w, 1920), minOf(m.h, 1080))
    }

    // ---------- session ----------

    @SuppressLint("MissingPermission")
    fun open(l: Lens, m: Mode, encoder: Surface, preview: SurfaceTexture?, p: CaptureParams) {
        outW = m.w; outH = m.h
        triggeredX = -1f; triggeredY = -1f
        close()
        lens = l
        mode = m
        encoderSurface = encoder
        previewTexture = preview
        params = p
        timestampRealtime = l.chars.get(CameraCharacteristics.SENSOR_INFO_TIMESTAMP_SOURCE) ==
            CameraMetadata.SENSOR_INFO_TIMESTAMP_SOURCE_REALTIME
        val token = ++openToken
        try {
            manager.openCamera(l.id, executor, object : CameraDevice.StateCallback() {
                override fun onOpened(d: CameraDevice) {
                    if (token != openToken) return d.close()
                    device = d
                    createSession()
                }
                override fun onDisconnected(d: CameraDevice) {
                    d.close()
                    if (token == openToken) { device = null; onError(tr("Camera in use by another app")) }
                }
                override fun onError(d: CameraDevice, error: Int) {
                    d.close()
                    if (token == openToken) { device = null; onError("Camera error $error") }
                }
            })
        } catch (e: Exception) {
            Log.w(TAG, "openCamera", e)
            onError(e.message ?: tr("Cannot open camera"))
        }
    }

    /** Swap the preview target (null while hidden or in black-screen mode). */
    fun setPreview(texture: SurfaceTexture?) {
        if (texture === previewTexture) return
        previewTexture = texture
        if (device != null) createSession()
    }

    private fun createSession() {
        val d = device ?: return
        val l = lens ?: return
        runCatching { session?.close() }
        session = null
        previewSurface?.release()
        previewSurface = previewTexture?.let { tex ->
            val ps = previewSize(l, mode)
            tex.setDefaultBufferSize(ps.width, ps.height)
            Surface(tex)
        }
        val targets = listOfNotNull(encoderSurface, previewSurface)
        val token = openToken
        try {
            d.createCaptureSession(SessionConfiguration(
                SessionConfiguration.SESSION_REGULAR,
                targets.map { OutputConfiguration(it) },
                executor,
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(s: CameraCaptureSession) {
                        if (token != openToken || device !== d) return s.close()
                        session = s
                        repeat()
                        onStarted()
                    }
                    override fun onConfigureFailed(s: CameraCaptureSession) {
                        onError(tr("This camera cannot stream {0} at {1} fps", "${mode.w}×${mode.h}", mode.fps))
                    }
                },
            ))
        } catch (e: Exception) {
            Log.w(TAG, "createCaptureSession", e)
            onError(e.message ?: tr("Camera session failed"))
        }
    }

    fun update(p: CaptureParams) {
        // ePTZ pan/zoom is done on the PC and arrives up to 60 times a second: rebuilding the
        // repeating request for those makes some HALs (MediaTek) drop frames or reset 3A.
        if (p == params) return
        params = p
        repeat()
    }

    private fun repeat() {
        val s = session ?: return
        val d = device ?: return
        val l = lens ?: return
        val p = params
        try {
            val b = d.createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
            encoderSurface?.let { b.addTarget(it) }
            previewSurface?.let { b.addTarget(it) }
            b.set(CaptureRequest.CONTROL_MODE, CameraMetadata.CONTROL_MODE_AUTO)
            fpsRange(l, p.fps, p.fpsLock)?.let { b.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
            b.set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_OFF)

            zoomRange(l)?.let { r ->
                val z = (p.zoom ?: 1f).coerceIn(r.lower, r.upper)
                if (Build.VERSION.SDK_INT >= 30) b.set(CaptureRequest.CONTROL_ZOOM_RATIO, z)
                else if (z > 1f) l.chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)?.let { a ->
                    val w = (a.width() / z).roundToInt(); val h = (a.height() / z).roundToInt()
                    b.set(CaptureRequest.SCALER_CROP_REGION, Rect(a.centerX() - w / 2, a.centerY() - h / 2, a.centerX() + w / 2, a.centerY() + h / 2))
                }
            }

            val manual = (p.iso > 0 || p.shutterNs > 0) && manualSensor(l)
            if (manual) {
                val frameNs = 1_000_000_000L / p.fps.coerceAtLeast(1)
                val isoR = l.chars.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
                val expR = l.chars.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)
                val iso = (if (p.iso > 0) p.iso else lastIso).let { isoR?.clamp(it) ?: it }
                val exp = (if (p.shutterNs > 0) p.shutterNs else lastExposureNs).coerceAtMost(frameNs).let { expR?.clamp(it) ?: it }
                b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_OFF)
                b.set(CaptureRequest.SENSOR_SENSITIVITY, iso)
                b.set(CaptureRequest.SENSOR_EXPOSURE_TIME, exp)
                b.set(CaptureRequest.SENSOR_FRAME_DURATION, frameNs)
            } else {
                b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_ON)
                val evR = l.chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
                b.set(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION, evR?.clamp(p.evIndex) ?: 0)
                b.set(CaptureRequest.CONTROL_AE_LOCK, p.aeLock)
            }
            if (l.chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) {
                b.set(CaptureRequest.FLASH_MODE, if (p.torch) CameraMetadata.FLASH_MODE_TORCH else CameraMetadata.FLASH_MODE_OFF)
            }

            val af = l.chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES) ?: intArrayOf()
            val minFocus = l.chars.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f
            if (p.focusManual && minFocus > 0 && CameraMetadata.CONTROL_AF_MODE_OFF in af) {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_OFF)
                b.set(CaptureRequest.LENS_FOCUS_DISTANCE, p.focusDiopters.coerceIn(0f, minFocus))
            } else if (p.meterX >= 0 && CameraMetadata.CONTROL_AF_MODE_AUTO in af) {
                // Tapped: focus once on that point and hold it.
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_AUTO)
            } else if (CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO in af) {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
            }
            val region = meterRegion(l, p)
            if (region != null) {
                val r = arrayOf(MeteringRectangle(region, MeteringRectangle.METERING_WEIGHT_MAX - 1))
                if ((l.chars.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AF) ?: 0) > 0 && !p.focusManual) b.set(CaptureRequest.CONTROL_AF_REGIONS, r)
                if ((l.chars.get(CameraCharacteristics.CONTROL_MAX_REGIONS_AE) ?: 0) > 0 && !manual) b.set(CaptureRequest.CONTROL_AE_REGIONS, r)
            }
            if (p.faces) {
                val fd = l.chars.get(CameraCharacteristics.STATISTICS_INFO_AVAILABLE_FACE_DETECT_MODES) ?: intArrayOf()
                val mode = if (CameraMetadata.STATISTICS_FACE_DETECT_MODE_SIMPLE in fd) CameraMetadata.STATISTICS_FACE_DETECT_MODE_SIMPLE
                else if (CameraMetadata.STATISTICS_FACE_DETECT_MODE_FULL in fd) CameraMetadata.STATISTICS_FACE_DETECT_MODE_FULL else null
                mode?.let { b.set(CaptureRequest.STATISTICS_FACE_DETECT_MODE, it) }
            }

            val ab = l.chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_ANTIBANDING_MODES) ?: intArrayOf()
            if (p.antibanding in ab) b.set(CaptureRequest.CONTROL_AE_ANTIBANDING_MODE, p.antibanding)
            val ois = l.chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION) ?: intArrayOf()
            if (CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_ON in ois) {
                b.set(CaptureRequest.LENS_OPTICAL_STABILIZATION_MODE,
                    if (p.ois) CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_ON else CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_OFF)
            }
            val eis = l.chars.get(CameraCharacteristics.CONTROL_AVAILABLE_VIDEO_STABILIZATION_MODES) ?: intArrayOf()
            if (p.eis && CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_ON in eis) {
                b.set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_ON)
            }
            val nr = l.chars.get(CameraCharacteristics.NOISE_REDUCTION_AVAILABLE_NOISE_REDUCTION_MODES) ?: intArrayOf()
            if (p.noiseReduction in nr) b.set(CaptureRequest.NOISE_REDUCTION_MODE, p.noiseReduction)
            val edge = l.chars.get(CameraCharacteristics.EDGE_AVAILABLE_EDGE_MODES) ?: intArrayOf()
            if (p.edge in edge) b.set(CaptureRequest.EDGE_MODE, p.edge)

            val awb = l.chars.get(CameraCharacteristics.CONTROL_AWB_AVAILABLE_MODES) ?: intArrayOf()
            b.set(CaptureRequest.CONTROL_AWB_MODE, if (p.awbMode in awb) p.awbMode else CameraMetadata.CONTROL_AWB_MODE_AUTO)

            s.setRepeatingRequest(b.build(), results, handler)
            // A new tap point: start one focus scan there.
            if (region != null && !p.focusManual && (p.meterX != triggeredX || p.meterY != triggeredY)) {
                triggeredX = p.meterX; triggeredY = p.meterY
                b.set(CaptureRequest.CONTROL_AF_TRIGGER, CameraMetadata.CONTROL_AF_TRIGGER_START)
                s.capture(b.build(), null, handler)
            }
        } catch (e: Exception) {
            Log.w(TAG, "setRepeatingRequest", e)
        }
    }

    private val results = object : CameraCaptureSession.CaptureCallback() {
        override fun onCaptureCompleted(s: CameraCaptureSession, r: CaptureRequest, result: TotalCaptureResult) {
            if (result.get(CaptureResult.CONTROL_AE_MODE) != CameraMetadata.CONTROL_AE_MODE_OFF) {
                result.get(CaptureResult.SENSOR_SENSITIVITY)?.let { lastIso = it }
                result.get(CaptureResult.SENSOR_EXPOSURE_TIME)?.let { lastExposureNs = it }
            }
            if (params.faces) reportFaces(result)
        }
    }

    fun close() {
        openToken++
        runCatching { session?.close() }
        runCatching { device?.close() }
        session = null
        device = null
        previewSurface?.release()
        previewSurface = null
    }

    companion object {
        const val TAG = "IruistCamera"
        val CANDIDATES = listOf(
            Mode(1280, 720, 30), Mode(1280, 720, 60), Mode(1920, 1080, 30), Mode(1920, 1080, 60),
            Mode(2560, 1440, 30), Mode(2560, 1440, 60), Mode(3840, 2160, 30), Mode(3840, 2160, 60),
        )
        val ANTIBANDING = mapOf(
            "auto" to CameraMetadata.CONTROL_AE_ANTIBANDING_MODE_AUTO, "50" to CameraMetadata.CONTROL_AE_ANTIBANDING_MODE_50HZ,
            "60" to CameraMetadata.CONTROL_AE_ANTIBANDING_MODE_60HZ, "off" to CameraMetadata.CONTROL_AE_ANTIBANDING_MODE_OFF,
        )
        /** Same numbering for NOISE_REDUCTION_MODE_* and EDGE_MODE_*. */
        val QUALITY = mapOf("off" to 0, "fast" to 1, "hq" to 2, "zsl" to 4)

        /** Kelvin to the closest Camera2 white balance preset (keeps the color matrix correct). */
        fun awbForKelvin(k: Int): Int = listOf(
            2800 to CameraMetadata.CONTROL_AWB_MODE_INCANDESCENT,
            3200 to CameraMetadata.CONTROL_AWB_MODE_WARM_FLUORESCENT,
            4000 to CameraMetadata.CONTROL_AWB_MODE_FLUORESCENT,
            5500 to CameraMetadata.CONTROL_AWB_MODE_DAYLIGHT,
            6500 to CameraMetadata.CONTROL_AWB_MODE_CLOUDY_DAYLIGHT,
            7000 to CameraMetadata.CONTROL_AWB_MODE_TWILIGHT,
            7500 to CameraMetadata.CONTROL_AWB_MODE_SHADE,
        ).minBy { abs(it.first - k) }.second

        fun shutterNs(units100us: Double): Long = (units100us * 100_000).roundToLong()
    }
}
