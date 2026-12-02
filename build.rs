//! build.rs — compile the Objective-C AppKit bridge into the crate on macOS.
//!
//! `native/macos.m` implements the `ivrit_*` C ABI declared in `src/platform.rs`.
//! Non-macOS targets get the pure-Rust stubs and no C sources at all.

use std::env;
use std::path::Path;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return;
    }

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let source = Path::new(&manifest_dir).join("native").join("macos.m");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed={}", Path::new(&manifest_dir).join("native").join("Info.plist").display());

    cc::Build::new()
        .file(&source)
        .flag("-fobjc-arc") // manual release/retain is illegal under ARC
        .warnings(true)
        .compile("ivrit_native");

    // Cocoa carries AppKit + Foundation; UserNotifications needs macOS 10.14+
    // and is guarded at runtime with `@available` on the native side.
    println!("cargo:rustc-link-lib=framework=Cocoa");
    println!("cargo:rustc-link-lib=framework=UserNotifications");
}
