//! With the `sdl3` feature (the default): links SDL3. On the TV (armv7 Linux) the static libSDL3.a of webosbrew's SDL3
//! for webOS (`vendor/sdl3`, or `SDL3_DIR`); when it is missing this runs `bun scripts/fetch-sdl3.ts`, which downloads
//! the pinned release and checks its sha256. On a development host the system's SDL3 (Homebrew's on macOS), so the
//! SDL3 code builds, tests and previews there. An `sdl2`-only build links nothing.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SDL3_DIR");
    if std::env::var_os("CARGO_FEATURE_SDL3").is_none() {
        return;
    }
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os == "linux" && target_arch == "arm" {
        let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let dir = std::env::var_os("SDL3_DIR").map(PathBuf::from).unwrap_or_else(|| manifest.join("vendor/sdl3"));
        let lib = dir.join("lib");
        if !lib.join("libSDL3.a").exists() && std::env::var_os("SDL3_DIR").is_none() {
            fetch(&manifest);
        }
        if !lib.join("libSDL3.a").exists() {
            panic!("{}/libSDL3.a is missing: run `bun scripts/fetch-sdl3.ts` in native/ (or set SDL3_DIR)", lib.display());
        }
        println!("cargo:rerun-if-changed={}", lib.join("libSDL3.a").display());
        println!("cargo:rustc-link-search=native={}", lib.display());
        println!("cargo:rustc-link-lib=static=SDL3");
        // What libSDL3.a needs from the TV's libc (sdl3.pc Libs.private); Wayland, EGL, libhelpers, udev are dlopened
        for l in ["dl", "m", "rt", "pthread"] {
            println!("cargo:rustc-link-lib={l}");
        }
    } else {
        for dir in ["/opt/homebrew/lib", "/usr/local/lib"] {
            println!("cargo:rustc-link-search=native={dir}");
        }
        println!("cargo:rustc-link-lib=dylib=SDL3");
    }
}

/// `bun scripts/fetch-sdl3.ts` (Bun from PATH or Homebrew)
fn fetch(manifest: &std::path::Path) {
    for bun in ["bun", "/opt/homebrew/bin/bun", "/usr/local/bin/bun"] {
        let run = std::process::Command::new(bun).arg("scripts/fetch-sdl3.ts").current_dir(manifest).status();
        if let Ok(s) = run {
            if !s.success() {
                println!("cargo:warning=scripts/fetch-sdl3.ts failed ({s})");
            }
            return;
        }
    }
    println!("cargo:warning=no bun to run scripts/fetch-sdl3.ts");
}
