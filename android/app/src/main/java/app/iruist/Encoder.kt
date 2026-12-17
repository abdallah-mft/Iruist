package app.iruist

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface

/**
 * Hardware H.264 encoder fed by a camera Surface. Tuned for latency:
 * no B-frames, low-latency mode, SPS/PPS repeated on every keyframe,
 * keyframes on demand.
 */
class Encoder(
    val width: Int,
    val height: Int,
    val fps: Int,
    bitrateKbps: Int,
    private val onFrame: (data: ByteArray, len: Int, key: Boolean, ptsUs: Long) -> Unit,
) {
    /** Called on the encoder thread when the codec dies; the engine rebuilds the pipeline. */
    @Volatile var onFatal: () -> Unit = {}

    private val thread = HandlerThread("encoder").apply { start() }
    private val codec: MediaCodec
    val inputSurface: Surface
    @Volatile var codecString: String = "avc1.640028"
        private set
    private var config: ByteArray? = null
    private var buf = ByteArray(256 * 1024)
    @Volatile var hardware = true
        private set
    @Volatile private var released = false

    init {
        val name = pickEncoder(width, height, fps) ?: pickEncoder()
        codec = if (name != null) MediaCodec.createByCodecName(name) else MediaCodec.createEncoderByType(MIME)
        hardware = codec.codecInfo.isHardwareAccelerated
        codec.setCallback(object : MediaCodec.Callback() {
            override fun onInputBufferAvailable(c: MediaCodec, index: Int) {}
            override fun onOutputBufferAvailable(c: MediaCodec, index: Int, info: MediaCodec.BufferInfo) = output(c, index, info)
            override fun onError(c: MediaCodec, e: MediaCodec.CodecException) {
                Log.w(TAG, "encoder error", e)
                if (!e.isRecoverable && !e.isTransient) onFatal()
            }
            override fun onOutputFormatChanged(c: MediaCodec, format: MediaFormat) {}
        }, Handler(thread.looper))
        configure(bitrateKbps)
        inputSurface = codec.createInputSurface()
        codec.start()
    }

    private fun format(kbps: Int, withProfile: Boolean, cbr: Boolean): MediaFormat =
        MediaFormat.createVideoFormat(MIME, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, kbps * 1000)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            setInteger(MediaFormat.KEY_PREPEND_HEADER_TO_SYNC_FRAMES, 1)
            if (Build.VERSION.SDK_INT >= 30) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            if (cbr) setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            if (withProfile) {
                setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileHigh)
                setInteger(MediaFormat.KEY_LEVEL, level())
            }
        }

    private fun level(): Int {
        val mbps = (width / 16) * (height / 16) * fps
        return when {
            mbps > 983_040 -> MediaCodecInfo.CodecProfileLevel.AVCLevel52
            mbps > 522_240 -> MediaCodecInfo.CodecProfileLevel.AVCLevel51
            mbps > 245_760 -> MediaCodecInfo.CodecProfileLevel.AVCLevel42
            else -> MediaCodecInfo.CodecProfileLevel.AVCLevel41
        }
    }

    private fun configure(kbps: Int) {
        val caps = codec.codecInfo.getCapabilitiesForType(MIME)
        val cbr = caps.encoderCapabilities?.isBitrateModeSupported(MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR) == true
        val high = caps.profileLevels.any { it.profile == MediaCodecInfo.CodecProfileLevel.AVCProfileHigh }
        for ((p, c) in listOf(high to cbr, false to cbr, false to false)) {
            try {
                codec.configure(format(kbps, p, c), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                return
            } catch (e: Exception) {
                Log.w(TAG, "configure profile=$p cbr=$c failed", e)
                codec.reset()
            }
        }
        codec.configure(MediaFormat.createVideoFormat(MIME, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, kbps * 1000)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10)
        }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
    }

    private fun output(c: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
        if (released) return
        try {
            val out = c.getOutputBuffer(index) ?: return c.releaseOutputBuffer(index, false)
            val size = info.size
            if (size <= 0) return c.releaseOutputBuffer(index, false)
            out.position(info.offset)
            out.limit(info.offset + size)
            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                val cfg = ByteArray(size).also { out.get(it) }
                config = cfg
                codecFromSps(cfg)?.let { codecString = it }
                c.releaseOutputBuffer(index, false)
                return
            }
            val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            val cfg = config
            // Some encoders ignore PREPEND_HEADER: add SPS/PPS so any decoder can join here.
            val prepend = key && cfg != null && !startsWithSps(out, info.offset)
            val total = size + if (prepend) cfg!!.size else 0
            if (buf.size < total) buf = ByteArray(total + total / 2)
            var off = 0
            if (prepend) { System.arraycopy(cfg!!, 0, buf, 0, cfg.size); off = cfg.size }
            out.get(buf, off, size)
            c.releaseOutputBuffer(index, false)
            onFrame(buf, total, key, info.presentationTimeUs)
        } catch (e: IllegalStateException) {
            // Codec released while a buffer was in flight.
        }
    }

    fun requestKeyframe() {
        if (released) return
        runCatching { codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
    }

    fun setBitrate(kbps: Int) {
        if (released) return
        runCatching { codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, kbps * 1000) }) }
    }

    fun release() {
        if (released) return
        released = true
        runCatching { codec.stop() }
        runCatching { codec.release() }
        runCatching { inputSurface.release() }
        thread.quitSafely()
    }

    companion object {
        const val TAG = "IruistEncoder"
        const val MIME = MediaFormat.MIMETYPE_VIDEO_AVC

        /** Prefer a hardware encoder that supports the size and rate. */
        fun pickEncoder(w: Int = 0, h: Int = 0, fps: Int = 0): String? {
            val list = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                .filter { it.isEncoder && it.supportedTypes.any { t -> t.equals(MIME, true) } }
                .filter { w == 0 || runCatching { it.getCapabilitiesForType(MIME).videoCapabilities?.areSizeAndRateSupported(w, h, fps.toDouble()) == true }.getOrDefault(false) }
            return (list.firstOrNull { it.isHardwareAccelerated } ?: list.firstOrNull())?.name
        }

        fun supports(w: Int, h: Int, fps: Int): Boolean = pickEncoder(w, h, fps) != null

        private fun startsWithSps(b: java.nio.ByteBuffer, off: Int): Boolean {
            val lim = b.limit()
            var i = off
            while (i + 3 < lim && i < off + 8) {
                if (b.get(i) == 0.toByte() && b.get(i + 1) == 0.toByte() && b.get(i + 2) == 1.toByte()) {
                    return (b.get(i + 3).toInt() and 0x1f) == 7
                }
                i++
            }
            return false
        }

        /** "avc1.PPCCLL" from the first SPS in Annex B config bytes. */
        fun codecFromSps(cfg: ByteArray): String? {
            for (i in 0 until cfg.size - 6) {
                if (cfg[i] == 0.toByte() && cfg[i + 1] == 0.toByte() && cfg[i + 2] == 1.toByte() && (cfg[i + 3].toInt() and 0x1f) == 7) {
                    return "avc1.%02X%02X%02X".format(cfg[i + 4].toInt() and 0xff, cfg[i + 5].toInt() and 0xff, cfg[i + 6].toInt() and 0xff)
                }
            }
            return null
        }
    }
}
