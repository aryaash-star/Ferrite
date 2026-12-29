fn main() {
    let ico = "assets/ferrite.ico";
    println!("cargo:rerun-if-changed={ico}");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert!(
            std::path::Path::new(ico).is_file(),
            "missing Windows launcher icon: {ico}"
        );
        let mut res = winresource::WindowsResource::new();
        let version = env!("CARGO_PKG_VERSION");
        res.set("FileVersion", version);
        res.set("ProductVersion", version);
        res.set_icon(ico);
        res.compile().expect("embedding ferrite.ico");
    }
}