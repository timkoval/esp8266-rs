use std::env;
use std::path::{Path, PathBuf};

const SDK_LIBS: &[&str] = &[
    "hal",
    "phy",
    "pp",
    "net80211",
    "wpa",
    "crypto",
    "main",
    "wps",
    "espnow",
    "smartconfig",
    "airkiss",
    "wpa2",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ESP8266_NONOS_SDK_DIR");
    println!("cargo:rerun-if-env-changed=ESP8266_LWIP_LIB");

    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("xtensa") {
        return;
    }

    let sdk = env::var("ESP8266_NONOS_SDK_DIR")
        .expect("ESP8266_NONOS_SDK_DIR must point at an ESP8266 NONOS SDK 3.0.5 tree");
    let sdk = PathBuf::from(sdk);
    assert!(
        sdk.join("include").is_dir(),
        "ESP8266_NONOS_SDK_DIR={} has no include/ directory",
        sdk.display()
    );

    let lib_root = sdk.join("lib");
    let lib_dir = if lib_root.join("NONOSDK305").is_dir() {
        lib_root.join("NONOSDK305")
    } else {
        lib_root.clone()
    };
    assert!(
        lib_dir.is_dir(),
        "no SDK archive directory at {}",
        lib_dir.display()
    );
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    if lib_root.is_dir() {
        println!("cargo:rustc-link-search=native={}", lib_root.display());
    }

    for lib in SDK_LIBS {
        if archive_exists(&lib_dir, lib) || archive_exists(&lib_root, lib) {
            println!("cargo:rustc-link-lib=static:-bundle={lib}");
        }
    }

    let lwip = env::var("ESP8266_LWIP_LIB").unwrap_or_else(|_| "none".to_string());
    if lwip != "none" {
        assert!(
            archive_exists(&lib_dir, &lwip) || archive_exists(&lib_root, &lwip),
            "lwIP archive lib{lwip}.a not found under {} or {}; set ESP8266_LWIP_LIB or place it there",
            lib_dir.display(),
            lib_root.display()
        );
        println!("cargo:rustc-link-lib=static:-bundle={lwip}");
    }
}

fn archive_exists(dir: &Path, name: &str) -> bool {
    dir.join(format!("lib{name}.a")).is_file()
}
