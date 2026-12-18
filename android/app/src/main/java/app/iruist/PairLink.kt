package app.iruist

import android.content.Context
import android.net.Uri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import java.net.InetSocketAddress
import java.net.Socket

/**
 * Pairing from the QR code on the PC: iruist://pair?n=NAME&h=IP,IP&p=PORT&fp=KEYHASH&c=CODE.
 * The key hash pins the right PC from the very first contact, and the code pairs it.
 */
object PairLink {
    data class Offer(val name: String, val ips: List<String>, val port: Int, val fp: String, val code: String, val scanned: Boolean)

    private val _offer = MutableStateFlow<Offer?>(null)
    /** A pairing link waiting for the user (null when none). */
    val offer: StateFlow<Offer?> = _offer

    private val ipv4 = Regex("""\d{1,3}(\.\d{1,3}){3}""")

    fun parse(uri: Uri?, scanned: Boolean): Offer? {
        if (uri == null || uri.scheme != "iruist" || uri.host != "pair") return null
        val name = uri.getQueryParameter("n")?.take(64)?.takeIf { it.isNotBlank() } ?: return null
        val ips = uri.getQueryParameter("h")?.split(',')?.map { it.trim() }?.filter { it.matches(ipv4) }?.take(8)
            ?.takeIf { it.isNotEmpty() } ?: return null
        val port = uri.getQueryParameter("p")?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
        val fp = uri.getQueryParameter("fp")?.lowercase()?.takeIf { it.matches(Regex("[0-9a-f]{64}")) } ?: return null
        val code = uri.getQueryParameter("c")?.takeIf { it.matches(Regex("\\d{6}")) } ?: return null
        return Offer(name, ips, port, fp, code, scanned)
    }

    /** From a link opened by another app (phone camera): the user confirms. From our own scanner: goes straight on. */
    fun offer(uri: Uri?, scanned: Boolean): Boolean {
        val o = parse(uri, scanned) ?: return false
        _offer.value = o
        return true
    }

    fun dismiss() {
        _offer.value = null
    }

    /** The first of the PC's addresses that answers, as a host pinned to the key from the QR code. */
    suspend fun resolve(o: Offer): Host? = withContext(Dispatchers.IO) {
        o.ips.firstOrNull { ip ->
            runCatching { Socket().use { it.connect(InetSocketAddress(ip, o.port), 1500) } }.isSuccess
        }?.let { Host(o.name, it, o.port, usb = false, fp = o.fp) }
    }

    /** Google's code scanner (no camera permission, runs in Play services). */
    /** Opens the open-source scanner; set by the activity, which owns the result callback. */
    var fallbackScanner: (() -> Unit)? = null

    /**
     * Google's scanner when Play services are there (no camera permission, nothing to bundle);
     * the open-source one otherwise, or when Google's fails to start.
     */
    fun scan(ctx: Context, onResult: (Boolean) -> Unit) {
        val gms = runCatching {
            com.google.android.gms.common.GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(ctx) ==
                com.google.android.gms.common.ConnectionResult.SUCCESS
        }.getOrDefault(false)
        if (!gms) {
            fallbackScanner?.invoke()
            return
        }
        val options = com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(com.google.mlkit.vision.barcode.common.Barcode.FORMAT_QR_CODE)
            .build()
        com.google.mlkit.vision.codescanner.GmsBarcodeScanning.getClient(ctx, options).startScan()
            .addOnSuccessListener { b -> onResult(offer(b.rawValue?.let(Uri::parse), scanned = true)) }
            .addOnFailureListener { fallbackScanner?.invoke() ?: onResult(false) }
    }
}
