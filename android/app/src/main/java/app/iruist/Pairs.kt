package app.iruist

import android.content.Context
import android.content.SharedPreferences

/**
 * PCs this phone is paired with, by PC name: the token the PC gave us and the
 * fingerprint of its TLS key (pinned, so another machine cannot pose as it).
 */
object Pairs {
    private lateinit var prefs: SharedPreferences

    fun init(ctx: Context) {
        prefs = ctx.getSharedPreferences("pairs", Context.MODE_PRIVATE)
    }

    fun token(pc: String): String? = prefs.getString("t:$pc", null)
    fun pin(pc: String): String? = prefs.getString("p:$pc", null)

    fun save(pc: String, token: String, fp: String?) {
        prefs.edit().putString("t:$pc", token).apply { if (fp != null) putString("p:$pc", fp) }.apply()
    }

    fun forget(pc: String) {
        prefs.edit().remove("t:$pc").remove("p:$pc").apply()
    }
}
