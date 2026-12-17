package app.iruist

import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/** Monotonic local clock in microseconds (same base as camera REALTIME timestamps). */
fun nowUs(): Long = SystemClock.elapsedRealtimeNanos() / 1000

/**
 * Auto-reconnecting WebSocket to the desktop with NTP-style clock sync.
 * Wire format matches crates/desktop/src/hub.rs.
 */
class Link(
    private val url: String,
    private val listener: Listener,
) {
    interface Listener {
        fun onOpen()
        fun onClosed()
        fun onMessage(m: JSONObject)
    }

    private val thread = HandlerThread("link").apply { start() }
    private val handler = Handler(thread.looper)
    private val client = OkHttpClient.Builder()
        .connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.SECONDS)
        .pingInterval(4, TimeUnit.SECONDS)
        .build()

    @Volatile private var ws: WebSocket? = null
    @Volatile var isOpen = false
        private set
    @Volatile private var closed = false
    private var backoffMs = 300L

    private data class Sample(val rtt: Long, val off: Long)
    private val samples = ArrayDeque<Sample>()
    @Volatile var offsetUs: Long? = null
        private set
    @Volatile var rttMs: Float = 0f
        private set

    fun start() = handler.post { connect() }

    /** The network changed: try again now instead of waiting out the backoff. */
    fun retryNow() = handler.post {
        if (closed || isOpen) return@post
        handler.removeCallbacksAndMessages(null)
        backoffMs = 300
        generation++
        connect()
    }

    @Volatile private var generation = 0

    private fun connect() {
        if (closed) return
        val gen = ++generation
        ws = client.newWebSocket(Request.Builder().url(url).build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (gen != generation) return
                ws = webSocket
                isOpen = true
                backoffMs = 300
                synchronized(samples) { samples.clear() }
                handler.post(pingTask)
                listener.onOpen()
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                val m = runCatching { JSONObject(text) }.getOrNull() ?: return
                if (m.optString("t") == "pong") onPong(m) else listener.onMessage(m)
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {}

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = lost(gen)
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = lost(gen)
        })
    }

    private fun lost(gen: Int) {
        if (gen != generation) return
        val wasOpen = isOpen
        isOpen = false
        ws = null
        handler.removeCallbacks(pingTask)
        if (wasOpen) listener.onClosed()
        if (!closed) {
            generation++
            handler.postDelayed({ connect() }, backoffMs)
            backoffMs = (backoffMs * 2).coerceAtMost(3000)
        }
    }

    private val pingTask = object : Runnable {
        override fun run() {
            sendText(JSONObject().put("t", "ping").put("c", nowUs()))
            handler.postDelayed(this, 2000)
        }
    }

    private fun onPong(m: JSONObject) {
        val c0 = m.optLong("c")
        val s = m.optLong("s")
        val c1 = nowUs()
        val rtt = c1 - c0
        if (rtt < 0) return
        synchronized(samples) {
            samples.addLast(Sample(rtt, s - (c0 + rtt / 2)))
            if (samples.size > 8) samples.removeFirst()
            offsetUs = samples.minBy { it.rtt }.off
        }
        rttMs = rtt / 1000f
    }

    /** Local clock (us) to desktop clock (us); 0 while unknown. */
    fun serverUs(localUs: Long): Long = offsetUs?.let { (localUs + it).coerceAtLeast(0) } ?: 0

    fun sendText(m: JSONObject): Boolean = ws?.takeIf { isOpen }?.send(m.toString()) ?: false

    fun sendBin(b: ByteArray, len: Int = b.size): Boolean =
        ws?.takeIf { isOpen }?.send(b.toByteString(0, len)) ?: false

    /** Bytes queued in OkHttp and not yet written to the socket. */
    fun queued(): Long = ws?.queueSize() ?: 0

    fun close() {
        closed = true
        handler.removeCallbacksAndMessages(null)
        ws?.close(1000, "bye")
        ws = null
        isOpen = false
        thread.quitSafely()
    }
}
