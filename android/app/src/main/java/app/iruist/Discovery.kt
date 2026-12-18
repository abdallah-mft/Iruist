package app.iruist

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Finds PCs running Iruist: mDNS on Wi-Fi, and the adb reverse tunnel on USB. */
class Discovery(ctx: Context) {
    private val nsd = ctx.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    private val http = OkHttpClient.Builder().connectTimeout(600, TimeUnit.MILLISECONDS).readTimeout(600, TimeUnit.MILLISECONDS).build()
    private val _hosts = MutableStateFlow<List<Host>>(emptyList())
    val hosts: StateFlow<List<Host>> = _hosts
    private val wifi = mutableMapOf<String, Host>()
    private var usb: Host? = null
    private var running = false
    private val resolveQueue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false

    private val listener = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(type: String) {}
        override fun onDiscoveryStopped(type: String) {}
        override fun onStartDiscoveryFailed(type: String, code: Int) {}
        override fun onStopDiscoveryFailed(type: String, code: Int) {}
        override fun onServiceFound(info: NsdServiceInfo) = main.post { resolveQueue.addLast(info); resolveNext() }.let { }
        override fun onServiceLost(info: NsdServiceInfo) = main.post { wifi.remove(info.serviceName); publish() }.let { }
    }

    @Suppress("DEPRECATION")
    private fun resolveNext() {
        if (resolving) return
        val info = resolveQueue.removeFirstOrNull() ?: return
        resolving = true
        nsd.resolveService(info, object : NsdManager.ResolveListener {
            override fun onResolveFailed(i: NsdServiceInfo, code: Int) = main.post { resolving = false; resolveNext() }.let { }
            override fun onServiceResolved(i: NsdServiceInfo) = main.post {
                resolving = false
                val addr = if (Build.VERSION.SDK_INT >= 34) i.hostAddresses.firstOrNull { it is java.net.Inet4Address } ?: i.hostAddresses.firstOrNull() else i.host
                val name = i.attributes["name"]?.toString(Charsets.UTF_8) ?: i.serviceName
                val fp = i.attributes["fp"]?.toString(Charsets.UTF_8)?.lowercase()?.takeIf { it.matches(Regex("[0-9a-f]{64}")) }
                addr?.hostAddress?.let { wifi[i.serviceName] = Host(name, it, i.port, usb = false, fp = fp) }
                publish()
                resolveNext()
            }.let { }
        })
    }

    private val usbProbe = object : Runnable {
        override fun run() {
            if (!running) return
            io.execute {
                val ok = runCatching {
                    http.newCall(Request.Builder().url("http://127.0.0.1:$APP_PORT/hello").build()).execute().use { it.isSuccessful }
                }.getOrDefault(false)
                main.post {
                    val now = if (ok) Host("This PC over USB", "127.0.0.1", APP_PORT, usb = true) else null
                    if (now != usb) { usb = now; publish() }
                }
            }
            main.postDelayed(this, 1500)
        }
    }

    private fun publish() {
        _hosts.value = listOfNotNull(usb) + wifi.values.sortedBy { it.name }
    }

    fun start() {
        if (running) return
        running = true
        runCatching { nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, listener) }
        main.post(usbProbe)
    }

    fun stop() {
        if (!running) return
        running = false
        runCatching { nsd.stopServiceDiscovery(listener) }
        main.removeCallbacks(usbProbe)
    }

    companion object {
        const val SERVICE = "_iruist._tcp."
        const val APP_PORT = 47822
    }
}
