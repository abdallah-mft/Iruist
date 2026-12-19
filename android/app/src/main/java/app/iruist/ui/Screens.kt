package app.iruist.ui

import app.iruist.tr
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import kotlinx.coroutines.launch
import androidx.compose.ui.res.painterResource
import androidx.compose.foundation.layout.imePadding
import androidx.compose.ui.focus.focusRequester
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.iruist.Engine
import app.iruist.Host
import app.iruist.Phase
import app.iruist.PreviewInfo
import org.json.JSONObject
import kotlin.math.max
import kotlin.math.min

@Composable
fun IruistApp(hosts: List<Host>, hasCamera: Boolean, onGrant: () -> Unit, onConnect: (Host) -> Unit, onPair: (Host, String) -> Unit) {
    val status by Engine.status.collectAsState()
    val offer by app.iruist.PairLink.offer.collectAsState()
    IruistTheme {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            if (status.phase == Phase.Idle || status.phase == Phase.Pairing) ConnectScreen(hosts, hasCamera, onGrant, onConnect)
            else CameraScreen()
            if (status.phase == Phase.Pairing) PairDialog(status.host?.name ?: "PC", status.message)
            offer?.let { OfferDialog(it, onPair) }
        }
    }
}

// ---------- connect ----------

@Composable
fun ConnectScreen(hosts: List<Host>, hasCamera: Boolean, onGrant: () -> Unit, onConnect: (Host) -> Unit) {
    Box(Modifier.fillMaxSize().background(C.paper)) {
    Row(Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = 40.dp, vertical = 28.dp), horizontalArrangement = Arrangement.spacedBy(48.dp)) {
        // Short landscape screens (most phones) do not fit all of this: scroll, and stay
        // centered when it fits.
        BoxWithConstraints(Modifier.weight(1f).fillMaxHeight()) {
        Column(Modifier.verticalScroll(rememberScrollState()).heightIn(min = maxHeight).padding(bottom = 6.dp), verticalArrangement = Arrangement.Center) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                // Same proportions as the PC header: the mark about 1.6x the text size.
                androidx.compose.foundation.Image(painterResource(app.iruist.R.drawable.logo), contentDescription = null, modifier = Modifier.size(34.dp))
                Text("Iruist", style = T.heading.copy(color = C.muted))
            }
            Spacer(Modifier.height(8.dp))
            val mark = C.goldFill
            Text(tr("Use this phone as"), style = T.title)
            Text(tr("your PC's camera"), style = T.title, modifier = Modifier.drawBehind {
                drawRect(mark, topLeft = Offset(0f, size.height * 0.55f), size = Size(size.width, size.height * 0.33f))
            })
            Spacer(Modifier.height(14.dp))
            Text(tr("Start Iruist on the PC, then pick it here. Same Wi-Fi, or plugged in with USB debugging on."), style = T.body.copy(color = C.muted))
            val update by app.iruist.Updates.latest.collectAsState()
            val ctx = androidx.compose.ui.platform.LocalContext.current
            val openSite = { runCatching { ctx.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(app.iruist.Updates.SITE))) } }
            val progress by app.iruist.Updates.progress.collectAsState()
            val scope = androidx.compose.runtime.rememberCoroutineScope()
            update?.let { v ->
                Spacer(Modifier.height(20.dp))
                val pct = progress?.toIntOrNull()
                Button(
                    when {
                        pct != null -> tr("Downloading {0}%", pct)
                        progress == "install" -> tr("Installing...")
                        else -> tr("Update app to {0}", v)
                    },
                    primary = true,
                    onClick = { scope.launch { app.iruist.Updates.install(ctx.applicationContext) } },
                )
                progress?.takeIf { it.toIntOrNull() == null && it != "install" }?.let {
                    Spacer(Modifier.height(6.dp))
                    Text(it, style = T.body2.copy(color = C.red))
                }
            }
            Spacer(Modifier.height(12.dp))
            Spacer(Modifier.height(16.dp))
            Button(tr("Scan the PC's QR code"), onClick = { app.iruist.PairLink.scan(ctx) {} })
            Spacer(Modifier.height(8.dp))
            Text(
                tr("PC app and updates: {0}", "iruist.w-meftah.workers.dev"),
                style = T.body2.copy(color = C.accent, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline),
                modifier = Modifier.clickable { openSite() }.padding(vertical = 6.dp),
            )
            val manual by app.iruist.Updates.manual.collectAsState()
            if (update == null) {
                Text(
                    when (manual) {
                        "checking" -> tr("Checking for updates...")
                        "current" -> tr("This app is up to date")
                        "failed" -> tr("Could not check for updates")
                        else -> tr("Check for updates")
                    },
                    style = T.body2.copy(
                        color = if (manual == "failed") C.red else C.muted,
                        textDecoration = if (manual == null || manual == "failed") androidx.compose.ui.text.style.TextDecoration.Underline else null,
                    ),
                    modifier = Modifier.clickable(enabled = manual != "checking") { scope.launch { app.iruist.Updates.checkNow(ctx.applicationContext) } }.padding(vertical = 6.dp),
                )
            }
            Text(
                tr("Send report"),
                style = T.body2.copy(color = C.muted, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline),
                modifier = Modifier.clickable { app.iruist.Report.share(ctx) }.padding(vertical = 6.dp),
            )
            if (!hasCamera) {
                Spacer(Modifier.height(24.dp))
                Button(tr("Allow camera and microphone"), primary = true, onClick = onGrant)
            }
        }
        }
        Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()).padding(end = 6.dp, bottom = 6.dp), verticalArrangement = Arrangement.Center) {
            Text(tr(if (hosts.isEmpty()) "Looking for PCs" else "PCs running Iruist"), style = T.heading)
            Spacer(Modifier.height(10.dp))
            Column(Modifier.fillMaxWidth().sketch(fill = C.surface, shadow = C.accentFill, corner = 16.dp, seed = 21).padding(6.dp)) {
                if (hosts.isEmpty()) {
                    Text(tr("Nothing found yet. Check that Iruist is running on the PC and allowed through its firewall."), style = T.body2, modifier = Modifier.padding(12.dp))
                }
                val line = C.line
                hosts.forEachIndexed { i, h ->
                    Row(
                        Modifier.fillMaxWidth().height(60.dp)
                            .drawBehind { if (i > 0) dashedLine(0f, line) }
                            .clickable(enabled = hasCamera) { onConnect(h) }.padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(if (h.usb) tr(h.name) else h.name, style = T.button)
                            Text(if (h.usb) tr("USB cable") else "${h.address} · Wi-Fi", style = T.value.copy(color = C.muted))
                        }
                        Text(tr("Connect"), style = T.button.copy(color = if (hasCamera) C.accent else C.faint))
                    }
                }
            }
            Spacer(Modifier.height(18.dp))
            var ip by remember { mutableStateOf("") }
            val go = { ip.trim().takeIf { it.isNotEmpty() }?.let { onConnect(Host(it, it, 47824, usb = false)) } }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.weight(1f).height(44.dp).sketch(fill = C.surface, seed = 33).padding(horizontal = 12.dp), contentAlignment = Alignment.CenterStart) {
                    if (ip.isEmpty()) Text(tr("PC address, like {0}", "192.168.1.20"), style = T.body2.copy(color = C.faint))
                    BasicTextField(
                        value = ip, onValueChange = { ip = it.take(64) }, singleLine = true, textStyle = T.body.copy(fontFamily = Mono),
                        cursorBrush = SolidColor(C.accent),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                        keyboardActions = KeyboardActions(onGo = { go() }),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Button(tr("Connect")) { go() }
            }
        }
    }
        ThemeToggle(Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(16.dp))
    }
}

