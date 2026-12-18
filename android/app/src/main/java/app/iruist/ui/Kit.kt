package app.iruist.ui

import app.iruist.tr
import android.content.Context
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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.iruist.R
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.sin

// ---------- themes ----------

data class Palette(
    val paper: Color, val surface: Color, val sunk: Color,
    val ink: Color, val muted: Color, val faint: Color,
    val accent: Color, val gold: Color, val ok: Color, val red: Color,
    val accentFill: Color, val goldFill: Color, val okFill: Color, val redFill: Color,
    val knob: Color, val onAccent: Color, val dark: Boolean,
)

/** Midnight Gothic: lavender, muted gold, sage on midnight. */
val MidnightGothic = Palette(
    paper = Color(0xFF0B0F1D), surface = Color(0xFF141A2D), sunk = Color(0xFF0F1425),
    ink = Color(0xFFECEAF6), muted = Color(0xFFB4B6CC), faint = Color(0xFF858AA6),
    accent = Color(0xFFCFCAFF), gold = Color(0xFFFAE3AE), ok = Color(0xFF9CC7A4), red = Color(0xFFFFA8A8),
    accentFill = Color(0xFF2F2B5E), goldFill = Color(0xFF4D4120), okFill = Color(0xFF1F3F32), redFill = Color(0xFF5A2430),
    knob = Color(0xFFFAE3AE), onAccent = Color(0xFF0B0F1D), dark = true,
)

/** Antique Parchment: indigo, antique gold, forest green on paper. */
val AntiqueParchment = Palette(
    paper = Color(0xFFF7F3E8), surface = Color(0xFFFFFDF7), sunk = Color(0xFFEFE9DA),
    ink = Color(0xFF1E1B2E), muted = Color(0xFF5A5568), faint = Color(0xFF8A8496),
    accent = Color(0xFF4A3DB5), gold = Color(0xFF9A6710), ok = Color(0xFF2B7A4B), red = Color(0xFFB92626),
    accentFill = Color(0xFFDAD5FF), goldFill = Color(0xFFF6E3B4), okFill = Color(0xFFCDEBD5), redFill = Color(0xFFFFD0D0),
    knob = Color(0xFFF6E3B4), onAccent = Color(0xFFFFFFFF), dark = false,
)

/** Theme choice: "system", "dark" or "light". Reads in composition recompose on change. */
object Theme {
    var choice by mutableStateOf("system")
        private set
    var systemDark by mutableStateOf(true)
    private var prefs: android.content.SharedPreferences? = null

    fun init(ctx: Context) {
        prefs = ctx.getSharedPreferences("iruist", Context.MODE_PRIVATE)
        choice = prefs?.getString("theme", "system") ?: "system"
    }

    fun set(v: String) {
        choice = v
        prefs?.edit()?.putString("theme", v)?.apply()
    }

    val palette: Palette get() = when (choice) {
        "dark" -> MidnightGothic
        "light" -> AntiqueParchment
        else -> if (systemDark) MidnightGothic else AntiqueParchment
    }
}

/** Current palette tokens. */
object C {
    private val p get() = Theme.palette
    val paper get() = p.paper
    val surface get() = p.surface
    val sunk get() = p.sunk
    val ink get() = p.ink
    val muted get() = p.muted
    val faint get() = p.faint
    val accent get() = p.accent
    val gold get() = p.gold
    val ok get() = p.ok
    val red get() = p.red
    val accentFill get() = p.accentFill
    val goldFill get() = p.goldFill
    val okFill get() = p.okFill
    val redFill get() = p.redFill
    val knob get() = p.knob
    val line get() = p.ink.copy(alpha = 0.22f)

    // Older names used by the screens.
    val bg0 get() = p.paper
    val bg1 get() = p.paper
    val bg2 get() = p.surface
    val bg3 get() = p.sunk
    val text1 get() = p.ink
    val text2 get() = p.muted
    val text3 get() = p.faint
    val tally get() = p.red
}

