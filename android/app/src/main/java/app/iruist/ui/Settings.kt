package app.iruist.ui

import app.iruist.tr
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.iruist.Engine
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

private val WB = listOf(
    "auto" to "Auto", "2800" to "Tungsten", "4000" to "Fluorescent",
    "5500" to "Daylight", "6500" to "Cloudy", "7500" to "Shade", "manual" to "Custom",
)

private fun JSONObject.range(key: String): Pair<Float, Float>? =
    optJSONObject(key)?.let { it.optDouble("min").toFloat() to it.optDouble("max").toFloat() }

private fun shutterLabel(units: Float): String {
    val s = units * 1e-4f
    return if (s >= 0.5f) "%.1fs".format(s) else "1/${(1 / s).roundToInt()}"
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsPanel(state: JSONObject, caps: JSONObject?, onClose: () -> Unit) {
    val set: (String, Any?) -> Unit = { k, v -> Engine.set(mapOf(k to v)) }
    val track = caps?.optJSONObject("track") ?: JSONObject()
    Column(Modifier.fillMaxHeight().fillMaxWidth().background(C.bg0)) {
        Row(Modifier.fillMaxWidth().height(56.dp).padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr("Settings"), style = T.title.copy(fontSize = androidx.compose.ui.unit.TextUnit(26f, androidx.compose.ui.unit.TextUnitType.Sp)), modifier = Modifier.weight(1f))
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(8.dp)).clickable(onClick = onClose), contentAlignment = Alignment.Center) {
                Icon(Ic.close, tr("Close settings"), tint = C.ink, modifier = Modifier.size(22.dp))
            }
        }
        val line = C.line
        Box(Modifier.fillMaxWidth().height(2.dp).drawBehind { dashedLine(0f, line) })
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 32.dp)) {

            // Lens
            val devices = caps?.optJSONArray("devices") ?: JSONArray()
            Group("Lens") {
                if (devices.length() > 1) {
                    val opts = (0 until devices.length()).map { devices.getJSONObject(it).let { d -> d.optString("id") to d.optString("label") } }
                    ChoiceRow("Camera", opts, state.optString("deviceId")) { set("deviceId", it) }
                }
                track.range("zoom")?.let { (mn, mx) ->
                    val z = if (state.isNull("zoom")) 1f else state.optDouble("zoom", 1.0).toFloat()
                    SliderRow("Optical zoom", z, mn, mx, { "%.1fx".format(it) }, log = mn > 0) { set("zoom", it.toDouble()) }
                }
                if (track.optBoolean("torch")) SwitchRow("Flashlight", state.optBoolean("torch")) { set("torch", it) }
            }

            // Framing
            Group("Framing") {
                if (track.optBoolean("faces")) SwitchRow("Auto-framing", state.optBoolean("autoframe")) { set("autoframe", it) }
                SliderRow("Zoom", state.optDouble("ez", 1.0).toFloat(), 1f, 8f, { "%.1fx".format(it) }, log = true) { set("ez", it.toDouble()) }
                Spacer(Modifier.height(4.dp))
                Button("Recenter", icon = Ic.recenter) { Engine.set(mapOf("ez" to 1.0, "cx" to 0.5, "cy" to 0.5)) }
                val presets = state.optJSONArray("presets") ?: JSONArray()
                if (presets.length() > 0) {
                    Spacer(Modifier.height(12.dp))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (i in 0 until presets.length()) {
                            val p = presets.getJSONObject(i)
                            PresetChip(p.optString("name"), onGo = {
                                val m = mutableMapOf<String, Any?>("ez" to p.optDouble("ez", 1.0), "cx" to p.optDouble("cx", 0.5), "cy" to p.optDouble("cy", 0.5))
                                p.optString("deviceId").takeIf { it.isNotEmpty() && it != "null" && it != state.optString("deviceId") }?.let { m["deviceId"] = it }
                                Engine.set(m)
                            }, onDelete = {
                                val next = JSONArray()
                                for (j in 0 until presets.length()) if (j != i) next.put(presets.get(j))
                                set("presets", next)
                            })
                        }
                    }
                }
                Spacer(Modifier.height(12.dp))
                var name by remember { mutableStateOf("") }
                val save = {
                    if (presets.length() < 16) {
                        val next = JSONArray(presets.toString())
                        next.put(JSONObject().put("name", name.trim().ifEmpty { "Shot ${presets.length() + 1}" }.take(24))
                            .put("ez", state.optDouble("ez", 1.0)).put("cx", state.optDouble("cx", 0.5)).put("cy", state.optDouble("cy", 0.5))
                            .put("deviceId", state.optString("deviceId")))
                        set("presets", next)
                        name = ""
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.weight(1f).height(44.dp).sketch(fill = C.surface, seed = 52).padding(horizontal = 12.dp), contentAlignment = Alignment.CenterStart) {
                        if (name.isEmpty()) Text(tr("Preset name"), style = T.body2.copy(color = C.text3))
                        BasicTextField(
                            value = name, onValueChange = { name = it.take(24) }, singleLine = true, textStyle = T.body,
                            cursorBrush = SolidColor(C.accent),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            keyboardActions = KeyboardActions(onDone = { save() }),
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    Button("Save shot", icon = Ic.plus) { save() }
                }
            }

            // Exposure
            val ev = track.optJSONObject("exposureCompensation")
            val iso = track.range("iso")
            val shutter = track.range("exposureTime")
            if (ev != null || iso != null || shutter != null) Group("Exposure") {
                ev?.let {
                    SliderRow("Exposure", state.optDouble("ev", 0.0).toFloat(), it.optDouble("min").toFloat(), it.optDouble("max").toFloat(),
                        { v -> (if (v > 0) "+" else "") + "%.1f".format(v) }) { v -> set("ev", v.toDouble()) }
                }
                SwitchRow("Lock exposure", state.optBoolean("aeLock")) { set("aeLock", it) }
                iso?.let { (mn, mx) ->
                    val cur = state.optDouble("iso", 0.0).toFloat()
                    SwitchRow("Auto ISO", cur <= 0f) { auto -> set("iso", if (auto) 0 else kotlin.math.sqrt(mn * mx).roundToInt()) }
                    SliderRow("ISO", if (cur > 0) cur else mn, mn.coerceAtLeast(1f), mx, { "${it.roundToInt()}" }, log = true, enabled = cur > 0) { set("iso", it.roundToInt()) }
                }
                shutter?.let { (mn, mx) ->
                    val cur = state.optDouble("shutter", 0.0).toFloat()
                    SwitchRow("Auto shutter", cur <= 0f) { auto -> set("shutter", if (auto) 0 else 333.0.coerceIn(mn.toDouble(), mx.toDouble())) }
                    SliderRow("Shutter", if (cur > 0) cur else mn, mn, mx, ::shutterLabel, log = true, enabled = cur > 0) { set("shutter", it.toDouble()) }
                }
            }

            // Focus
            track.range("focusDistance")?.let { (mn, mx) ->
                Group("Focus") {
                    val manual = state.optString("focus") == "manual"
                    SwitchRow("Autofocus", !manual) { auto -> Engine.set(mapOf("focus" to if (auto) "auto" else "manual", "focusDistance" to state.optDouble("focusDistance", mn.toDouble()))) }
                    SliderRow("Distance", state.optDouble("focusDistance", mn.toDouble()).toFloat(), mn, mx,
                        { if (it < 0.05f) tr("Far") else "%.1f m".format(1f / it) }, enabled = manual) { set("focusDistance", it.toDouble()) }
                }
            }

            // White balance
            if (track.has("colorTemperature")) Group("White balance") {
                val k = state.optInt("kelvin", 5500)
                val sel = if (state.optString("wb") != "manual") "auto" else WB.firstOrNull { it.first == k.toString() }?.first ?: "manual"
                ChoiceRow("Mode", WB, sel) { v ->
                    when (v) {
                        "auto" -> set("wb", "auto")
                        "manual" -> set("wb", "manual")
                        else -> Engine.set(mapOf("wb" to "manual", "kelvin" to v.toInt()))
                    }
                }
                SliderRow("Temperature", k.toFloat(), 2800f, 7500f, { "${it.roundToInt()}K" }, enabled = state.optString("wb") == "manual") { set("kelvin", it.roundToInt()) }
            }

            // Image
            val names = mapOf("auto" to "Auto", "50" to "50 Hz (Europe, Africa, Asia)", "60" to "60 Hz (Americas)", "off" to "Off", "fast" to "Fast", "hq" to "High quality")
            fun opts(key: String) = track.optJSONArray(key)?.let { a -> (0 until a.length()).map { a.getString(it) }.map { it to (names[it] ?: it) } }
            val flicker = opts("antibanding"); val nr = opts("noiseReduction"); val edge = opts("edge")
            if (flicker != null || nr != null || edge != null || track.optBoolean("ois") || track.optBoolean("eis")) Group("Image") {
                flicker?.let { ChoiceRow("Anti-flicker", it, state.optString("flicker", "auto")) { v -> set("flicker", v) } }
                if (track.optBoolean("ois")) SwitchRow("Optical stabilization", state.optBoolean("ois", true)) { set("ois", it) }
                if (track.optBoolean("eis")) SwitchRow("Digital stabilization", state.optBoolean("eis", false)) { set("eis", it) }
                nr?.let { ChoiceRow("Noise reduction", it, state.optString("nr", "fast")) { v -> set("nr", v) } }
                edge?.let { ChoiceRow("Sharpness", it, state.optString("sharp", "fast")) { v -> set("sharp", v) } }
            }

            // Quality
            Group("Quality") {
                val modes = caps?.optJSONArray("modes") ?: JSONArray()
                if (modes.length() > 0) {
                    val opts = (0 until modes.length()).map { modes.getJSONObject(it) }.map { m ->
                        "${m.optInt("w")}x${m.optInt("h")}@${m.optInt("fps")}" to "${m.optInt("h")}p · ${m.optInt("fps")} fps"
                    }
                    ChoiceRow("Resolution", opts, "${state.optInt("width")}x${state.optInt("height")}@${state.optInt("fps")}") { v ->
                        val (wh, fps) = v.split("@"); val (w, h) = wh.split("x")
                        Engine.set(mapOf("width" to w.toInt(), "height" to h.toInt(), "fps" to fps.toInt()))
                    }
                }
                val maxBr = (caps?.optInt("maxBitrate", 40000) ?: 40000).toFloat()
                SliderRow("Bitrate", state.optInt("bitrate", 8000).toFloat(), 1000f, maxBr, { "%.1f Mb".format(it / 1000) }) { set("bitrate", (it / 500).roundToInt() * 500) }
                SwitchRow("Adapt to Wi-Fi", state.optBoolean("abr", true)) { set("abr", it) }
                SwitchRow("Keep full frame rate", state.optBoolean("fpsLock", true)) { set("fpsLock", it) }
            }

            // Orientation
            Group("Orientation") {
                SegmentRow("Rotate", listOf("0" to "0°", "90" to "90°", "180" to "180°", "270" to "270°"), state.optInt("rot", 0).toString()) { set("rot", it.toInt()) }
                SwitchRow("Mirror", state.optBoolean("mirror")) { set("mirror", it) }
                SwitchRow("Flip vertical", state.optBoolean("flip")) { set("flip", it) }
                SwitchRow("Thirds grid", state.optBoolean("grid")) { set("grid", it) }
            }

            Group("Phone") {
                SwitchRow("Microphone", state.optBoolean("mic", true)) { set("mic", it) }
                SwitchRow("Voice cleanup", state.optBoolean("noise", true)) { set("noise", it) }
                SwitchRow("Black screen", state.optBoolean("stealth")) { set("stealth", it) }
                val prefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("iruist", android.content.Context.MODE_PRIVATE)
                var autoDim by remember { mutableStateOf(prefs.getBoolean("autoDim", true)) }
                SwitchRow("Auto black screen after 30 s", autoDim) { autoDim = it; prefs.edit().putBoolean("autoDim", it).apply() }
                SegmentRow("Theme", listOf("system" to "Auto", "dark" to "Dark", "light" to "Light"), Theme.choice) { Theme.set(it) }
                Spacer(Modifier.height(8.dp))
                val ctx = androidx.compose.ui.platform.LocalContext.current
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button("Disconnect", icon = Ic.power) { Engine.disconnect() }
                    Button("Send report") { app.iruist.Report.share(ctx) }
                }
            }
        }
    }
}

@Composable
private fun PresetChip(name: String, onGo: () -> Unit, onDelete: () -> Unit) {
    Row(Modifier.height(40.dp).sketch(fill = C.goldFill, seed = name.hashCode()), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.fillMaxHeight().clickable(onClick = onGo).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
            Text(name, style = T.button.copy(fontSize = androidx.compose.ui.unit.TextUnit(15f, androidx.compose.ui.unit.TextUnitType.Sp)))
        }
        Box(Modifier.fillMaxHeight().clickable(onClick = onDelete).padding(horizontal = 8.dp), contentAlignment = Alignment.Center) {
            Icon(Ic.close, tr("Delete {0}", name), tint = C.ink, modifier = Modifier.size(16.dp))
        }
    }
}
