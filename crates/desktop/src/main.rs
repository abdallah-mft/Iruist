//! Iruist desktop: serves the phone web app over HTTPS, receives H.264 +
//! PCM over WebSocket, feeds the virtual camera / mic, and hosts the
//! desktop control panel at http://127.0.0.1:47821.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod decode;
mod effects;
mod firewall;
mod gui;
mod hub;
mod os;
mod pair;
mod render;
mod report;
mod segment;
mod update;
mod usb;
mod vcam;
mod video;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;

pub const HTTP_PORT: u16 = 47821;
/// Native app port: phone role only, plain WebSocket.
pub const APP_PORT: u16 = 47822;
/// Phone app over Wi-Fi: TLS, certificate key pinned by the phone after pairing.
pub const APP_TLS_PORT: u16 = 47824;

fn data_dir() -> PathBuf {
    // Portable copy: a portable.txt next to the exe keeps settings in .\data instead of AppData.
    let portable = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        .filter(|d| d.join("portable.txt").exists());
    let d = match portable {
        Some(dir) => dir.join("data"),
        None => dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Iruist"),
    };
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Adapters a phone can never reach: virtual machines, containers, WSL. Announcing
/// their addresses sends phones to a dead end.
fn virtual_adapter(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["vmware", "virtualbox", "vethernet", "hyper-v", "wsl", "docker", "loopback", "bluetooth", "npcap"]
        .iter()
        .any(|k| n.contains(k))
}

fn lan_ips() -> Vec<IpAddr> {
    let mut ips: Vec<IpAddr> = local_ip_address::list_afinet_netifas()
        .map(|v| v.into_iter().filter(|(name, _)| !virtual_adapter(name)).map(|(_, ip)| ip).collect())
        .unwrap_or_default();
    ips.retain(|ip| ip.is_ipv4() && !ip.is_loopback() && !ip.to_string().starts_with("169.254"));
    // Prefer the default-route address first.
    if let Ok(primary) = local_ip_address::local_ip() {
        ips.retain(|i| *i != primary);
        ips.insert(0, primary);
    }
    ips
}

/// Self-signed cert covering all LAN IPs. Reused across runs so the phone
/// only has to accept it once; regenerated when the IP set changes, always with
/// the same key, so the key fingerprint the phone pins stays valid.
/// Returns (cert PEM, key PEM, key fingerprint).
fn load_or_create_cert(ips: &[IpAddr]) -> anyhow::Result<(Vec<u8>, Vec<u8>, String)> {
    let dir = data_dir();
    let (cp, kp, sp) = (dir.join("cert.pem"), dir.join("key.pem"), dir.join("cert.sans"));
    let mut sans: Vec<String> = ips.iter().map(|i| i.to_string()).collect();
    sans.push("localhost".into());
    sans.sort();
    let want = sans.join(",");
    let key = match std::fs::read_to_string(&kp).ok().and_then(|k| rcgen::KeyPair::from_pem(&k).ok()) {
        Some(k) => k,
        None => {
            let k = rcgen::KeyPair::generate().context("generate key")?;
            std::fs::write(&kp, k.serialize_pem())?;
            let _ = std::fs::remove_file(&sp);
            k
        }
    };
    let fp = pair::key_fingerprint(&rcgen::PublicKeyData::subject_public_key_info(&key));
    if let (Ok(c), Ok(s)) = (std::fs::read(&cp), std::fs::read_to_string(&sp)) {
        if s == want {
            return Ok((c, key.serialize_pem().into_bytes(), fp));
        }
    }
    let cert = rcgen::CertificateParams::new(sans).context("cert params")?.self_signed(&key).context("sign cert")?;
    let c = cert.pem().into_bytes();
    std::fs::write(&cp, &c)?;
    std::fs::write(&sp, want)?;
    Ok((c, key.serialize_pem().into_bytes(), fp))
}

/// The mDNS host for this PC: `iruist-<name>.local.`, one DNS label of at most 63 bytes.
fn mdns_host(pc: &str) -> String {
    let label: String = format!("iruist-{pc}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .take(63)
        .collect();
    format!("{}.local.", label.trim_end_matches('-'))
}

/// Announce `_iruist._tcp` so the phone app finds this PC without an IP.
fn advertise(ips: &[IpAddr], fp: &str) -> Option<mdns_sd::ServiceDaemon> {
    let mdns = mdns_sd::ServiceDaemon::new().ok()?;
    // The phone server listens on IPv4 only. Announcing IPv6 too (Linux always has a
    // link-local fe80:: address on Wi-Fi) made phones dial an address nothing answers on.
    if let Err(e) = mdns.disable_interface(mdns_sd::IfKind::IPv6) {
        tracing::warn!("mDNS: could not leave out IPv6: {e}");
    }
    let host = hub::pc_name();
    let props = [("name", host.as_str()), ("v", env!("CARGO_PKG_VERSION")), ("tls", "1"), ("fp", fp)];
    let info = mdns_sd::ServiceInfo::new(
        "_iruist._tcp.local.",
        &host,
        // Our own host name, not the system's: on Linux avahi-daemon already owns
        // <hostname>.local and answers it with every address, IPv6 link-local included.
        &mdns_host(&host),
        ips,
        APP_TLS_PORT,
        &props[..],
    )
    .ok()?
    // Follow address changes (sleep/wake, another Wi-Fi) without a restart.
    .enable_addr_auto();
    match mdns.register(info) {
        Ok(()) => tracing::info!("mDNS: advertising {host} on port {APP_TLS_PORT}"),
        Err(e) => tracing::warn!("mDNS failed: {e}"),
    }
    Some(mdns)
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless");
    init_logging(headless);
    gui::prepare_env();
    let rt = tokio::runtime::Runtime::new()?;
    if headless {
        return rt.block_on(serve(args, true));
    }
    // Already running (maybe hidden in the tray): bring that window up and exit.
    let Some(instance) = gui::claim_instance() else {
        return Ok(());
    };
    std::thread::spawn(move || {
        if let Err(e) = rt.block_on(serve(args, false)) {
            tracing::error!("server stopped: {e:#}");
            std::process::exit(1);
        }
    });
    // Started with Windows: stay in the tray until opened.
    let hidden = std::env::args().any(|a| a == "--tray");
    let r = gui::run(format!("http://127.0.0.1:{HTTP_PORT}"), instance, hidden);
    if let Err(e) = &r {
        tracing::error!("could not start: {e:#}");
        os::fatal(&format!("Iruist could not start.\n\n{e:#}\n\nThe log is in {}", data_dir().display()));
    }
    r
}

/// Console when headless or debug; otherwise a log file next to the settings.
fn init_logging(console: bool) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    if console || cfg!(debug_assertions) {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    } else {
        // Keep the previous run's log (it holds the crash, if there was one).
        let log = data_dir().join("iruist.log");
        let _ = std::fs::rename(&log, data_dir().join("iruist.prev.log"));
        if let Ok(f) = std::fs::File::create(log) {
            tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(std::sync::Mutex::new(f)).init();
        }
    }
    // Panics go to the log with a backtrace, not into the void of a windowless app.
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        tracing::error!("crash: {info}\n{bt}");
    }));
}