val Hand = FontFamily(Font(R.font.kalam_bold, FontWeight.Bold))
val Mono = FontFamily(Font(R.font.jetbrains_mono))

object T {
    val label get() = TextStyle(fontSize = 16.sp, lineHeight = 20.sp, color = C.muted, fontFamily = Hand, fontWeight = FontWeight.Bold)
    val body get() = TextStyle(fontSize = 15.sp, lineHeight = 21.sp, color = C.ink)
    val body2 get() = TextStyle(fontSize = 14.sp, lineHeight = 19.sp, color = C.muted)
    val value get() = TextStyle(fontSize = 13.sp, lineHeight = 16.sp, color = C.ink, fontFamily = Mono)
    val title get() = TextStyle(fontSize = 34.sp, lineHeight = 40.sp, color = C.ink, fontFamily = Hand, fontWeight = FontWeight.Bold)
    val heading get() = TextStyle(fontSize = 21.sp, lineHeight = 26.sp, color = C.ink, fontFamily = Hand, fontWeight = FontWeight.Bold)
    val button get() = TextStyle(fontSize = 17.sp, lineHeight = 20.sp, color = C.ink, fontFamily = Hand, fontWeight = FontWeight.Bold)
}

@Composable
fun IruistTheme(content: @Composable () -> Unit) {
    val p = Theme.palette
    val base = if (p.dark) darkColorScheme() else lightColorScheme()
    MaterialTheme(
        colorScheme = base.copy(
            primary = p.accent, onPrimary = p.onAccent, background = p.paper, surface = p.surface,
            onSurface = p.ink, onBackground = p.ink, surfaceVariant = p.sunk, outline = p.ink,
            surfaceContainer = p.surface, surfaceContainerLow = p.surface, surfaceContainerHigh = p.surface,
        ),
        content = content,
    )
}

// ---------- drawn frames ----------

/** A wobbly rounded rectangle, like a marker line. Deterministic per seed. */
private fun wobbleRect(size: Size, inset: Float, r: Float, j: Float, seed: Int): Path {
    val rnd = java.util.Random(seed.toLong())
    fun n() = (rnd.nextFloat() - 0.5f) * 2f * j
    val l = inset; val t = inset; val rt = size.width - inset; val b = size.height - inset
    val rr = r.coerceAtMost(minOf(rt - l, b - t) / 2f)
    return Path().apply {
        moveTo(l + rr + n(), t + n())
        quadraticTo((l + rt) / 2f, t + n(), rt - rr, t + n())
        quadraticTo(rt + n(), t + n(), rt + n(), t + rr)
        quadraticTo(rt + n(), (t + b) / 2f, rt + n(), b - rr)
        quadraticTo(rt + n(), b + n(), rt - rr, b + n())
        quadraticTo((l + rt) / 2f, b + n(), l + rr, b + n())
        quadraticTo(l + n(), b + n(), l + n(), b - rr)
        quadraticTo(l + n(), (t + b) / 2f, l + n(), t + rr)
        quadraticTo(l + n(), t + n(), l + rr + 2f * j, t + n())
    }
}

private fun wobbleCircle(size: Size, inset: Float, j: Float, seed: Int): Path {
    val rnd = java.util.Random(seed.toLong())
    val cx = size.width / 2f; val cy = size.height / 2f
    val r = minOf(cx, cy) - inset
    return Path().apply {
        val steps = 16
        for (i in 0..steps) {
            val a = (i.toFloat() / steps) * 2f * Math.PI.toFloat() + 0.15f
            val rr = r + (rnd.nextFloat() - 0.5f) * 2f * j
            val x = cx + rr * cos(a); val y = cy + rr * sin(a)
            if (i == 0) moveTo(x, y) else lineTo(x, y)
        }
    }
}