/** First Wi-Fi connection to a PC: type the 6-digit code it shows. */
@Composable
fun PairDialog(pc: String, message: String?) {
    var code by remember { mutableStateOf("") }
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    val go = { if (code.length == 6) { keyboard?.hide(); Engine.pair(code) } }
    // Open the keyboard straight away, and again after a wrong code.
    androidx.compose.runtime.LaunchedEffect(message) {
        code = if (message == null) code else ""
        kotlinx.coroutines.delay(150)
        runCatching { focus.requestFocus() }
        keyboard?.show()
    }
    // Swallow touches so nothing behind the dialog reacts; sit above the keyboard.
    Box(
        Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f))
            .pointerInput(Unit) { detectTapGestures { runCatching { focus.requestFocus() }; keyboard?.show() } }
            .imePadding(),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier.width(420.dp).verticalScroll(rememberScrollState()).sketch(fill = C.paper, shadow = C.accentFill, corner = 18.dp, seed = 41).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(tr("Pair with {0}", pc), style = T.heading)
            Text(message ?: tr("Enter the code shown in Iruist on the PC, under This PC. You only do this once."), style = T.body2.copy(color = if (message != null) C.accent else C.muted))
            BasicTextField(
                value = code,
                onValueChange = {
                    code = it.filter(Char::isDigit).take(6)
                    if (code.length == 6) go()
                },
                singleLine = true,
                textStyle = T.title.copy(fontFamily = Mono, color = C.ink, letterSpacing = androidx.compose.ui.unit.TextUnit(4f, androidx.compose.ui.unit.TextUnitType.Sp)),
                cursorBrush = SolidColor(C.accent),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { go() }),
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
                decorationBox = { field ->
                    Box(Modifier.fillMaxWidth().height(56.dp).sketch(fill = C.surface, seed = 43).padding(horizontal = 16.dp), contentAlignment = Alignment.CenterStart) {
                        if (code.isEmpty()) Text("000 000", style = T.title.copy(fontFamily = Mono, color = C.faint))
                        field()
                    }
                },
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
                val ctx = androidx.compose.ui.platform.LocalContext.current
                Button(tr("Scan QR code")) { keyboard?.hide(); app.iruist.PairLink.scan(ctx) {} }
                Spacer(Modifier.weight(1f))
                Button(tr("Cancel")) { keyboard?.hide(); Engine.disconnect() }
                Button(tr("Pair"), primary = true) { go() }
            }
        }
    }
}

