//! Native app window (wry: WebView2 on Windows, WebKitGTK on Linux) plus tray icon.
//! Closing the window quits the app.

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon as WindowIcon, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::WebViewBuilder;

enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Show,
    /// Message from the main panel page (`window.ipc.postMessage`).
    Desk(String),
    /// Message from the camera bubble page.
    Bubble(String),
    /// Global hotkey pressed (Windows only, see `spawn_hotkeys`).
    #[cfg_attr(not(windows), allow(dead_code))]
    Hotkey(i32),
}

const HK_BUBBLE: i32 = 1;
const HK_THROUGH: i32 = 2;

/// Ctrl+Alt+B shows/hides the bubble, Ctrl+Alt+P makes it click-through (or not), from any app.
#[cfg(windows)]
fn spawn_hotkeys(proxy: tao::event_loop::EventLoopProxy<UserEvent>) {
    std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
            use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
            let m = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            if RegisterHotKey(None, HK_BUBBLE, m, 'B' as u32).is_err() {
                tracing::warn!("Ctrl+Alt+B is taken by another app");
            }
            if RegisterHotKey(None, HK_THROUGH, m, 'P' as u32).is_err() {
                tracing::warn!("Ctrl+Alt+P is taken by another app");
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_HOTKEY && proxy.send_event(UserEvent::Hotkey(msg.wParam.0 as i32)).is_err() {
                    return;
                }
            }
        })
        .ok();
}

#[cfg(not(windows))]
fn spawn_hotkeys(_: tao::event_loop::EventLoopProxy<UserEvent>) {}

/// After a move ends, pull the bubble to a screen edge or corner when it is close to one.
#[cfg(windows)]
fn snap_bubble(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    let hwnd = HWND(window.hwnd() as _);
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return;
        }
        let wa = mi.rcWork;
        let sf = window.scale_factor();
        let (margin, near) = ((16.0 * sf) as i32, (56.0 * sf) as i32);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut x = r.left.clamp(wa.left, (wa.right - w).max(wa.left));
        let mut y = r.top.clamp(wa.top, (wa.bottom - h).max(wa.top));
        if x - wa.left < near {
            x = wa.left + margin;
        } else if wa.right - (x + w) < near {
            x = wa.right - w - margin;
        }
        if y - wa.top < near {
            y = wa.top + margin;
        } else if wa.bottom - (y + h) < near {
            y = wa.bottom - h - margin;
        }
        if (x, y) != (r.left, r.top) {
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

#[cfg(not(windows))]
fn snap_bubble(_: &tao::window::Window) {}

/// Left mouse button still held (a drag in progress)?
fn mouse_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        return GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
    }
    #[allow(unreachable_code)]
    false
}

/// Where the bubble was and how big, kept between runs.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct BubbleSpot {
    open: bool,
    x: i32,
    y: i32,
    w: f64,
    h: f64,
    #[serde(default)]
    shape: String,
    /// Clicks pass through the bubble to the window underneath.
    #[serde(default)]
    through: bool,
}

impl Default for BubbleSpot {
    fn default() -> Self {
        Self { open: false, x: 80, y: 80, w: 260.0, h: 260.0, shape: "circle".into(), through: false }
    }
}

/// WebView2 flags (all webviews of the app must share them). Measured: ~90 MB less RAM, mostly
/// in the GPU process. Canvas video drawing stays GPU accelerated; only page raster is on CPU,
/// which for this UI is tiny. The first entry keeps wry's defaults.
#[cfg(windows)]
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --force-gpu-mem-available-mb=96 --disable-gpu-rasterization --renderer-process-limit=1 \
     --disable-background-networking";

