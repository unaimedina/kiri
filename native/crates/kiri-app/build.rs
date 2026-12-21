//! Link settings for the `kiri` binary.
//!
//! * Rune builds deep frames in debug builds; the default 1 MiB main-thread stack overflows, so
//!   the binary reserves 16 MiB.
//! * The application manifest (`kiri.manifest`): per-monitor-v2 DPI awareness, common controls
//!   v6 (rfd's task dialogs, the tray menu) and `asInvoker`. The old UI framework embedded one
//!   through its `windows-manifest` feature; Rune does not, so the MSVC linker embeds ours.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=kiri.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/STACK:16777216");
    let manifest =
        std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("kiri.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