/** A pairing link: from our own scanner it pairs straight away, from another app the user confirms. */
@Composable
fun OfferDialog(o: app.iruist.PairLink.Offer, onPair: (Host, String) -> Unit) {
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val go = {
        busy = true
        error = null
        scope.launch {
            val host = app.iruist.PairLink.resolve(o)
            busy = false
            if (host == null) error = tr("Could not reach {0}. Is the phone on the same Wi-Fi as the PC?", o.name)
            else { app.iruist.PairLink.dismiss(); onPair(host, o.code) }
        }
    }
    androidx.compose.runtime.LaunchedEffect(o) { if (o.scanned) go() }
    Box(
        Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)).pointerInput(Unit) { detectTapGestures { } },
        contentAlignment = Alignment.Center,
    ) {
        Column(
            Modifier.width(440.dp).sketch(fill = C.paper, shadow = C.accentFill, corner = 18.dp, seed = 47).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(tr("Pair with {0}?", o.name), style = T.heading)
            Text(
                error ?: if (busy) tr("Connecting...") else tr("This phone's camera will stream to the PC called {0}. Continue only if you scanned the code on your own PC.", o.name),
                style = T.body2.copy(color = if (error != null) C.red else C.muted),
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End)) {
                Button(tr("Cancel")) { app.iruist.PairLink.dismiss() }
                if (!busy) Button(tr(if (error != null) "Try again" else "Pair"), primary = true) { go() }
            }
        }
    }
}