/// Environment the web engine reads at start. Call before the first window.
pub fn prepare_env() {
    // WebView2 keeps its profile next to the exe by default, and Program Files is read-only for
    // the user: put it with the rest of our data.
    #[cfg(windows)]
    let (key, value) = ("WEBVIEW2_USER_DATA_FOLDER", crate::data_dir().join("WebView2").into_os_string());
    // WebKitGTK draws a blank window with the NVIDIA driver unless its DMA-BUF renderer is off.
    #[cfg(target_os = "linux")]
    let (key, value) = ("WEBKIT_DISABLE_DMABUF_RENDERER", std::ffi::OsString::from("1"));
    #[cfg(target_os = "linux")]
    if !std::path::Path::new("/proc/driver/nvidia").exists() {
        return;
    }
    if std::env::var_os(key).is_none() {
        // SAFETY: called at start, before the runtime and any webview: no other thread reads
        // the environment yet.
        unsafe { std::env::set_var(key, value) };
    }
}

/// A webview with the settings every window of the app shares.
fn web_builder<'a>() -> WebViewBuilder<'a> {
    let b = WebViewBuilder::new();
    #[cfg(windows)]
    let b = {
        use wry::WebViewBuilderExtWindows;
        b.with_additional_browser_args(BROWSER_ARGS)
    };
    b
}

/// Puts the webview in the window: a child window on Windows, the window's GTK box on Linux
/// (which works on Wayland as well as X11).
fn attach(b: WebViewBuilder, window: &tao::window::Window) -> wry::Result<wry::WebView> {
    #[cfg(windows)]
    return b.build(window);
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        b.build_gtk(window.default_vbox().expect("tao windows have a GTK box"))
    }
}

/// Smallest and largest bubble side, logical px. Largest is also capped to 80% of the screen height.
const BUBBLE_MIN: f64 = 120.0;
const BUBBLE_MAX: f64 = 640.0;

/// The page draws the smooth (antialiased) shape on a transparent window. No window region:
/// a region's hard edge left light fringes beside the circle. Windows 11's 1 px border and
/// rounded corners are turned off so nothing shows around the shape.
#[cfg(windows)]
fn clip_bubble(window: &tao::window::Window, _shape: &str) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    };
    let hwnd = HWND(window.hwnd() as _);
    unsafe {
        let none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &none as *const _ as _, 4);
        let corner = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
    }
}

#[cfg(not(windows))]
fn clip_bubble(_: &tao::window::Window, _: &str) {}

