package app.iruist.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.exp
import kotlin.math.ln

/** Graphite instrument palette, shared with the desktop panel. */
object C {
    val bg0 = Color(0xFF0F0F10)
    val bg1 = Color(0xFF141415)
    val bg2 = Color(0xFF19191B)
    val bg3 = Color(0xFF232325)
    val line = Color(0x14EDEDED)
    val line2 = Color(0x24EDEDED)
    val text1 = Color(0xFFEDEDED)
    val text2 = Color(0xFFA1A1A6)
    val text3 = Color(0xFF85858B)
    val accent = Color(0xFFF0A531)
    val accentInk = Color(0xFF1A1406)
    val tally = Color(0xFFE5484D)
    val ok = Color(0xFF4CC38A)
}

val Mono = FontFamily.Monospace

object T {
    val label = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, color = C.text3, fontWeight = FontWeight.Medium)
    val body = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, color = C.text1)
    val body2 = TextStyle(fontSize = 13.sp, lineHeight = 18.sp, color = C.text2)
    val value = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, color = C.text2, fontFamily = Mono)
    val title = TextStyle(fontSize = 28.sp, lineHeight = 34.sp, color = C.text1, fontWeight = FontWeight.Medium)
}

@Composable
fun IruistTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = C.accent, onPrimary = C.accentInk, background = C.bg1, surface = C.bg0,
            onSurface = C.text1, onBackground = C.text1, surfaceVariant = C.bg3, outline = C.line2,
        ),
        content = content,
    )
}

// ---------- icons (lucide-style strokes on a 24 grid) ----------

object Ic {
    private fun v(name: String, d: String) = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).addPath(
        pathData = addPathNodes(d), fill = null, stroke = SolidColor(Color.White),
        strokeLineWidth = 1.6f, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
    ).build()

    val recenter = v("recenter", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 3v4M12 17v4M3 12h4M17 12h4")
    val lens = v("lens", "M4 9h13l-3-3M20 15H7l3 3")
    val torch = v("torch", "M8 3h8v4l-2 3v11h-4V10L8 7zM12 14v2")
    val moon = v("moon", "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z")
    val sliders = v("sliders", "M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4")
    val close = v("close", "M6 6l12 12M18 6L6 18")
    val plus = v("plus", "M12 5v14M5 12h14")
    val power = v("power", "M12 3v8M6.4 6.6a8 8 0 1 0 11.2 0")
    val chevron = v("chevron", "M6 9l6 6l6-6")
}

// ---------- controls ----------

@Composable
fun RoundButton(icon: ImageVector, label: String, on: Boolean = false, onClick: () -> Unit) {
    Box(
        Modifier.size(44.dp).clip(CircleShape)
            .background(if (on) C.text1 else Color(0xB80F0F10))
            .border(1.dp, if (on) Color.Transparent else Color(0x24FFFFFF), CircleShape)
            .clickable(onClickLabel = label, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = label, tint = if (on) C.bg0 else C.text1, modifier = Modifier.size(20.dp))
    }
}

@Composable
fun Button(text: String, primary: Boolean = false, icon: ImageVector? = null, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier.height(36.dp).clip(shape)
            .background(if (primary) C.text1 else C.bg3)
            .border(1.dp, if (primary) Color.Transparent else C.line, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
    ) {
        if (icon != null) Icon(icon, null, tint = if (primary) C.bg0 else C.text1, modifier = Modifier.size(16.dp))
        Text(text, style = T.body.copy(color = if (primary) C.bg0 else C.text1, fontWeight = if (primary) FontWeight.Medium else FontWeight.Normal))
    }
}

@Composable
fun Group(title: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
        Text(title, style = T.label)
        Spacer(Modifier.height(8.dp))
        content()
    }
    Box(Modifier.fillMaxWidth().height(1.dp).background(C.line))
}

@Composable
private fun Row36(label: String, content: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = T.body2, modifier = Modifier.width(100.dp))
        content()
    }
}