/** Switches between Midnight Gothic and Antique Parchment. */
@Composable
fun ThemeToggle(modifier: Modifier = Modifier) {
    val dark = Theme.palette.dark
    Box(modifier) {
        RoundButton(if (dark) Ic.sun else Ic.moon, tr(if (dark) "Light theme" else "Dark theme")) { Theme.set(if (dark) "light" else "dark") }
    }
}

// ---------- camera ----------

/** Source (sensor buffer) normalized point to preview view, rotated clockwise by `r`. */
private fun srcToView(u: Float, v: Float, r: Int): Offset = when (r) {
    90 -> Offset(1 - v, u)
    180 -> Offset(1 - u, 1 - v)
    270 -> Offset(v, 1 - u)
    else -> Offset(u, v)
}

/** View delta back to source delta. */
private fun viewToSrc(dx: Float, dy: Float, r: Int): Offset = when (r) {
    90 -> Offset(dy, -dx)
    180 -> Offset(-dx, -dy)
    270 -> Offset(-dy, dx)
    else -> Offset(dx, dy)
}

private data class Vp(val ez: Float, val cx: Float, val cy: Float) {
    fun clamped(): Vp {
        val z = ez.coerceIn(1f, 8f)
        val h = 0.5f / z
        return Vp(z, cx.coerceIn(h, 1 - h), cy.coerceIn(h, 1 - h))
    }
}

private fun JSONObject.vp() = Vp(optDouble("ez", 1.0).toFloat(), optDouble("cx", 0.5).toFloat(), optDouble("cy", 0.5).toFloat()).clamped()

@Composable
fun CameraScreen() {
    val state by Engine.state.collectAsState()
    val caps by Engine.caps.collectAsState()
    val status by Engine.status.collectAsState()
    val stats by Engine.stats.collectAsState()
    val preview by Engine.preview.collectAsState()
    var settings by remember { mutableStateOf(false) }
    val stealth = state.optBoolean("stealth")

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        if (!stealth) {
            Viewfinder(state, preview)

            // HUD
            Row(
                Modifier.fillMaxWidth().safeDrawingPadding().padding(horizontal = 20.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val (dot, text) = when (status.phase) {
                    Phase.Live -> C.ok to "${status.host?.let { if (it.usb) tr(it.name) else it.name } ?: "PC"} · ${if (status.host?.usb == true) "USB" else "Wi-Fi"}"
                    Phase.Reconnecting -> C.accent to tr("Reconnecting")
                    else -> C.accent to tr("Connecting")
                }
                Dot(dot, outline = Color.White)
                Spacer(Modifier.width(8.dp))
                Text(text, style = T.button.copy(color = Color.White))
                Spacer(Modifier.weight(1f))
                Text(readout(stats), style = T.value.copy(color = Color(0xCCFFFFFF)))
            }
            status.message?.let {
                Text(it, style = T.body2.copy(color = C.ink), modifier = Modifier.align(Alignment.BottomStart).safeDrawingPadding()
                    .padding(20.dp).sketch(fill = C.surface, shadow = C.redFill, seed = 41).padding(horizontal = 14.dp, vertical = 10.dp))
            }
            Text("%.1fx".format(state.vp().ez), style = T.button.copy(color = Color.White),
                modifier = Modifier.align(Alignment.BottomEnd).safeDrawingPadding().padding(end = 84.dp, bottom = 20.dp))

            // Rail
            Column(
                Modifier.align(Alignment.CenterEnd).safeDrawingPadding().padding(end = 20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                val devices = caps?.optJSONArray("devices")
                RoundButton(Ic.lens, tr("Switch lens")) {
                    if (devices != null && devices.length() > 1) {
                        val ids = (0 until devices.length()).map { devices.getJSONObject(it).optString("id") }
                        val i = ids.indexOf(state.optString("deviceId"))
                        Engine.set(mapOf("deviceId" to ids[(i + 1) % ids.size]))
                    }
                }
                if (caps?.optJSONObject("track")?.optBoolean("torch") == true) {
                    RoundButton(Ic.torch, tr("Flashlight"), on = state.optBoolean("torch")) { Engine.set(mapOf("torch" to !state.optBoolean("torch"))) }
                }
                RoundButton(Ic.recenter, tr("Recenter")) { Engine.set(mapOf("ez" to 1.0, "cx" to 0.5, "cy" to 0.5)) }
                RoundButton(Ic.moon, tr("Black screen")) { Engine.set(mapOf("stealth" to true)) }
                RoundButton(Ic.sliders, tr("Settings"), on = settings) { settings = !settings }
            }

            AnimatedVisibility(
                visible = settings,
                enter = slideInHorizontally(tween(300)) { it },
                exit = slideOutHorizontally(tween(220)) { it },
                modifier = Modifier.align(Alignment.CenterEnd),
            ) {
                Box(Modifier.width(400.dp).fillMaxHeight().background(C.paper)) {
                    SettingsPanel(state, caps) { settings = false }
                }
            }
        } else {
            Box(
                Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) {
                    detectTapGestures(onDoubleTap = { Engine.set(mapOf("stealth" to false)) })
                },
                contentAlignment = Alignment.BottomCenter,
            ) {
                Text(tr("Streaming · double-tap to wake"), style = T.label.copy(color = Color(0xFF262626)), modifier = Modifier.padding(32.dp))
            }
        }
    }
}