/** Drawn frame with fill and an optional offset pastel shadow. */
fun Modifier.sketch(
    fill: Color = Color.Unspecified, shadow: Color? = null, stroke: Color? = null,
    corner: Dp = 12.dp, width: Dp = 2.2.dp, seed: Int = 1, circle: Boolean = false,
): Modifier = drawBehind {
    val sw = width.toPx()
    val j = 1.1.dp.toPx()
    fun shape(s: Int) = if (circle) wobbleCircle(size, sw / 2f, j, s) else wobbleRect(size, sw / 2f, corner.toPx(), j, s)
    if (shadow != null) translate(4.dp.toPx(), 4.dp.toPx()) { drawPath(shape(seed + 7), shadow) }
    if (fill != Color.Unspecified) drawPath(shape(seed), fill)
    val ink = stroke ?: C.ink
    drawPath(shape(seed), ink, style = Stroke(sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
    drawPath(shape(seed + 3), ink.copy(alpha = 0.55f), style = Stroke(sw * 0.5f, cap = StrokeCap.Round, join = StrokeJoin.Round))
}

fun DrawScope.dashedLine(y: Float, color: Color) =
    drawLine(color, Offset(0f, y), Offset(size.width, y), 2.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(10f, 8f)))

// ---------- icons (marker strokes on a 24 grid) ----------

object Ic {
    private fun v(name: String, d: String) = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).addPath(
        pathData = addPathNodes(d), fill = null, stroke = SolidColor(Color.White),
        strokeLineWidth = 1.9f, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
    ).build()

    val recenter = v("recenter", "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 3v4M12 17v4M3 12h4M17 12h4")
    val lens = v("lens", "M4 9h13l-3-3M20 15H7l3 3")
    val torch = v("torch", "M8 3h8v4l-2 3v11h-4V10L8 7zM12 14v2")
    val moon = v("moon", "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z")
    val sun = v("sun", "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4")
    val sliders = v("sliders", "M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4")
    val close = v("close", "M6 6l12 12M18 6L6 18")
    val plus = v("plus", "M12 5v14M5 12h14")
    val power = v("power", "M12 3v8M6.4 6.6a8 8 0 1 0 11.2 0")
    val chevron = v("chevron", "M6 9l6 6l6-6")
}

// ---------- controls ----------

@Composable
fun RoundButton(icon: ImageVector, text: String, on: Boolean = false, onClick: () -> Unit) {
    val label = tr(text)
    Box(
        Modifier.size(50.dp)
            .sketch(fill = if (on) C.goldFill else C.surface, shadow = C.accentFill, circle = true, seed = label.hashCode())
            .clickable(onClickLabel = label, interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = label, tint = C.ink, modifier = Modifier.size(22.dp))
    }
}

@Composable
fun Button(text: String, primary: Boolean = false, icon: ImageVector? = null, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Row(
        modifier.heightIn(min = 44.dp)
            .sketch(fill = if (primary) C.goldFill else C.surface, shadow = if (primary) C.okFill else C.accentFill, seed = text.hashCode())
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
    ) {
        if (icon != null) Icon(icon, null, tint = C.ink, modifier = Modifier.size(18.dp))
        Text(tr(text), style = T.button)
    }
}

@Composable
fun Group(title: String, content: @Composable () -> Unit) {
    val line = C.line
    Column(Modifier.fillMaxWidth().drawBehind { dashedLine(size.height - 1.dp.toPx(), line) }.padding(top = 14.dp, bottom = 18.dp)) {
        Text(tr(title), style = T.heading)
        Spacer(Modifier.height(6.dp))
        content()
    }
}

@Composable
private fun LabeledRow(label: String, content: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr(label), style = T.body2, modifier = Modifier.width(104.dp))
        content()
    }
}

/**
 * Slider that follows the finger locally and sends at most ~30 updates per second.
 * `log` maps the track logarithmically (zoom, ISO, shutter).
 */