/// Resize the bubble to `side` logical px (square), keeping its center where it is.
fn scale_bubble(window: &tao::window::Window, side: f64) {
    let sf = window.scale_factor();
    let mut max = BUBBLE_MAX;
    if let Some(m) = window.current_monitor() {
        max = max.min(m.size().height as f64 / sf * 0.8);
    }
    let side = (side.clamp(BUBBLE_MIN, max.max(BUBBLE_MIN)) * sf).round() as i32;
    let pos = window.outer_position().unwrap_or_default();
    let cur = window.outer_size();
    let cx = pos.x + cur.width as i32 / 2;
    let cy = pos.y + cur.height as i32 / 2;
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
        // One call moves and resizes together, so the bubble does not jump while scaling.
        unsafe {
            let _ = SetWindowPos(HWND(window.hwnd() as _), None, cx - side / 2, cy - side / 2, side, side, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    #[cfg(not(windows))]
    {
        window.set_outer_position(tao::dpi::PhysicalPosition::new(cx - side / 2, cy - side / 2));
        window.set_inner_size(tao::dpi::PhysicalSize::new(side as u32, side as u32));
    }
}

fn spot_path() -> std::path::PathBuf {
    crate::data_dir().join("bubble.json")
}

fn load_spot() -> BubbleSpot {
    std::fs::read(spot_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_spot(s: &BubbleSpot) {
    if let Ok(b) = serde_json::to_vec(s) {
        let _ = std::fs::write(spot_path(), b);
    }
}

struct BubbleWin {
    window: tao::window::Window,
    webview: wry::WebView,
}

/// Tell a page whether its window is minimized, so it pauses video instead of falling behind.
fn tell_hidden(webview: &wry::WebView, hidden: bool) {
    let _ = webview.evaluate_script(&format!("window.__iruistHidden && window.__iruistHidden({hidden})"));
}

fn open_bubble(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    url: &str,
    spot: &BubbleSpot,
) -> anyhow::Result<BubbleWin> {
    let b = WindowBuilder::new()
        .with_title("Iruist camera bubble")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_min_inner_size(LogicalSize::new(BUBBLE_MIN, BUBBLE_MIN))
        .with_inner_size(LogicalSize::new(spot.w.clamp(BUBBLE_MIN, BUBBLE_MAX), spot.w.clamp(BUBBLE_MIN, BUBBLE_MAX)))
        .with_position(tao::dpi::PhysicalPosition::new(spot.x, spot.y))
        .with_window_icon(WindowIcon::from_rgba(icon_rgba(64), 64, 64).ok());
    #[cfg(windows)]
    let b = {
        use tao::platform::windows::WindowBuilderExtWindows;
        b.with_skip_taskbar(true).with_undecorated_shadow(false)
    };
    #[cfg(target_os = "linux")]
    let b = {
        use tao::platform::unix::WindowBuilderExtUnix;
        b.with_skip_taskbar(true)
    };
    let window = b.build(target)?;
    // Keep it on screen if the monitor layout changed since last time.
    if let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let (mp, ms) = (m.position(), m.size());
        let p = window.outer_position().unwrap_or_default();
        let (w, h) = (window.outer_size().width as i32, window.outer_size().height as i32);
        let x = p.x.clamp(mp.x, mp.x + ms.width as i32 - w.min(ms.width as i32));
        let y = p.y.clamp(mp.y, mp.y + ms.height as i32 - h.min(ms.height as i32));
        if (x, y) != (p.x, p.y) {
            window.set_outer_position(tao::dpi::PhysicalPosition::new(x, y));
        }
    }
    clip_bubble(&window, &spot.shape);
    let _ = window.set_ignore_cursor_events(spot.through);
    let webview = web_builder()
        .with_url(url)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_devtools(cfg!(debug_assertions))
        // Our own pages only: another page would get the IPC bridge.
        .with_navigation_handler(|u| u.starts_with(LOCAL_PAGES))
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = proxy.send_event(UserEvent::Bubble(req.body().clone()));
        });
    let webview = attach(webview, &window)?;
    Ok(BubbleWin { window, webview })
}

/// Port used only to keep one Iruist running at a time.
const INSTANCE_PORT: u16 = 47823;

/// Claims the single-instance lock. If Iruist is already running, asks it to
/// show its window and returns None so this process can exit.
pub fn claim_instance() -> Option<std::net::TcpListener> {
    match std::net::TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => Some(l),
        Err(_) => {
            let _ = std::net::TcpStream::connect_timeout(
                &([127, 0, 0, 1], INSTANCE_PORT).into(),
                std::time::Duration::from_millis(500),
            );
            None
        }
    }
}

/// App mark as raw RGBA, made by scripts/logo.py from assets/logo-source.png into
/// assets/icon{32,64}.rgba. Sizes: 32 (tray) and 64 (windows).
fn icon_rgba(size: u32) -> Vec<u8> {
    match size {
        32 => include_bytes!("../assets/icon32.rgba").to_vec(),
        _ => include_bytes!("../assets/icon64.rgba").to_vec(),
    }
}

fn tell_autostart(webview: &wry::WebView) {
    let _ = webview.evaluate_script(&format!("window.__iruistAutostart && window.__iruistAutostart({})", crate::os::autostart_on()));
}

/// Pages the windows may show; anything else is refused.
const LOCAL_PAGES: &str = "http://127.0.0.1:47821/";

