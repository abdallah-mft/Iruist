// Windows resources for iruist.exe: the app icon and version info shown in Explorer.
fn main() {
    println!("cargo:rerun-if-changed=assets/iruist.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/iruist.ico")
            .set("ProductName", "Iruist")
            .set("FileDescription", "Iruist - phone as webcam")
            .set("CompanyName", "Iruist (open source)")
            .set("LegalCopyright", "MIT OR Apache-2.0");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}
