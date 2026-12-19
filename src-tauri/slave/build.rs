#[cfg(target_os = "windows")]
fn main() {
    use winresource::WindowsResource;

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = WindowsResource::new();

        // Set executable metadata
        res.set("FileDescription", "Slave app for Disactivity");
        res.set("ProductName", "Disactivity Slave");
        res.set("OriginalFilename", "slave.exe");
        res.set("LegalCopyright", "Copyright © 2026 holasoyender");
        res.set("CompanyName", "holasoyender");
        res.set("FileVersion", "0.0.1");
        res.set("ProductVersion", "0.0.1");
        res.set("InternalName", "slave");
        res.set("Comments", "Game activity simulator for Discord");

        // Compile the resource
        res.compile().expect("Failed to compile Windows resources");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    // The macOS helper needs a tiny AppKit entry point so the fake game process
    // registers with LaunchServices / NSWorkspace as a regular application.
    cc::Build::new()
        .file("src/macos.m")
        .flag("-fobjc-arc")
        .compile("disactivity_macos_slave");

    println!("cargo:rustc-link-lib=framework=Cocoa");
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn main() {}
