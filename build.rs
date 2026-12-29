fn main() {
    println!("cargo:rerun-if-changed=assets/multi-audio.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/multi-audio.ico")
            .set_manifest_file("assets/app.manifest")
            .set("ProductName", "Multi-Audio")
            .set(
                "FileDescription",
                "Multi-Audio - Multi-Device Windows Audio Router",
            )
            .set("OriginalFilename", "Multi-Audio.exe")
            .set("InternalName", "Multi-Audio.exe")
            .set("CompanyName", "VelAstra")
            .set("LegalCopyright", "GPL-3.0");

        if let Err(err) = res.compile() {
            panic!("Failed to compile Windows resources: {err}");
        }
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg-bin=Multi-Audio=/IGNORE:4199");
        for dll in [
            "d2d1.dll",
            "dwrite.dll",
            "dwmapi.dll",
            "uiautomationcore.dll",
            "mmdevapi.dll",
            "propsys.dll",
            "avrt.dll",
            "OLEAUT32.dll",
            "ole32.dll",
            "advapi32.dll",
            "gdi32.dll",
        ] {
            println!("cargo:rustc-link-arg-bin=Multi-Audio=/DELAYLOAD:{dll}");
        }
    }
}
