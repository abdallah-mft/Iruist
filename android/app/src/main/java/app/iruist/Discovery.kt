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
import org.json.JSONObject
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.Socket
import java.security.cert.X509Certificate
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager

/**
 * Finds PCs running Iruist: mDNS on Wi-Fi, and the adb reverse tunnel on USB. Many routers
 * (mesh, guest networks, phone hotspots) drop the multicast mDNS needs, so when it finds
 * nothing the phone also knocks on the Iruist port of every address in its own subnet.
 */
class Discovery(ctx: Context) {
    private val nsd = ctx.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    private val scanIo = Executors.newSingleThreadExecutor()
    private val http = OkHttpClient.Builder().connectTimeout(600, TimeUnit.MILLISECONDS).readTimeout(600, TimeUnit.MILLISECONDS).build()
    private val _hosts = MutableStateFlow<List<Host>>(emptyList())
    val hosts: StateFlow<List<Host>> = _hosts
    private val wifi = mutableMapOf<String, Host>()
    private var usb: Host? = null
    private var running = false
    private val scanned = mutableMapOf<String, Host>()
    private var scanning = false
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
                // A PC with virtual adapters or a VPN announces several addresses: take the
                // one in this phone's subnet, the only kind it can surely reach.
                // IPv4 only: the PC listens on IPv4, and an IPv6 link-local address (fe80::...%wlan0)
                // is not a valid URL host as it stands.
                val addr = if (Build.VERSION.SDK_INT >= 34) pickAddress(i.hostAddresses) else i.host as? Inet4Address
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
        val found = wifi.values + scanned.values.filter { s -> wifi.values.none { it.name == s.name || it.address == s.address } }
        _hosts.value = listOfNotNull(usb) + found.sortedBy { it.name }
    }

    /** Knock on the Iruist port across this phone's /24 while mDNS has found nothing. */
    private val scanTask = object : Runnable {
        override fun run() {
            if (!running) return
            if (wifi.isEmpty() && !scanning) {
                scanning = true
                scanIo.execute {
                    val found = runCatching { scan() }.getOrDefault(emptyList())
                    main.post {
                        scanning = false
                        scanned.clear()
                        found.forEach { scanned[it.address] = it }
                        publish()
                    }
                }
            }
            main.postDelayed(this, 20_000)
        }
    }

    private fun scan(): List<Host> {
        val subnets = ownAddresses().map { a -> a.address.let { "${it[0].toInt() and 255}.${it[1].toInt() and 255}.${it[2].toInt() and 255}." } }.distinct()
        if (subnets.isEmpty()) return emptyList()
        val pool = Executors.newFixedThreadPool(48)
        try {
            val open = subnets.flatMap { net -> (1..254).map { "$net$it" } }.map { ip ->
                pool.submit<String?> {
                    runCatching { Socket().use { it.connect(InetSocketAddress(ip, TLS_PORT), 400); ip } }.getOrNull()
                }
            }.mapNotNull { runCatching { it.get(5, TimeUnit.SECONDS) }.getOrNull() }
            return open.mapNotNull { ip -> who(ip) }
        } finally {
            pool.shutdownNow()
        }
    }

    /** Ask a PC found by scanning for its name and key, as mDNS would have told us. */
    private fun who(ip: String): Host? = runCatching {
        whoHttp.newCall(Request.Builder().url("https://$ip:$TLS_PORT/who").build()).execute().use { r ->
            if (!r.isSuccessful) return null
            val j = JSONObject(r.body.string())
            val fp = j.optString("fp").lowercase().takeIf { it.matches(Regex("[0-9a-f]{64}")) }
            Host(j.optString("name").ifEmpty { ip }.take(64), ip, TLS_PORT, usb = false, fp = fp)
        }
    }.getOrNull()

    private fun pickAddress(list: List<InetAddress>): InetAddress? {
        val mine = ownAddresses().map { it.address.copyOf(3).toList() }
        val v4 = list.filterIsInstance<Inet4Address>()
        return v4.firstOrNull { a -> a.address.copyOf(3).toList() in mine } ?: v4.firstOrNull()
    }

    fun start() {
        if (running) return
        running = true
        runCatching { nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, listener) }
        main.post(usbProbe)
        // Give mDNS a few seconds first: most networks answer it.
        main.postDelayed(scanTask, 4000)
    }

    fun stop() {
        if (!running) return
        running = false
        runCatching { nsd.stopServiceDiscovery(listener) }
        main.removeCallbacks(usbProbe)
        main.removeCallbacks(scanTask)
    }

    companion object {
        const val SERVICE = "_iruist._tcp."
        const val APP_PORT = 47822
        const val TLS_PORT = 47824

        /** This phone's private IPv4 addresses (Wi-Fi, or its own hotspot). */
        fun ownAddresses(): List<Inet4Address> = runCatching {
            NetworkInterface.getNetworkInterfaces().toList()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.inetAddresses.toList() }
                .filterIsInstance<Inet4Address>()
                .filter { it.isSiteLocalAddress }
        }.getOrDefault(emptyList())

        /**
         * Only for /who: the answer is a name and a key fingerprint that anyone on the network
         * could also announce over mDNS. The real connection pins the key and needs pairing.
         */
        private val whoHttp: OkHttpClient by lazy {
            val trustAll = object : X509TrustManager {
                override fun checkClientTrusted(c: Array<out X509Certificate>?, a: String?) {}
                override fun checkServerTrusted(c: Array<out X509Certificate>?, a: String?) {}
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val ctx = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trustAll), null) }
            OkHttpClient.Builder().sslSocketFactory(ctx.socketFactory, trustAll).hostnameVerifier { _, _ -> true }
                .connectTimeout(1500, TimeUnit.MILLISECONDS).readTimeout(1500, TimeUnit.MILLISECONDS).build()
        }
    }
}
