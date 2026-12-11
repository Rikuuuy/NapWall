//! Embeds `napwallpaper.manifest`. Windows only allows `WS_EX_LAYERED` on a child window (the
//! wallpaper under `Progman` on Windows 11 24H2+) when the manifest declares Windows 8 or
//! later support; without it `CreateWindowExW` fails.

fn main() {
    println!("cargo:rerun-if-changed=napwallpaper.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
        let manifest = std::path::Path::new(&dir).join("napwallpaper.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
}