/**
 * Slider that follows the finger locally and sends at most ~30 updates per second.
 * `log` maps the track logarithmically (zoom, ISO, shutter).
 */
@Composable
fun SliderRow(
    label: String, value: Float, min: Float, max: Float,
    format: (Float) -> String, log: Boolean = false, enabled: Boolean = true, onChange: (Float) -> Unit,
) {
    val useLog = log && min > 0f
    fun toPos(v: Float) = if (useLog) ln(v) else v
    fun fromPos(p: Float) = if (useLog) exp(p) else p
    var dragging by remember { mutableStateOf(false) }
    var local by remember { mutableFloatStateOf(value) }
    var lastSent by remember { mutableLongStateOf(0L) }
    val shown = if (dragging) local else value.coerceIn(min, max)
    Row36(label) {
        Slider(
            value = toPos(shown.coerceIn(min, max)),
            onValueChange = {
                dragging = true
                local = fromPos(it)
                val now = System.currentTimeMillis()
                if (now - lastSent > 33) { lastSent = now; onChange(local) }
            },
            onValueChangeFinished = { dragging = false; onChange(local) },
            valueRange = toPos(min)..toPos(max),
            enabled = enabled && max > min,
            colors = SliderDefaults.colors(
                thumbColor = C.text1, activeTrackColor = C.accent, inactiveTrackColor = C.bg3,
                disabledThumbColor = C.text3, disabledActiveTrackColor = C.bg3, disabledInactiveTrackColor = C.bg3,
                activeTickColor = Color.Transparent, inactiveTickColor = Color.Transparent,
            ),
            modifier = Modifier.weight(1f),
        )
        Text(format(shown), style = T.value, modifier = Modifier.width(64.dp).padding(start = 8.dp))
    }
}

@Composable
fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 40.dp).clickable { onChange(!checked) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = T.body2, modifier = Modifier.weight(1f))
        Switch(
            checked = checked, onCheckedChange = onChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = C.accentInk, checkedTrackColor = C.accent, checkedBorderColor = C.accent,
                uncheckedThumbColor = C.text2, uncheckedTrackColor = C.bg3, uncheckedBorderColor = C.line2,
            ),
        )
    }
}

@Composable
fun ChoiceRow(label: String, options: List<Pair<String, String>>, selected: String?, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row36(label) {
        Box(Modifier.weight(1f)) {
            val shape = RoundedCornerShape(8.dp)
            Row(
                Modifier.fillMaxWidth().height(36.dp).clip(shape).background(C.bg3).border(1.dp, C.line, shape)
                    .clickable { open = true }.padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(options.firstOrNull { it.first == selected }?.second ?: "—", style = T.body, modifier = Modifier.weight(1f))
                Icon(Ic.chevron, null, tint = C.text3, modifier = Modifier.size(16.dp))
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }, modifier = Modifier.background(C.bg2)) {
                options.forEach { (v, t) ->
                    DropdownMenuItem(text = { Text(t, style = T.body) }, onClick = { open = false; onPick(v) })
                }
            }
        }
    }
}

@Composable
fun SegmentRow(label: String, options: List<Pair<String, String>>, selected: String, onPick: (String) -> Unit) {
    Row36(label) {
        val shape = RoundedCornerShape(8.dp)
        Row(Modifier.weight(1f).height(32.dp).clip(shape).background(C.bg0).border(1.dp, C.line, shape).padding(2.dp)) {
            options.forEach { (v, t) ->
                val on = v == selected
                Box(
                    Modifier.weight(1f).height(28.dp).clip(RoundedCornerShape(6.dp))
                        .background(if (on) C.bg3 else Color.Transparent)
                        .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onPick(v) },
                    contentAlignment = Alignment.Center,
                ) { Text(t, style = T.body2.copy(color = if (on) C.text1 else C.text2)) }
            }
        }
    }
}

@Composable
fun Dot(color: Color) = Box(Modifier.size(8.dp).clip(CircleShape).background(color))
