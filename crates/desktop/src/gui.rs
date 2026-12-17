//! Native app window (WebView2 via wry) plus tray icon. Closing the window
//! quits the app.

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon as WindowIcon, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::WebViewBuilderExtWindows;
use wry::WebViewBuilder;

enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Show,
    /// Message from the main panel page (`window.ipc.postMessage`).
    Desk(String),
    /// Message from the camera bubble page.
    Bubble(String),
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
}

impl Default for BubbleSpot {
    fn default() -> Self {
        Self { open: false, x: 80, y: 80, w: 260.0, h: 260.0, shape: "circle".into() }
    }
}

/// WebView2 flags (all webviews of the app must share them). Measured: ~90 MB less RAM, mostly
/// in the GPU process. Canvas video drawing stays GPU accelerated; only page raster is on CPU,
/// which for this UI is tiny. The first entry keeps wry's defaults.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --force-gpu-mem-available-mb=96 --disable-gpu-rasterization --renderer-process-limit=1 \
     --disable-background-networking";

/// Smallest and largest bubble side, logical px. Largest is also capped to 80% of the screen height.
const BUBBLE_MIN: f64 = 120.0;
const BUBBLE_MAX: f64 = 640.0;

/// The page draws the smooth (antialiased) shape on a transparent window. The window region is
/// cut a few pixels outside that shape so clicks beside it reach the window underneath; its
/// jagged edge lies where the window is already fully transparent, so it never shows.
#[cfg(windows)]
fn clip_bubble(window: &tao::window::Window, shape: &str) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{CreateEllipticRgn, CreateRoundRectRgn, SetWindowRgn};
    let sz = window.outer_size();
    let (w, h) = (sz.width as i32, sz.height as i32);
    if w < 2 || h < 2 {
        return;
    }
    let m = (2.0 * window.scale_factor()).round() as i32;
    let hwnd = HWND(window.hwnd() as _);
    unsafe {
        let rgn = if shape == "square" {
            let r = (w.min(h) as f32 * 0.44) as i32 + 2 * m;
            CreateRoundRectRgn(-m, -m, w + m + 1, h + m + 1, r, r)
        } else {
            CreateEllipticRgn(-m, -m, w + m + 1, h + m + 1)
        };
        // The system owns the region after this call.
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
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
    let mut b = WindowBuilder::new()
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
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        b = b.with_skip_taskbar(true).with_undecorated_shadow(false);
    }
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
    let webview = WebViewBuilder::new()
        .with_additional_browser_args(BROWSER_ARGS)
        .with_url(url)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_devtools(cfg!(debug_assertions))
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = proxy.send_event(UserEvent::Bubble(req.body().clone()));
        })
        .build(&window)?;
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

/// App mark, drawn at any size: lavender tile with an ink outline, midnight
/// lens with a gold ring and glint, sage signal dot. Same geometry as web/logo.svg.
fn icon_rgba(size: u32) -> Vec<u8> {
    let k = size as f32 / 64.0;
    let mut px = vec![0u8; (size * size * 4) as usize];
    // Coverage of a shape from its signed distance (in output pixels).
    let cov = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    let over = |dst: &mut [u8], c: [u8; 3], a: f32| {
        if a <= 0.0 {
            return;
        }
        let da = dst[3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        for i in 0..3 {
            let v = (c[i] as f32 * a + dst[i] as f32 * da * (1.0 - a)) / oa.max(1e-6);
            dst[i] = v as u8;
        }
        dst[3] = (oa * 255.0) as u8;
    };
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let i = ((y * size + x) * 4) as usize;
            let p = &mut px[i..i + 4];
            let circle = |cx: f32, cy: f32, r: f32| (((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() - r) * k;
            // Rounded tile 4.5..59.5, radius 16.
            let (hx, hy, r) = (27.5f32, 27.5f32, 16.0f32);
            let qx = (fx - 32.0).abs() - (hx - r);
            let qy = (fy - 32.0).abs() - (hy - r);
            let tile = ((qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r) * k;
            let stroke = (1.5 * k).max(0.8);
            over(p, [11, 15, 29], cov(tile - stroke));
            over(p, [207, 202, 255], cov(tile + stroke));
            over(p, [11, 15, 29], cov(circle(30.0, 35.0, 17.0)));
            let ring = circle(30.0, 35.0, 10.5).abs() - 2.25 * k;
            over(p, [250, 227, 174], cov(ring));
            over(p, [207, 202, 255], cov(circle(30.0, 35.0, 4.6)));
            over(p, [255, 255, 255], cov(circle(25.4, 30.4, 2.3)));
            over(p, [11, 15, 29], cov(circle(48.0, 16.5, 7.3)));
            over(p, [156, 199, 164], cov(circle(48.0, 16.5, 6.0 - 1.3)));
        }
    }
    px
}

pub fn run(base: String, instance: std::net::TcpListener) -> anyhow::Result<()> {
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
        .build(&event_loop)?;
    let p3 = event_loop.create_proxy();
    let webview = WebViewBuilder::new()
        .with_additional_browser_args(BROWSER_ARGS)
        .with_url(url)
        .with_background_color((11, 15, 29, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = p3.send_event(UserEvent::Desk(req.body().clone()));
        })
        .build(&window)?;
    let main_id = window.id();
    let proxy = event_loop.create_proxy();
    let mut spot = load_spot();
    let mut bubble: Option<BubbleWin> = None;
    let mut main_hidden = false;

    let menu = Menu::new();
    let show = MenuItem::new("Open Iruist", true, None);
    let bub = MenuItem::new("Camera bubble", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&show, &bub, &PredefinedMenuItem::separator(), &quit])?;
    let (show_id, bub_id, quit_id) = (show.id().clone(), bub.id().clone(), quit.id().clone());
    let mut tray: Option<TrayIcon> = None;

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let mut toggle_bubble = false;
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
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == bub_id => toggle_bubble = true,
            Event::UserEvent(UserEvent::Desk(m)) if m == "bubble" => toggle_bubble = true,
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
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == show_id => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            _ => {}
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

#[cfg(test)]
mod tests {
    /// Writes the icon as raw RGBA to IRUIST_ICON_OUT for a visual check.
    #[test]
    fn icon_dump() {
        let Ok(out) = std::env::var("IRUIST_ICON_OUT") else { return };
        std::fs::write(out, super::icon_rgba(128)).unwrap();
    }
}
