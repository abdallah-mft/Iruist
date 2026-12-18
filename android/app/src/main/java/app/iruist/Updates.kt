package app.iruist

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Looks for a newer release of the app on GitHub. The user installs it from the browser. */
object Updates {
    /** Website with the downloads for the phone and the PC. */
    const val SITE = "https://iruist.w-meftah.workers.dev/"
    private const val API = "https://api.github.com/repos/abdallah-mft/Iruist/releases/latest"

    private val _latest = MutableStateFlow<String?>(null)
    /** Newer version number, or null when this one is current. */
    val latest: StateFlow<String?> = _latest

    private fun parse(v: String) = v.trim().removePrefix("v").split('.', '-', '+').take(3).map { it.toIntOrNull() ?: 0 }

    fun newer(a: String, b: String): Boolean {
        val (x, y) = parse(a) to parse(b)
        for (i in 0 until maxOf(x.size, y.size)) {
            val d = x.getOrElse(i) { 0 } - y.getOrElse(i) { 0 }
            if (d != 0) return d > 0
        }
        return false
    }

    /** At most one network check every 12 hours; the last answer is remembered in between. */
    suspend fun check(ctx: Context) = withContext(Dispatchers.IO) {
        val mine = runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull() ?: return@withContext
        val prefs = ctx.getSharedPreferences("updates", Context.MODE_PRIVATE)
        var tag = prefs.getString("tag", null)
        if (tag == null || System.currentTimeMillis() - prefs.getLong("at", 0) > 12 * 3600_000L) {
            runCatching {
                val c = URL(API).openConnection() as HttpURLConnection
                c.connectTimeout = 10_000
                c.readTimeout = 10_000
                c.setRequestProperty("Accept", "application/vnd.github+json")
                c.setRequestProperty("User-Agent", "Iruist-android")
                c.inputStream.bufferedReader().use { JSONObject(it.readText()).getString("tag_name") }
            }.onSuccess {
                tag = it
                prefs.edit().putString("tag", it).putLong("at", System.currentTimeMillis()).apply()
            }
        }
        _latest.value = tag?.takeIf { newer(it, mine) }?.removePrefix("v")
    }
}
