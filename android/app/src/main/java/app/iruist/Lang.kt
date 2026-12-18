package app.iruist

import android.content.Context
import org.json.JSONObject

/**
 * Translations, shared with the PC app (i18n/lang in the repository). The English
 * text is the key: tr("Connect") is the text in the phone's language (or the
 * language chosen for Iruist in Android's settings), English when missing.
 */
object Lang {
    private val SUPPORTED = setOf("ar", "bn", "de", "es", "fa", "fr", "hi", "id", "it", "ja", "ko", "pl", "pt", "ru", "th", "tr", "ur", "vi", "zh")
    @Volatile private var dict: Map<String, String> = emptyMap()
    @Volatile private var loaded: String? = null

    fun init(ctx: Context) {
        val l = ctx.resources.configuration.locales[0]
        // Older Android reports Indonesian as "in".
        val code = when (val c = l.language) { "in" -> "id"; else -> c }
        if (code == loaded) return
        loaded = code
        dict = if (code !in SUPPORTED) emptyMap() else runCatching {
            val o = JSONObject(ctx.assets.open("lang/$code.json").bufferedReader().use { it.readText() })
            o.keys().asSequence().associateWith { o.getString(it) }
        }.getOrDefault(emptyMap())
    }

    fun t(s: String, vararg args: Any?): String {
        var r = dict[s] ?: s
        args.forEachIndexed { i, a -> r = r.replace("{$i}", a.toString()) }
        return r
    }
}

fun tr(s: String, vararg args: Any?): String = Lang.t(s, *args)
