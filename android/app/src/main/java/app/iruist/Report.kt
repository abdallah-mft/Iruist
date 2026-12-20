package app.iruist

import android.content.Context
import android.content.Intent
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.MediaCodecList
import android.os.Build

/**
 * A plain-text report for bug reports: the phone, its cameras and video encoders, what the
 * app found on the network and the last error. Addresses keep only their network part, and
 * PC names are left out.
 */
object Report {
    fun build(ctx: Context): String = buildString {
        val version = runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull()
        appendLine("Iruist app $version")
        appendLine("Phone: ${Build.MANUFACTURER} ${Build.MODEL} (${Build.DEVICE}), Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
        appendLine("Language: ${java.util.Locale.getDefault().toLanguageTag()}")
        val gms = runCatching {
            com.google.android.gms.common.GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(ctx)
        }.getOrNull()
        appendLine("Google Play services: ${if (gms == 0) "yes" else "no ($gms)"}")

        appendLine()
        appendLine("Cameras:")
        runCatching {
            val cm = ctx.getSystemService(CameraManager::class.java)
            for (id in cm.cameraIdList) {
                val c = cm.getCameraCharacteristics(id)
                val facing = when (c.get(CameraCharacteristics.LENS_FACING)) {
                    CameraCharacteristics.LENS_FACING_BACK -> "back"
                    CameraCharacteristics.LENS_FACING_FRONT -> "front"
                    else -> "external"
                }
                val level = when (c.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)) {
                    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LEGACY -> "legacy"
                    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LIMITED -> "limited"
                    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_FULL -> "full"
                    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_3 -> "level 3"
                    else -> "external"
                }
                val caps = c.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)?.toList().orEmpty()
                val manual = CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR in caps
                val fps = c.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)?.maxOfOrNull { it.upper }
                val focal = c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.joinToString("/") { "%.1f".format(it) }
                appendLine("  $id: $facing, $level, manual ${if (manual) "yes" else "no"}, up to $fps fps, focal $focal mm")
            }
        }.onFailure { appendLine("  unavailable: ${it.javaClass.simpleName}") }

        appendLine()
        appendLine("Video encoders:")
        runCatching {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { it.isEncoder }.forEach { info ->
                val types = info.supportedTypes.filter { it == "video/avc" || it == "video/hevc" }
                if (types.isEmpty()) return@forEach
                val hw = if (Build.VERSION.SDK_INT >= 29) (if (info.isHardwareAccelerated) "hardware" else "software") else "?"
                appendLine("  ${info.name}: ${types.joinToString()} ($hw)")
            }
        }

        appendLine()
        appendLine("Network: ${Discovery.ownAddresses().joinToString { it.hostAddress.orEmpty().substringBeforeLast('.') + ".x" }.ifEmpty { "no private IPv4" }}")
        val hosts = Engine.lastHosts
        appendLine("PCs found: ${hosts.count { !it.usb }} on Wi-Fi${if (hosts.any { it.usb }) ", 1 over USB" else ""}")
        val s = Engine.status.value
        appendLine("State: ${s.phase}${s.host?.let { if (it.usb) " (USB)" else " (Wi-Fi)" } ?: ""}")
        Engine.lastError?.let { appendLine("Last connection error: $it") }
        Engine.drops.takeIf { it.isNotEmpty() }?.let { d -> appendLine("Links lost:"); d.forEach { appendLine("  $it") } }

        listOf("crash.txt", "last_crash.txt").map { java.io.File(ctx.filesDir, it) }.firstOrNull { it.exists() }?.let {
            appendLine()
            appendLine("Last crash:")
            appendLine(it.readText().take(4000))
        }
    }

    /** Hand the report to any app: mail, chat, notes. */
    fun share(ctx: Context) {
        val text = build(ctx)
        val send = Intent(Intent.ACTION_SEND).setType("text/plain")
            .putExtra(Intent.EXTRA_SUBJECT, "Iruist report")
            .putExtra(Intent.EXTRA_TEXT, text)
        runCatching { ctx.startActivity(Intent.createChooser(send, tr("Send report")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
}
