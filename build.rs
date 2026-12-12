fn main() {
    // Cross builds use link-time declarations only. macOS supplies both frameworks.
    // A native Mac build uses the installed Apple SDK without an override.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Leave room for LC_CODE_SIGNATURE on both Intel and arm64 slices.
        println!("cargo:rustc-link-arg=-Wl,-headerpad,4096");
        println!("cargo:rerun-if-env-changed=LUMEN_MACOS_FRAMEWORKS");
        if let Ok(dir) = std::env::var("LUMEN_MACOS_FRAMEWORKS") {
            println!("cargo:rustc-link-search=framework={dir}");
            println!("cargo:rustc-link-search=native={dir}");
            println!("cargo:rustc-link-arg=-Wl,-needed_framework,WebKit");
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=packaging/Lumen.ico");
    #[cfg(windows)]
    if let Err(err) = winresource::WindowsResource::new()
        .set_icon("packaging/Lumen.ico")
        .set("ProductName", "Lumen")
        .set("FileDescription", "Lumen")
        .compile()
    {
        eprintln!("cargo:warning=icon: {err}");
    }
}