async fn serve(args: Vec<String>, console: bool) -> anyhow::Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| parse_size(s))
        .unwrap_or((1920, 1080));

    let ips = lan_ips();
    let hub = hub::Hub::start(out, data_dir(), ips.clone());
    let app = hub::router(hub.clone());
    // IRUIST_NO_USB=1: Wi-Fi only (testing pairing with a phone that is plugged in).
    if std::env::var_os("IRUIST_NO_USB").is_none() {
        usb::spawn();
    }

    let (cert, key, fp) = load_or_create_cert(&ips)?;
    *hub.fp.lock().unwrap() = fp.clone();
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(cert, key).await?;

    let http: SocketAddr = ([127, 0, 0, 1], HTTP_PORT).into();
    let a2 = app.into_make_service_with_connect_info::<SocketAddr>();
    let s2 = tokio::spawn(axum_server::bind(http).serve(a2));
    let a3 = hub::phone_router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    // Plain WebSocket only on loopback: the USB (adb reverse) tunnel. Wi-Fi phones use TLS.
    let s3 = tokio::spawn(axum_server::bind(SocketAddr::from(([127, 0, 0, 1], APP_PORT))).serve(a3));
    let a4 = hub::phone_router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let s4 = tokio::spawn(axum_server::bind_rustls(SocketAddr::from(([0, 0, 0, 0], APP_TLS_PORT)), tls).serve(a4));
    let _mdns = advertise(&ips, &fp);
    {
        let hub = hub.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                t.tick().await;
                hub.standby_tick();
            }
        });
    }
    {
        let hub = hub.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(std::time::Duration::from_secs(5));
            let mut n = 0u32;
            loop {
                t.tick().await;
                // The network type changes when the PC joins another Wi-Fi.
                if n % 3 == 0 {
                    let before = firewall::last();
                    if tokio::task::spawn_blocking(firewall::refresh).await.is_ok_and(|now| now != before) {
                        hub.send_info();
                    }
                }
                n += 1;
                let ips = tokio::task::spawn_blocking(lan_ips).await.unwrap_or_default();
                if !ips.is_empty() {
                    hub.set_ips(ips);
                }
            }
        });
    }

    if console {
        println!("\n  Iruist is running.");
        println!("  Control panel:  http://127.0.0.1:{HTTP_PORT}/desk");
        println!("  Phone: open the Iruist app (same Wi-Fi, or USB with debugging on).\n");
    }

    tokio::select! {
        r = s2 => r?.context("http server")?,
        r = s3 => r?.context("app server")?,
        r = s4 => r?.context("app TLS server")?,
        _ = stop_signal() => {
            audio::shutdown();
            // A window may be open on the main thread: end the whole app here.
            std::process::exit(0);
        }
    }
    Ok(())
}

/// Ctrl+C, or on Linux the SIGTERM that logging out or `kill` sends.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            },
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
