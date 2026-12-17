//! Native app window (WebView2 via wry) plus tray icon. Closing the window
//! quits the app.

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon as WindowIcon, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::WebViewBuilder;

enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Show,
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

/// 32x32 mark: graphite rounded square, white lens ring, red tally dot.
fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = ((y * size + x) * 4) as usize;
            // Rounded square mask.
            let r = s * 0.22;
            let dx = (fx - s / 2.0).abs() - (s / 2.0 - r);
            let dy = (fy - s / 2.0).abs() - (s / 2.0 - r);
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() - r + dx.max(dy).min(0.0);
            let a = (0.5 - d).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let mut c = [35u8, 35, 37];
            let cd = ((fx - s * 0.46).powi(2) + (fy - s * 0.54).powi(2)).sqrt();
            let ring = (1.0 - ((cd - s * 0.24).abs() - s * 0.05).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let mix = |a: u8, b: u8, t: f32| (a as f32 + (b as f32 - a as f32) * t) as u8;
            c = [mix(c[0], 237, ring), mix(c[1], 237, ring), mix(c[2], 237, ring)];
            let td = ((fx - s * 0.79).powi(2) + (fy - s * 0.21).powi(2)).sqrt();
            let tally = (s * 0.085 + 0.5 - td).clamp(0.0, 1.0);
            c = [mix(c[0], 229, tally), mix(c[1], 72, tally), mix(c[2], 77, tally)];
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], (a * 255.0) as u8]);
        }
    }
    px
}

pub fn run(url: String, instance: std::net::TcpListener) -> anyhow::Result<()> {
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
    let _webview = WebViewBuilder::new()
        .with_url(url)
        .with_background_color((11, 15, 29, 255))
        .with_devtools(cfg!(debug_assertions))
        .build(&window)?;

    let menu = Menu::new();
    let show = MenuItem::new("Open Iruist", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&show, &PredefinedMenuItem::separator(), &quit])?;
    let (show_id, quit_id) = (show.id().clone(), quit.id().clone());
    let mut tray: Option<TrayIcon> = None;

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                tray = TrayIconBuilder::new()
                    .with_menu(Box::new(menu.clone()))
                    .with_menu_on_left_click(false)
                    .with_tooltip("Iruist: camera running")
                    .with_icon(tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).expect("icon"))
                    .build()
                    .ok();
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                tray.take();
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::Menu(e)) if e.id == quit_id => {
                tray.take();
                *flow = ControlFlow::Exit;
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
    });
}