@OptIn(ExperimentalMaterial3Api::class)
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
    val on = enabled && max > min
    val ink = C.ink; val accent = C.accent; val surface = C.surface; val knob = C.knob
    LabeledRow(label) {
        val st = remember(min, max, useLog) { SliderState(toPos(shown.coerceIn(min, max)), 0, toPos(min)..toPos(max)) }
        SideEffect { if (!dragging) st.value = toPos(shown.coerceIn(min, max)) }
        Slider(
            state = st,
            onValueChange = {
                st.value = it
                dragging = true
                local = fromPos(it)
                val now = System.currentTimeMillis()
                if (now - lastSent > 33) { lastSent = now; onChange(local) }
            },
            onValueChangeFinished = { dragging = false; onChange(local) },
            enabled = on,
            thumb = {
                Box(Modifier.size(22.dp).sketch(fill = if (on) knob else surface, circle = true, seed = 5))
            },
            track = { ts ->
                val f = ts.coercedValueAsFraction
                Box(
                    Modifier.fillMaxWidth().height(10.dp).drawBehind {
                        val r = CornerRadius(5.dp.toPx())
                        drawRoundRect(surface, cornerRadius = r)
                        if (on) drawRoundRect(accent, size = Size(size.width * f, size.height), cornerRadius = r)
                        drawRoundRect(ink.copy(alpha = if (on) 1f else 0.4f), cornerRadius = r, style = Stroke(2.dp.toPx()))
                    },
                )
            },
            modifier = Modifier.weight(1f),
        )
        Text(format(shown), style = T.value.copy(color = if (on) C.ink else C.faint), modifier = Modifier.width(68.dp).padding(start = 8.dp))
    }
}

@Composable
fun SketchSwitch(checked: Boolean, onChange: (Boolean) -> Unit) {
    val knobX by androidx.compose.animation.core.animateDpAsState(if (checked) 28.dp else 6.dp, label = "knob")
    val ink = C.ink
    Box(
        Modifier.size(54.dp, 30.dp)
            .sketch(fill = if (checked) C.okFill else C.surface, corner = 15.dp, seed = 9)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onChange(!checked) },
    ) {
        Box(Modifier.offset(x = knobX, y = 6.dp).size(18.dp).drawBehind { drawCircle(ink) })
    }
}

@Composable
fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 44.dp)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onChange(!checked) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(tr(label), style = T.body2, modifier = Modifier.weight(1f))
        SketchSwitch(checked, onChange)
    }
}

@Composable
fun ChoiceRow(label: String, options: List<Pair<String, String>>, selected: String?, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    LabeledRow(label) {
        Box(Modifier.weight(1f)) {
            Row(
                Modifier.fillMaxWidth().height(42.dp).sketch(fill = C.surface, seed = label.hashCode())
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { open = true }
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(tr(options.firstOrNull { it.first == selected }?.second ?: "—"), style = T.body, modifier = Modifier.weight(1f))
                Icon(Ic.chevron, null, tint = C.ink, modifier = Modifier.size(18.dp))
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = C.surface) {
                options.forEach { (v, t) ->
                    DropdownMenuItem(text = { Text(tr(t), style = T.body) }, onClick = { open = false; onPick(v) })
                }
            }
        }
    }
}

@Composable
fun SegmentRow(label: String, options: List<Pair<String, String>>, selected: String, onPick: (String) -> Unit) {
    LabeledRow(label) {
        Row(Modifier.weight(1f).height(42.dp).sketch(fill = C.surface, seed = label.hashCode()).padding(5.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            options.forEach { (v, t) ->
                val on = v == selected
                val fill = C.accentFill
                Box(
                    Modifier.weight(1f).height(32.dp)
                        .drawBehind { if (on) drawRoundRect(fill, cornerRadius = CornerRadius(8.dp.toPx())) }
                        .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onPick(v) },
                    contentAlignment = Alignment.Center,
                ) { Text(tr(t), style = T.button.copy(fontSize = 15.sp, color = if (on) C.ink else C.muted)) }
            }
        }
    }
}

@Composable
fun Dot(color: Color, outline: Color = C.ink) {
    Box(Modifier.size(12.dp).drawBehind {
        val r = size.minDimension / 2f - 1.dp.toPx()
        drawCircle(color, radius = r)
        drawCircle(outline, radius = r, style = Stroke(2.dp.toPx()))
    })
}
