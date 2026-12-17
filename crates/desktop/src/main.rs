//! Iruist desktop: serves the phone web app over HTTPS, receives H.264 +
//! PCM over WebSocket, feeds the virtual camera / mic, and hosts the
//! desktop control panel at http://127.0.0.1:47821.

mod audio;
mod hub;
mod render;
mod usb;
mod vcam;
mod video;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;

pub const HTTPS_PORT: u16 = 47820;
pub const HTTP_PORT: u16 = 47821;

fn data_dir() -> PathBuf {
    let d = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Iruist");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn lan_ips() -> Vec<IpAddr> {
    let mut ips: Vec<IpAddr> = local_ip_address::list_afinet_netifas()
        .map(|v| v.into_iter().map(|(_, ip)| ip).collect())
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
/// only has to accept it once; regenerated when the IP set changes.
fn load_or_create_cert(ips: &[IpAddr]) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let dir = data_dir();
    let (cp, kp, sp) = (dir.join("cert.pem"), dir.join("key.pem"), dir.join("cert.sans"));
    let mut sans: Vec<String> = ips.iter().map(|i| i.to_string()).collect();
    sans.push("localhost".into());
    sans.sort();
    let want = sans.join(",");
    if let (Ok(c), Ok(k), Ok(s)) = (std::fs::read(&cp), std::fs::read(&kp), std::fs::read_to_string(&sp)) {
        if s == want {
            return Ok((c, k));
        }
    }
    let ck = rcgen::generate_simple_self_signed(sans).context("generate cert")?;
    let (c, k) = (ck.cert.pem().into_bytes(), ck.signing_key.serialize_pem().into_bytes());
    std::fs::write(&cp, &c)?;
    std::fs::write(&kp, &k)?;
    std::fs::write(&sp, want)?;
    Ok((c, k))
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let args: Vec<String> = std::env::args().collect();
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| parse_size(s))
        .unwrap_or((1920, 1080));
    let no_browser = args.iter().any(|a| a == "--no-browser");

    let ips = lan_ips();
    let hub = hub::Hub::start(out, data_dir(), ips.clone());
    let app = hub::router(hub.clone());
    usb::spawn();

    let (cert, key) = load_or_create_cert(&ips)?;
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(cert, key).await?;

    let https: SocketAddr = ([0, 0, 0, 0], HTTPS_PORT).into();
    let http: SocketAddr = ([127, 0, 0, 1], HTTP_PORT).into();
    let a1 = app.clone().into_make_service_with_connect_info::<SocketAddr>();
    let a2 = app.into_make_service_with_connect_info::<SocketAddr>();
    let s1 = tokio::spawn(axum_server::bind_rustls(https, tls).serve(a1));
    let s2 = tokio::spawn(axum_server::bind(http).serve(a2));

    println!("\n  Iruist is running.\n");
    for ip in &ips {
        println!("  Phone (Wi-Fi):  https://{ip}:{HTTPS_PORT}/");
    }
    println!("  Phone (USB):    plug in with USB debugging on; Chrome opens automatically");
    println!("  Desktop panel:  http://127.0.0.1:{HTTP_PORT}/desk\n");
    if let Some(ip) = ips.first() {
        let url = format!("https://{ip}:{HTTPS_PORT}/");
        if let Ok(code) = qrcode::QrCode::new(url.as_bytes()) {
            let s = code
                .render::<qrcode::render::unicode::Dense1x2>()
                .dark_color(qrcode::render::unicode::Dense1x2::Light)
                .light_color(qrcode::render::unicode::Dense1x2::Dark)
                .build();
            println!("{s}\n  Scan with the phone camera, open in Chrome, accept the certificate warning once.\n");
        }
    }
    if !no_browser {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &format!("http://127.0.0.1:{HTTP_PORT}/desk")])
            .spawn();
    }

    tokio::select! {
        r = s1 => r?.context("https server")?,
        r = s2 => r?.context("http server")?,
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}
