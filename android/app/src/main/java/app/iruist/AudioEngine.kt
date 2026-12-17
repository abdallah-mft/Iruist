package app.iruist

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AutomaticGainControl
import android.media.audiofx.NoiseSuppressor
import android.os.Process
import android.util.Log

/**
 * Phone microphone with the platform's voice processing (echo cancel,
 * noise suppression, gain control). Emits 10 ms mono PCM16 chunks.
 */
class AudioEngine(private val onChunk: (pcm: ByteArray, len: Int, rate: Int, captureUs: Long) -> Unit) {
    @Volatile private var running = false
    private var thread: Thread? = null

    @SuppressLint("MissingPermission")
    fun start(noiseSuppression: Boolean) {
        if (running) return
        running = true
        thread = Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val rate = 48_000
            val chunk = rate / 100 * 2
            val min = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val source = if (noiseSuppression) MediaRecorder.AudioSource.VOICE_COMMUNICATION else MediaRecorder.AudioSource.MIC
            val rec = try {
                AudioRecord(source, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(min, chunk * 4))
            } catch (e: Exception) {
                Log.w(TAG, "AudioRecord failed", e); running = false; return@Thread
            }
            if (rec.state != AudioRecord.STATE_INITIALIZED) { rec.release(); running = false; return@Thread }
            val effects = if (noiseSuppression) listOfNotNull(
                if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(rec.audioSessionId)?.apply { enabled = true } else null,
                if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(rec.audioSessionId)?.apply { enabled = true } else null,
                if (AutomaticGainControl.isAvailable()) AutomaticGainControl.create(rec.audioSessionId)?.apply { enabled = true } else null,
            ) else emptyList()
            val buf = ByteArray(chunk)
            try {
                rec.startRecording()
                while (running) {
                    var n = 0
                    while (n < chunk && running) {
                        val r = rec.read(buf, n, chunk - n)
                        if (r <= 0) break
                        n += r
                    }
                    if (n == chunk) onChunk(buf, n, rate, nowUs() - 10_000)
                }
            } catch (e: Exception) {
                Log.w(TAG, "audio loop", e)
            } finally {
                runCatching { rec.stop() }
                effects.forEach { runCatching { it.release() } }
                rec.release()
            }
        }, "audio").apply { start() }
    }

    fun stop() {
        running = false
        thread?.join(500)
        thread = null
    }

    val isRunning get() = running

    companion object { const val TAG = "IruistAudio" }
}