private fun readout(s: JSONObject?): String {
    if (s == null || !s.optBoolean("streaming")) return ""
    val parts = mutableListOf<String>()
    if (s.optInt("height") > 0) parts += "${s.optInt("height")}p${s.optDouble("fps").let { Math.round(it) }}"
    parts += "%.1f Mb/s".format(s.optDouble("kbps") / 1000)
    if (s.optDouble("latency") > 0) parts += "${s.optDouble("latency").toInt()} ms"
    return parts.joinToString("   ")
}

@Composable
private fun Viewfinder(state: JSONObject, preview: PreviewInfo) {
    val rot = preview.rotation
    val aspect = if (rot % 180 == 0) preview.width.toFloat() / preview.height else preview.height.toFloat() / preview.width
    val latestState by rememberUpdatedState(state)
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Box(Modifier.aspectRatio(aspect, matchHeightConstraintsFirst = maxWidth / maxHeight > aspect)) {
            CameraPreview(preview)
            Canvas(
                Modifier.fillMaxSize()
                    .pointerInput(rot) {
                        detectTapGestures(onDoubleTap = { Engine.set(mapOf("ez" to 1.0, "cx" to 0.5, "cy" to 0.5)) })
                    }
                    .pointerInput(rot) {
                        var pending: Vp? = null
                        var lastTouch = 0L
                        detectTransformGestures { centroid, pan, zoom, _ ->
                            val now = System.currentTimeMillis()
                            // Keep our own value during a gesture; pick up remote changes between gestures.
                            val cur = pending?.takeIf { now - lastTouch < 300 } ?: latestState.vp()
                            lastTouch = now
                            val w = size.width.toFloat(); val h = size.height.toFloat()
                            // Pan: content follows the finger.
                            val d = viewToSrc(pan.x / w, pan.y / h, rot)
                            var next = Vp(cur.ez, cur.cx - d.x / cur.ez, cur.cy - d.y / cur.ez)
                            if (zoom != 1f) {
                                // Zoom around the point between the fingers.
                                val a = viewToSrc(centroid.x / w - 0.5f, centroid.y / h - 0.5f, rot)
                                val px = next.cx + a.x / next.ez; val py = next.cy + a.y / next.ez
                                val z = (next.ez * zoom).coerceIn(1f, 8f)
                                next = Vp(z, px - a.x / z, py - a.y / z)
                            }
                            next = next.clamped()
                            pending = next
                            Engine.set(mapOf("ez" to next.ez.toDouble(), "cx" to next.cx.toDouble(), "cy" to next.cy.toDouble()))
                        }
                    },
            ) { drawFraming(state, rot) }
        }
    }
}

