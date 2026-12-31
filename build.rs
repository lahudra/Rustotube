fn main() {
    // Keep USER32 out of the Win32k-restricted script process and decoder DLLs out of the UI.
    println!("cargo:rustc-link-lib=delayimp");
    for dll in [
        "user32",
        "gdi32",
        "dwmapi",
        "mfplay",
        "mf",
        "mfplat",
        "propsys",
        "ole32",
        "oleaut32",
        "combase",
        "comdlg32",
        "windowscodecs",
    ] {
        println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rerun-if-changed=assets/plane.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    winresource::WindowsResource::new()
        .set("ProductName", "Rustotube")
        .set("FileDescription", "Rustotube")
        .set_icon("assets/plane.ico")
        .set_manifest_file("assets/app.manifest")
        .compile()
        .expect("Windows SDK required");
}
