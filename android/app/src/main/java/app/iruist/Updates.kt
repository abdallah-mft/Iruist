package app.iruist

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * Looks for a newer release on GitHub and installs it when the user asks.
 * The APK is checked against the release's SHA256SUMS.txt, then Android shows its own
 * install confirmation: nothing is installed without the user's tap.
 */
object Updates {
    /** Website with the downloads for the phone and the PC. */
    const val SITE = "https://iruist.w-meftah.workers.dev/"
    private const val API = "https://api.github.com/repos/abdallah-mft/Iruist/releases/latest"
    private const val DOWNLOADS = "https://github.com/abdallah-mft/Iruist/releases/download/"

    private val _latest = MutableStateFlow<String?>(null)
    /** Newer version number, or null when this one is current. */
    val latest: StateFlow<String?> = _latest

    /** null = idle, "0".."100" = downloading percent, "install" = waiting for Android, else an error. */
    private val _progress = MutableStateFlow<String?>(null)
    val progress: StateFlow<String?> = _progress

    private fun parse(v: String) = v.trim().removePrefix("v").split('.', '-', '+').take(3).map { it.toIntOrNull() ?: 0 }

    fun newer(a: String, b: String): Boolean {
        val (x, y) = parse(a) to parse(b)
        for (i in 0 until maxOf(x.size, y.size)) {
            val d = x.getOrElse(i) { 0 } - y.getOrElse(i) { 0 }
            if (d != 0) return d > 0
        }
        return false
    }

    private fun get(url: String, timeout: Int = 10_000): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = timeout
            readTimeout = timeout
            setRequestProperty("User-Agent", "Iruist-android")
        }

    /** Answer of the last check the user asked for: null, "checking", "current", "failed". */
    private val _manual = MutableStateFlow<String?>(null)
    val manual: StateFlow<String?> = _manual

    /** "Check for updates": asks GitHub now, whatever the 12-hour limit says. */
    suspend fun checkNow(ctx: Context) {
        _manual.value = "checking"
        val ok = check(ctx, force = true)
        _manual.value = when {
            !ok -> "failed"
            _latest.value != null -> null
            else -> "current"
        }
    }

    /** At most one network check every 12 hours; the last answer is remembered in between. Returns false when GitHub could not be reached. */
    suspend fun check(ctx: Context, force: Boolean = false): Boolean = withContext(Dispatchers.IO) {
        val mine = runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull() ?: return@withContext false
        val prefs = ctx.getSharedPreferences("updates", Context.MODE_PRIVATE)
        var ok = true
        if (force || prefs.getString("tag", null) == null || System.currentTimeMillis() - prefs.getLong("at", 0) > 12 * 3600_000L) {
            ok = runCatching {
                val c = get(API).apply { setRequestProperty("Accept", "application/vnd.github+json") }
                val r = c.inputStream.bufferedReader().use { JSONObject(it.readText()) }
                val assets = r.getJSONArray("assets")
                fun asset(name: String): String? = (0 until assets.length()).map { assets.getJSONObject(it) }
                    .firstOrNull { it.optString("name") == name }?.optString("browser_download_url")
                    ?.takeIf { it.startsWith(DOWNLOADS) }
                prefs.edit()
                    .putString("tag", r.getString("tag_name"))
                    .putString("apk", asset("Iruist.apk"))
                    .putString("sums", asset("SHA256SUMS.txt"))
                    .putLong("at", System.currentTimeMillis())
                    .apply()
            }.isSuccess
        }
        _latest.value = prefs.getString("tag", null)?.takeIf { newer(it, mine) }?.removePrefix("v")
        ok
    }

    private fun openSite(ctx: Context) {
        runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(SITE)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    /**
     * Download, verify and hand the APK to Android's installer. The first time, Android asks
     * the user to allow installs from Iruist; after that they tap Update again.
     */
    suspend fun install(ctx: Context) {
        if (_progress.value?.toIntOrNull() != null || _progress.value == "install") return
        if (Build.VERSION.SDK_INT >= 26 && !ctx.packageManager.canRequestPackageInstalls()) {
            runCatching {
                ctx.startActivity(
                    Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}"))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
            }.onFailure { openSite(ctx) }
            return
        }
        val prefs = ctx.getSharedPreferences("updates", Context.MODE_PRIVATE)
        val apkUrl = prefs.getString("apk", null)
        val sumsUrl = prefs.getString("sums", null)
        if (apkUrl == null || sumsUrl == null) { openSite(ctx); return }
        _progress.value = "0"
        val result = withContext(Dispatchers.IO) {
            runCatching {
                val want = get(sumsUrl).inputStream.bufferedReader().use { it.readText() }.lines()
                    .map { it.trim().split(Regex("\\s+")) }
                    .firstOrNull { it.size >= 2 && it[1].removePrefix("*") == "Iruist.apk" }?.get(0)?.lowercase()
                    ?: error(tr("The release has no checksum for the app"))
                val file = File(ctx.cacheDir, "update.apk")
                val c = get(apkUrl, 30_000)
                val total = c.contentLengthLong
                val md = MessageDigest.getInstance("SHA-256")
                c.inputStream.use { inp ->
                    file.outputStream().use { out ->
                        val buf = ByteArray(64 * 1024)
                        var done = 0L
                        while (true) {
                            val n = inp.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            md.update(buf, 0, n)
                            done += n
                            if (total > 0) _progress.value = (done * 100 / total).toInt().coerceIn(0, 99).toString()
                        }
                    }
                }
                val got = md.digest().joinToString("") { "%02x".format(it) }
                if (got != want) { file.delete(); error(tr("The download is damaged. Try again")) }
                file
            }
        }
        result.onFailure { _progress.value = it.message ?: tr("Download failed"); return }
        val file = result.getOrThrow()
        _progress.value = "install"
        withContext(Dispatchers.IO) {
            runCatching {
                val installer = ctx.packageManager.packageInstaller
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
                val id = installer.createSession(params)
                installer.openSession(id).use { s ->
                    s.openWrite("iruist", 0, file.length()).use { out -> file.inputStream().use { it.copyTo(out) }; s.fsync(out) }
                    val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                    val pi = PendingIntent.getBroadcast(ctx, 0, Intent(ctx, InstallResult::class.java).setPackage(ctx.packageName), flags)
                    s.commit(pi.intentSender)
                }
            }.onFailure { _progress.value = it.message ?: tr("Could not start the installer") }
        }
    }

    internal fun finished(error: String?) {
        _progress.value = error
    }

    /** Android reports back here: show its confirmation, or the error. */
    class InstallResult : BroadcastReceiver() {
        override fun onReceive(ctx: Context, intent: Intent) {
            when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
                PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                    @Suppress("DEPRECATION")
                    val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                    confirm?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    runCatching { ctx.startActivity(confirm) }.onFailure { finished(tr("Could not open the installer")) }
                }
                PackageInstaller.STATUS_SUCCESS -> finished(null)
                PackageInstaller.STATUS_FAILURE_ABORTED -> finished(null) // the user said no
                else -> finished(intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "Install failed")
            }
        }
    }
}
