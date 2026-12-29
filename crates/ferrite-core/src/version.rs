//! What Minecraft states about itself (the client jar's `version.json`,
//! `SharedConstants.getCurrentVersion()`).

/// `WorldVersion.id()`.
pub const VERSION_ID: &str = "26.4";
/// `WorldVersion.name()`: level.dat, the server list, crash reports.
pub const VANILLA_VERSION: &str = "26.4";
/// `SharedConstants.getProtocolVersion()`.
pub const PROTOCOL_VERSION: i32 = 778;
/// `WorldVersion.dataVersion()` for 26.2 (`4903`), 26.3 (`5023`), and 26.4 (`5136`).
pub const DATA_VERSION_26_2: i32 = 4903;
pub const DATA_VERSION_26_3: i32 = 5023;
pub const DATA_VERSION: i32 = 5136;

static ACTIVE_DATA_VERSION: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Returns whether `version` matches any supported Ferrite resource/save DataVersion.
pub fn is_supported_data_version(version: i32) -> bool {
    matches!(version, DATA_VERSION_26_2 | DATA_VERSION_26_3 | DATA_VERSION)
}

/// Records the `data_version` from the loaded `ferrite-resources.json`.
pub fn set_active_data_version(version: i32) {
    ACTIVE_DATA_VERSION.store(version, std::sync::atomic::Ordering::Relaxed);
}

/// Returns the active resource pack's DataVersion (falling back to `--resources` version name, then `DATA_VERSION`).
pub fn active_data_version() -> i32 {
    let active = ACTIVE_DATA_VERSION.load(std::sync::atomic::Ordering::Relaxed);
    if active != 0 {
        return active;
    }
    match runtime_version().as_str() {
        "26.2" => DATA_VERSION_26_2,
        "26.3" => DATA_VERSION_26_3,
        _ => DATA_VERSION,
    }
}
/// `WorldVersion.packVersion(PackType.CLIENT_RESOURCES)`: (major, minor).
pub const RESOURCE_PACK_FORMAT: (i64, i64) = (104, 0);
/// `WorldVersion.packVersion(PackType.SERVER_DATA)`: (major, minor).
pub const DATA_PACK_FORMAT: (i64, i64) = (129, 0);
/// The Java major version the game runs on.
pub const JAVA_VERSION: u32 = 25;
/// `WorldVersion.stable()`: false for snapshots and pre-releases.
pub const STABLE: bool = true;
/// `WorldVersion.buildTime()` as `Date.toString()` prints it in UTC (`/version`).
pub const BUILD_TIME: &str = "Tue Dec 08 09:53:28 UTC 2026";

/// Returns the active Minecraft version detected from the `--resources` launch path
/// (e.g. `26.2`, `1.21.11`), falling back to `VANILLA_VERSION`.
pub fn runtime_version() -> String {
    let args: Vec<String> = std::env::args().collect();
    for (i, arg) in args.iter().enumerate() {
        let val = if arg == "--resources" && i + 1 < args.len() {
            Some(args[i + 1].as_str())
        } else {
            arg.strip_prefix("--resources=")
        };
        if let Some(path) = val {
            if let Some(name) = std::path::Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
            {
                if !name.is_empty() && name != "resources" {
                    return name.to_string();
                }
            }
        }
    }
    VANILLA_VERSION.to_string()
}