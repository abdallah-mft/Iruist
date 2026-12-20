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
import java.net.Socket
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager

/** Monotonic local clock in microseconds (same base as camera REALTIME timestamps). */
fun nowUs(): Long = SystemClock.elapsedRealtimeNanos() / 1000

/**
 * Auto-reconnecting WebSocket to the desktop with NTP-style clock sync.
 * Wire format matches crates/desktop/src/hub.rs.
 */
class Link(
    /** Re-read on every reconnect: pairing swaps the code for a token. */
    private val url: () -> String,
    private val listener: Listener,
    /** Wi-Fi: TLS with the PC's key pinned (null pin = first contact, remember what we see). */
    private val tls: Boolean = false,
    private val pin: String? = null,
) {
    interface Listener {
        fun onOpen()
        fun onClosed()
        fun onMessage(m: JSONObject)
        /** The PC presented a different key than the one we paired with. */
        fun onPinMismatch() {}
        /** One connection attempt failed: why, for the person looking at the phone. */
        fun onAttemptFailed(t: Throwable, httpCode: Int?) {}
        /** An open link ended on its own: why, for the report. */
        fun onDropped(why: String) {}
    }

    /** SHA-256 of the PC's public key seen in the last TLS handshake. */
    @Volatile var seenFp: String? = null
        private set
    @Volatile private var pinMismatch = false

    private val trust = object : X509TrustManager {
        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) = throw CertificateException()
        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            val fp = MessageDigest.getInstance("SHA-256").digest(chain[0].publicKey.encoded).joinToString("") { "%02x".format(it) }
            seenFp = fp
            if (pin != null && fp != pin) {
                pinMismatch = true
                throw CertificateException("Iruist PC key changed")
            }
        }
        override fun getAcceptedIssuers(): Array<X509Certificate> = arrayOf()
    }

    private val thread = HandlerThread("link").apply { start() }
    private val handler = Handler(thread.looper)
    private val client = OkHttpClient.Builder()
        .connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.SECONDS)
        // A ping waits behind every byte already handed to the socket. 4 s was too short on
        // weak Wi-Fi: the link was cut ("didn't receive pong within 4000ms") while it worked.
        .pingInterval(10, TimeUnit.SECONDS)
        // Keep the kernel's send buffer small (Android lets it grow to MBs, seconds of video):
        // a backlog then stays in OkHttp's queue, where the encoder sees it and backs off.
        .socketFactory(SmallSendBuffer)
        .apply {
            if (tls) {
                // Self-signed PC certificate: trust comes from the pinned key, not a CA or the IP name.
                val ctx = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
                sslSocketFactory(ctx.socketFactory, trust)
                hostnameVerifier { _, _ -> true }
            }
        }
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
        // A bad address must not throw on the link thread: that killed it and left the
        // phone saying "trying to connect" forever. Count it as a failed attempt instead.
        val request = try {
            Request.Builder().url(url()).build()
        } catch (e: IllegalArgumentException) {
            listener.onAttemptFailed(e, null)
            lost(gen)
            return
        }
        ws = client.newWebSocket(request, object : WebSocketListener() {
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
                if (gen == generation && isOpen) listener.onDropped("PC closed it ($code $reason)")
                webSocket.close(1000, null)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = lost(gen)
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (gen == generation && isOpen) listener.onDropped("${t.javaClass.simpleName}: ${t.message}")
                if (gen == generation && !pinMismatch) listener.onAttemptFailed(t, response?.code)
                lost(gen)
            }
        })
    }

    private fun lost(gen: Int) {
        if (gen != generation) return
        val wasOpen = isOpen
        isOpen = false
        ws = null
        handler.removeCallbacks(pingTask)
        if (wasOpen) listener.onClosed()
        if (pinMismatch) {
            // Never retry against a PC we cannot trust.
            closed = true
            listener.onPinMismatch()
            return
        }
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

/** Plain sockets with a send buffer of [BYTES]; TLS is layered on top by OkHttp. */
private object SmallSendBuffer : javax.net.SocketFactory() {
    private const val BYTES = 256 * 1024
    private val base = javax.net.SocketFactory.getDefault()
    private fun Socket.small(): Socket = apply { runCatching { sendBufferSize = BYTES } }
    override fun createSocket(): Socket = base.createSocket().small()
    override fun createSocket(host: String?, port: Int): Socket = base.createSocket(host, port).small()
    override fun createSocket(host: String?, port: Int, localHost: java.net.InetAddress?, localPort: Int): Socket =
        base.createSocket(host, port, localHost, localPort).small()
    override fun createSocket(host: java.net.InetAddress?, port: Int): Socket = base.createSocket(host, port).small()
    override fun createSocket(address: java.net.InetAddress?, port: Int, localAddress: java.net.InetAddress?, localPort: Int): Socket =
        base.createSocket(address, port, localAddress, localPort).small()
}