/** Dim everything outside the output frame, draw frame corners and the optional thirds grid. */
private fun DrawScope.drawFraming(state: JSONObject, rot: Int) {
    val vp = state.vp()
    val s = 1f / vp.ez
    val a = srcToView(vp.cx - s / 2, vp.cy - s / 2, rot)
    val b = srcToView(vp.cx + s / 2, vp.cy + s / 2, rot)
    val l = min(a.x, b.x) * size.width; val r = max(a.x, b.x) * size.width
    val t = min(a.y, b.y) * size.height; val btm = max(a.y, b.y) * size.height
    val dim = Color(0x99000000)
    if (vp.ez > 1.001f) {
        drawRect(dim, Offset(0f, 0f), Size(size.width, t))
        drawRect(dim, Offset(0f, btm), Size(size.width, size.height - btm))
        drawRect(dim, Offset(0f, t), Size(l, btm - t))
        drawRect(dim, Offset(r, t), Size(size.width - r, btm - t))
        drawRect(Color(0x66FFFFFF), Offset(l, t), Size(r - l, btm - t), style = Stroke(1.dp.toPx()))
    }
    val inset = if (vp.ez > 1.001f) 0f else 16.dp.toPx()
    val c = 20.dp.toPx(); val sw = 1.5.dp.toPx(); val col = Color(0xCCFFFFFF)
    val x0 = l + inset; val x1 = r - inset; val y0 = t + inset; val y1 = btm - inset
    for ((x, dx) in listOf(x0 to 1f, x1 to -1f)) for ((y, dy) in listOf(y0 to 1f, y1 to -1f)) {
        drawLine(col, Offset(x, y), Offset(x + c * dx, y), sw)
        drawLine(col, Offset(x, y), Offset(x, y + c * dy), sw)
    }
    if (state.optBoolean("grid")) {
        val g = Color(0x59FFFFFF)
        for (f in listOf(1f / 3, 2f / 3)) {
            drawLine(g, Offset(l + (r - l) * f, t), Offset(l + (r - l) * f, btm), 1.dp.toPx())
            drawLine(g, Offset(l, t + (btm - t) * f), Offset(r, t + (btm - t) * f), 1.dp.toPx())
        }
    }
}

@Composable
private fun CameraPreview(info: PreviewInfo) {
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            TextureView(ctx).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    override fun onSurfaceTextureAvailable(st: SurfaceTexture, w: Int, h: Int) {
                        applyTransform(this@apply, w, h)
                        Engine.setPreview(st)
                    }
                    override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, w: Int, h: Int) = applyTransform(this@apply, w, h)
                    override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                        Engine.setPreview(null)
                        Engine.handler.postDelayed({ st.release() }, 500)
                        return false
                    }
                    override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
                }
            }
        },
        update = { v -> if (v.isAvailable) applyTransform(v, v.width, v.height) },
    )
}

/** Camera2 buffers are in sensor orientation; rotate them upright for a landscape display. */
private fun applyTransform(view: TextureView, w: Int, h: Int) {
    if (w == 0 || h == 0) return
    val rotation = view.display?.rotation ?: Surface.ROTATION_90
    val m = Matrix()
    val viewRect = RectF(0f, 0f, w.toFloat(), h.toFloat())
    val cx = viewRect.centerX(); val cy = viewRect.centerY()
    if (rotation == Surface.ROTATION_90 || rotation == Surface.ROTATION_270) {
        val buffer = RectF(0f, 0f, h.toFloat(), w.toFloat())
        buffer.offset(cx - buffer.centerX(), cy - buffer.centerY())
        m.setRectToRect(viewRect, buffer, Matrix.ScaleToFit.FILL)
        val scale = max(h.toFloat() / h, w.toFloat() / w)
        m.postScale(scale, scale, cx, cy)
        m.postRotate(90f * (rotation - 2), cx, cy)
    } else if (rotation == Surface.ROTATION_180) {
        m.postRotate(180f, cx, cy)
    }
    view.setTransform(m)
}
