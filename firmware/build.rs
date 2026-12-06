//! This build script copies the `memory.x` file from the crate root into
//! a directory where the linker can always find it at build time.
//! For many projects this is optional, as the linker always searches the
//! project root directory -- wherever `Cargo.toml` is. However, if you
//! are using a workspace or have a more complicated build setup, this
//! build script becomes required. Additionally, by requesting that
//! Cargo re-run the build script whenever `memory.x` is changed,
//! updating `memory.x` ensures a rebuild of the application with the
//! new memory settings.

use std::env;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

/// Read `WIFI_NETWORK`, `WIFI_PASSWORD` and `OTA_TOKEN` from the environment,
/// falling back to the git-ignored `wifi.env` file (`KEY=value` lines), and hand
/// them to the compiler so the firmware can use `env!`. Keeps secrets out of the source.
fn wifi_credentials() {
    println!("cargo:rerun-if-changed=wifi.env");
    println!("cargo:rerun-if-env-changed=WIFI_NETWORK");
    println!("cargo:rerun-if-env-changed=WIFI_PASSWORD");
    println!("cargo:rerun-if-env-changed=OTA_TOKEN");

    let file = std::fs::read_to_string("wifi.env").unwrap_or_default();
    for key in ["WIFI_NETWORK", "WIFI_PASSWORD", "OTA_TOKEN"] {
        let from_file = file.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        });
        let value = env::var(key).ok().or(from_file).unwrap_or_else(|| {
            panic!("{key} is not set: export it or add `{key}=...` to firmware/wifi.env (see wifi.env.example)")
        });
        if key == "OTA_TOKEN" && !(1..=32).contains(&value.len()) {
            panic!("OTA_TOKEN must be 1 to 32 bytes long");
        }
        println!("cargo:rustc-env={key}={value}");
    }
}

fn main() {
    wifi_credentials();

    // Put `memory.x` in our output directory and ensure it's
    // on the linker search path.
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());

    // By default, Cargo will re-run a build script whenever
    // any file in the project changes. By specifying `memory.x`
    // here, we ensure the build script is only re-run when
    // `memory.x` is changed.
    println!("cargo:rerun-if-changed=memory.x");

    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rustc-link-arg-bins=-Tlink-rp.x");
    println!("cargo:rustc-link-arg-bins=-Tdefmt.x");
}
