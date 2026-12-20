package app.iruist

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Bundle
import android.view.Surface
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import app.iruist.ui.IruistApp
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private lateinit var discovery: Discovery
    private val hasCamera = mutableStateOf(false)
    private var autoUsb = false
    private var autoTried = false
    private val prefs by lazy { getSharedPreferences("iruist", MODE_PRIVATE) }

    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        hasCamera.value = granted(Manifest.permission.CAMERA)
    }

    private val qrScan = registerForActivityResult(com.journeyapps.barcodescanner.ScanContract()) { r ->
        r.contents?.let { PairLink.offer(android.net.Uri.parse(it), scanned = true) }
    }

    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(id: Int) {}
        override fun onDisplayRemoved(id: Int) {}
        override fun onDisplayChanged(id: Int) = reportRotation()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        Lang.init(this)
        super.onCreate(savedInstanceState)
        // A crash is saved and sent to the PC log on the next connection.
        val prev = Thread.getDefaultUncaughtExceptionHandler()
        val crashFile = java.io.File(filesDir, "crash.txt")
        Thread.setDefaultUncaughtExceptionHandler { t, ex ->
            runCatching { crashFile.writeText("${android.os.Build.MODEL} Android ${android.os.Build.VERSION.RELEASE} thread ${t.name}\n${android.util.Log.getStackTraceString(ex)}") }
            prev?.uncaughtException(t, ex)
        }
        Engine.init(this)
        val scanner = {
            qrScan.launch(com.journeyapps.barcodescanner.ScanOptions()
                .setDesiredBarcodeFormats(com.journeyapps.barcodescanner.ScanOptions.QR_CODE)
                .setPrompt(tr("Scan the QR code on the PC"))
                .setBeepEnabled(false)
                .setOrientationLocked(false))
        }
        PairLink.fallbackScanner = scanner
        // Let go of this activity when it goes, so the scanner hook never holds a dead one.
        lifecycle.addObserver(object : androidx.lifecycle.DefaultLifecycleObserver {
            override fun onDestroy(owner: androidx.lifecycle.LifecycleOwner) {
                if (PairLink.fallbackScanner === scanner) PairLink.fallbackScanner = null
            }
        })
        app.iruist.ui.Theme.init(this)
        app.iruist.ui.Theme.systemDark = (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) == android.content.res.Configuration.UI_MODE_NIGHT_YES
        discovery = Discovery(this)
        enableEdgeToEdge()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.getInsetsController(window, window.decorView).apply {
            hide(WindowInsetsCompat.Type.systemBars())
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
        hasCamera.value = granted(Manifest.permission.CAMERA)
        autoUsb = intent?.getBooleanExtra("usb", false) == true
        if (!hasCamera.value) requestPermissions()
        PairLink.offer(intent?.data, scanned = false)

        setContent {
            val hosts by discovery.hosts.collectAsState()
            IruistApp(hosts, hasCamera.value, ::requestPermissions, { h -> connect(h, "tapped in the list") }, ::pairWith)
        }

        lifecycleScope.launch { Updates.check(applicationContext) }

        // Auto-connect: USB launch from the PC, or the PC used last time.
        lifecycleScope.launch {
            // Re-run when the PC list changes AND when camera permission arrives (it can come
            // after the PC was found, e.g. a one-time grant on launch).
            kotlinx.coroutines.flow.combine(discovery.hosts, androidx.compose.runtime.snapshotFlow { hasCamera.value }) { h, cam -> h to cam }
                .collectLatest { (hosts, cam) ->
                Engine.lastHosts = hosts
                if (!cam || Engine.userStopped) return@collectLatest
                val usb = hosts.firstOrNull { it.usb }
                val current = Engine.status.value
                // USB beats Wi-Fi: lower latency, no dropouts. Switch as soon as the cable tunnel is up.
                if (usb != null && current.host?.usb != true) {
                    connect(usb, "USB cable found")
                    return@collectLatest
                }
                // Cable unplugged: the USB tunnel is gone, carry on over Wi-Fi.
                if (current.phase == Phase.Reconnecting && current.host?.usb == true && usb == null) {
                    val last = prefs.getString("last", null)
                    (hosts.firstOrNull { !it.usb && it.address == last } ?: hosts.firstOrNull { !it.usb })
                        ?.let { Engine.retarget(it); return@collectLatest }
                }
                // Same PC under a new address while the link is down: follow it.
                if (current.phase == Phase.Reconnecting && current.host?.usb == false) {
                    hosts.firstOrNull { !it.usb && it.name == current.host.name && it.address != current.host.address }
                        ?.let { Engine.retarget(it); return@collectLatest }
                }
                if (autoTried || current.phase != Phase.Idle) return@collectLatest
                val last = prefs.getString("last", null)
                hosts.firstOrNull { !it.usb && it.address == last }?.let { autoTried = true; connect(it, "auto-connect to last PC") }
            }
        }
        // Auto-dim: streaming and untouched for 30 s -> black screen (saves battery and heat).
        // Double-tap wakes it as usual.
        lifecycleScope.launch {
            while (true) {
                kotlinx.coroutines.delay(5000)
                val live = Engine.status.value.phase == Phase.Live
                val idle = android.os.SystemClock.elapsedRealtime() - lastTouch > 30_000
                if (live && idle && prefs.getBoolean("autoDim", true) && !Engine.state.value.optBoolean("stealth")) {
                    Engine.set(mapOf("stealth" to true))
                }
            }
        }
        // Brightness follows black-screen mode: pixels off and backlight at minimum.
        lifecycleScope.launch {
            Engine.state.collectLatest { s ->
                val lp = window.attributes
                val want = if (s.optBoolean("stealth")) 0.01f else WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                if (lp.screenBrightness != want) { lp.screenBrightness = want; window.attributes = lp }
            }
        }
    }

    /** Last touch on the screen (elapsedRealtime ms), for auto-dim. */
    private var lastTouch = android.os.SystemClock.elapsedRealtime()

    override fun dispatchTouchEvent(ev: android.view.MotionEvent): Boolean {
        lastTouch = android.os.SystemClock.elapsedRealtime()
        return super.dispatchTouchEvent(ev)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        PairLink.offer(intent.data, scanned = false)
        if (intent.getBooleanExtra("usb", false)) {
            autoUsb = true
            discovery.hosts.value.firstOrNull { it.usb }?.let { if (Engine.status.value.host?.usb != true) connect(it, "USB start from PC") }
        }
    }

    override fun onStart() {
        super.onStart()
        discovery.start()
        getSystemService(DisplayManager::class.java).registerDisplayListener(displayListener, null)
        reportRotation()
    }

    override fun onStop() {
        discovery.stop()
        getSystemService(DisplayManager::class.java).unregisterDisplayListener(displayListener)
        super.onStop()
    }

    private fun reportRotation() {
        @Suppress("DEPRECATION")
        val r = (if (Build.VERSION.SDK_INT >= 30) display?.rotation else windowManager.defaultDisplay.rotation) ?: Surface.ROTATION_90
        Engine.onDisplayRotation(when (r) { Surface.ROTATION_90 -> 90; Surface.ROTATION_180 -> 180; Surface.ROTATION_270 -> 270; else -> 0 })
    }

    private fun pairWith(h: Host, code: String) {
        if (!hasCamera.value) return requestPermissions()
        prefs.edit().putString("last", h.address).apply()
        Engine.connectWithCode(h, code)
    }

    private fun connect(h: Host, why: String) {
        if (!hasCamera.value) return requestPermissions()
        prefs.edit().putString("last", if (h.usb) "usb" else h.address).apply()
        Engine.connect(h, why)
    }

    private fun granted(p: String) = ContextCompat.checkSelfPermission(this, p) == PackageManager.PERMISSION_GRANTED

    private fun requestPermissions() {
        val list = mutableListOf(Manifest.permission.CAMERA, Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) list += Manifest.permission.POST_NOTIFICATIONS
        permissions.launch(list.toTypedArray())
    }
}