pub fn run(base: String, instance: std::net::TcpListener, start_hidden: bool) -> anyhow::Result<()> {
    let url = format!("{base}/desk");
    let bubble_url = format!("{base}/bubble");
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let p0 = event_loop.create_proxy();
    std::thread::spawn(move || {
        for conn in instance.incoming() {
            drop(conn);
            let _ = p0.send_event(UserEvent::Show);
        }
    });
    let p1 = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let _ = p1.send_event(UserEvent::Tray(e));
    }));
    let p2 = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = p2.send_event(UserEvent::Menu(e));
    })));

    let window = WindowBuilder::new()
        .with_title("Iruist")
        .with_inner_size(LogicalSize::new(1320.0, 840.0))
        .with_min_inner_size(LogicalSize::new(880.0, 560.0))
        .with_window_icon(WindowIcon::from_rgba(icon_rgba(64), 64, 64).ok())
        .with_visible(!start_hidden)
        .build(&event_loop)?;
    let p3 = event_loop.create_proxy();
    let webview = web_builder()
        .with_url(url)
        .with_background_color((11, 15, 29, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(|u| u.starts_with(LOCAL_PAGES))
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = p3.send_event(UserEvent::Desk(req.body().clone()));
        });
    let webview = attach(webview, &window)?;
    let main_id = window.id();
    let proxy = event_loop.create_proxy();
    let mut spot = load_spot();
    let mut bubble: Option<BubbleWin> = None;
    let mut main_hidden = start_hidden;

    let menu = Menu::new();
    let show = MenuItem::new("Open Iruist", true, None);
    // The global hotkeys exist on Windows only (Wayland gives apps no global keys).
    let (bub_label, through_label) = if cfg!(windows) {
        ("Camera bubble\tCtrl+Alt+B", "Bubble click-through\tCtrl+Alt+P")
    } else {
        ("Camera bubble", "Bubble click-through")
    };
    let bub = MenuItem::new(bub_label, true, None);
    let through = CheckMenuItem::new(through_label, true, spot.through, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&show, &bub, &through, &PredefinedMenuItem::separator(), &quit])?;
    let (show_id, bub_id, through_id, quit_id) = (show.id().clone(), bub.id().clone(), through.id().clone(), quit.id().clone());
    spawn_hotkeys(event_loop.create_proxy());
    let mut snap_at: Option<std::time::Instant> = None;
    let mut tray: Option<TrayIcon> = None;

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let mut toggle_bubble = false;
        let mut toggle_through = false;
        match event {
            Event::NewEvents(StartCause::Init) => {
                if spot.open {
                    match open_bubble(target, proxy.clone(), &bubble_url, &spot) {
                        Ok(b) => bubble = Some(b),
                        Err(e) => tracing::warn!("camera bubble: {e:#}"),
                    }
                }
                tray = TrayIconBuilder::new()
                    .with_menu(Box::new(menu.clone()))
                    .with_menu_on_left_click(false)
                    .with_tooltip("Iruist: camera running")
                    .with_icon(tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).expect("icon"))
                    .build()
                    .ok();
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if window_id == main_id => {
                spot.open = bubble.is_some();
                save_spot(&spot);
                bubble.take();
                tray.take();
                crate::audio::shutdown();
                *flow = ControlFlow::Exit;
            }
            Event::WindowEvent { window_id, event: WindowEvent::Resized(sz), .. } if window_id == main_id => {
                let hidden = sz.width == 0 || sz.height == 0 || window.is_minimized();
                if hidden != main_hidden {
                    main_hidden = hidden;
                    tell_hidden(&webview, hidden);
                }
            }
            Event::WindowEvent { window_id, event, .. } if bubble.as_ref().is_some_and(|b| b.window.id() == window_id) => {
                let b = bubble.as_ref().unwrap();
                match event {
                    WindowEvent::CloseRequested => toggle_bubble = true,
                    // Minimized windows sit at -32000: not a spot to remember.
                    WindowEvent::Moved(p) if p.x > -30000 && p.y > -30000 && !b.window.is_minimized() => {
                        spot.x = p.x;
                        spot.y = p.y;
                        snap_at = Some(std::time::Instant::now() + std::time::Duration::from_millis(250));
                    }
                    WindowEvent::Resized(sz) => {
                        let hidden = sz.width == 0 || sz.height == 0 || b.window.is_minimized();
                        tell_hidden(&b.webview, hidden);
                        if !hidden {
                            let l = sz.to_logical::<f64>(b.window.scale_factor());
                            spot.w = l.width;
                            spot.h = l.height;
                            clip_bubble(&b.window, &spot.shape);
                        }
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == quit_id => {
                spot.open = bubble.is_some();
                save_spot(&spot);
                bubble.take();
                tray.take();
                crate::audio::shutdown();
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == bub_id => toggle_bubble = true,
            Event::UserEvent(UserEvent::Menu(e)) if e.id == through_id => toggle_through = true,
            Event::UserEvent(UserEvent::Hotkey(HK_BUBBLE)) => toggle_bubble = true,
            Event::UserEvent(UserEvent::Hotkey(HK_THROUGH)) => toggle_through = true,
            Event::UserEvent(UserEvent::Desk(m)) if m == "bubble" => toggle_bubble = true,
            // Page loaded: tell it whether its window is shown and about autostart.
            Event::UserEvent(UserEvent::Desk(m)) if m == "ready" => {
                tell_hidden(&webview, main_hidden);
                tell_autostart(&webview);
            }
            Event::UserEvent(UserEvent::Desk(m)) if m.starts_with("autostart:") => {
                crate::os::set_autostart(m == "autostart:on");
                tell_autostart(&webview);
            }
            Event::UserEvent(UserEvent::Desk(m)) if m == "camsetup" => crate::vcam::setup_camera(),
            Event::UserEvent(UserEvent::Desk(m)) if m == "fwfix" => {
                std::thread::spawn(crate::firewall::fix);
            }
            Event::UserEvent(UserEvent::Desk(m)) if m == "report" => {
                std::thread::spawn(crate::report::open);
            }
            Event::UserEvent(UserEvent::Desk(m)) if m == "logs" => {
                crate::os::reveal(&crate::data_dir().join("iruist.log"));
            }
            Event::UserEvent(UserEvent::Bubble(m)) => {
                if let Some(b) = &bubble {
                    let mut it = m.split(':');
                    match it.next() {
                        Some("drag") => {
                            let _ = b.window.drag_window();
                        }
                        Some("shape") => {
                            spot.shape = if it.next() == Some("square") { "square" } else { "circle" }.to_string();
                            clip_bubble(&b.window, &spot.shape);
                            save_spot(&spot);
                        }
                        Some("scale") => {
                            if let Some(side) = it.next().and_then(|v| v.parse::<f64>().ok()) {
                                scale_bubble(&b.window, side);
                            }
                        }
                        Some("close") => toggle_bubble = true,
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::Show) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                if main_hidden {
                    main_hidden = false;
                    tell_hidden(&webview, false);
                }
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == show_id => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                if main_hidden {
                    main_hidden = false;
                    tell_hidden(&webview, false);
                }
            }
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                if main_hidden {
                    main_hidden = false;
                    tell_hidden(&webview, false);
                }
            }
            _ => {}
        }
        // Snap once the drag is over (button released and the bubble still for a moment).
        if let Some(t) = snap_at {
            if std::time::Instant::now() >= t {
                if mouse_down() {
                    snap_at = Some(std::time::Instant::now() + std::time::Duration::from_millis(150));
                } else {
                    snap_at = None;
                    if let Some(b) = &bubble {
                        snap_bubble(&b.window);
                    }
                    save_spot(&spot);
                }
            }
            if let Some(t) = snap_at {
                *flow = ControlFlow::WaitUntil(t);
            }
        }
        if toggle_through {
            spot.through = !spot.through;
            through.set_checked(spot.through);
            if let Some(b) = &bubble {
                let _ = b.window.set_ignore_cursor_events(spot.through);
            }
            save_spot(&spot);
        }
        // A minimized bubble has no taskbar button: "toggle" brings it back instead of closing it.
        if toggle_bubble && bubble.as_ref().is_some_and(|b| b.window.is_minimized()) {
            let b = bubble.as_ref().unwrap();
            b.window.set_minimized(false);
            b.window.set_always_on_top(true);
            tell_hidden(&b.webview, false);
        } else if toggle_bubble {
            if bubble.take().is_some() {
                spot.open = false;
            } else {
                match open_bubble(target, proxy.clone(), &bubble_url, &spot) {
                    Ok(b) => {
                        bubble = Some(b);
                        spot.open = true;
                    }
                    Err(e) => tracing::warn!("camera bubble: {e:#}"),
                }
            }
            save_spot(&spot);
        }
    });
}
