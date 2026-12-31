#[cfg(feature = "embedded-config")]
#[path = "src/services/config/exchange_contract.rs"]
mod exchange_contract;
#[cfg(feature = "embedded-config")]
#[allow(dead_code)]
#[path = "src/services/config/model.rs"]
mod model;

fn main() {
    // The icons are compiled into the exe resource (tauri-winres) and into the binary
    // (tauri::generate_context!: the window and tray icon), but neither tauri-build nor
    // macro does not track icon files. Explicitly declare the dependency
    // of the build script from every file: replacing the logo is guaranteed
    // rebuilds the window, tray, and installer resources.
    for icon in [
        "icons/32x32.png",
        "icons/128x128.png",
        "icons/128x128@2x.png",
        "icons/icon.png",
        "icons/icon.ico",
    ] {
        println!("cargo:rerun-if-changed={icon}");
    }

    // Managed rollout profile: validate and serialize the typed config into
    // OUT_DIR so embedded.rs can include_str! it. Without the feature the
    // environment variable is deliberately ignored.
    println!("cargo:rerun-if-env-changed=KMPB_EMBED_CONFIG");
    #[cfg(feature = "embedded-config")]
    {
        use std::io::Read;
        let profile_path = std::env::var_os("KMPB_EMBED_CONFIG").unwrap_or_else(|| {
            panic!(
                "KMPB_EMBED_CONFIG must point to a kmaruda-config.json when building with --features embedded-config"
            )
        });
        let profile_path = std::path::PathBuf::from(profile_path);
        println!("cargo:rerun-if-changed={}", profile_path.display());
        let mut bytes = Vec::new();
        std::fs::File::open(&profile_path)
            .and_then(|file| {
                file.take(exchange_contract::MAX_EXCHANGE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .expect("KMPB_EMBED_CONFIG: cannot read profile");
        assert!(
            bytes.len() <= exchange_contract::MAX_EXCHANGE_BYTES,
            "KMPB_EMBED_CONFIG: profile exceeds 10 MiB"
        );
        let json = std::str::from_utf8(&bytes).expect("KMPB_EMBED_CONFIG: profile is not UTF-8");
        let profile = exchange_contract::parse_config_share(json)
            .unwrap_or_else(|error| panic!("KMPB_EMBED_CONFIG: {error}"));
        // Never embed the input JSON: unknown fields may contain accidentally supplied secrets.
        let embedded = serde_json::to_vec(&profile)
            .expect("KMPB_EMBED_CONFIG: cannot serialize validated profile");
        assert!(
            embedded.len() <= exchange_contract::MAX_EXCHANGE_BYTES,
            "KMPB_EMBED_CONFIG: normalized profile exceeds 10 MiB"
        );
        let out =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"))
                .join("embedded-config.json");
        std::fs::write(out, embedded).expect("KMPB_EMBED_CONFIG: cannot write embedded profile");
    }

    tauri_build::build()
}
