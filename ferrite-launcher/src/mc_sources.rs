use std::collections::{BTreeSet, HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};

pub const PREPARED_SCHEMA: i64 = 7;
pub const PREPARED_OUTPUT_VERSION: i64 = 4;
pub const SOURCE_MARKER_FILE: &str = ".ferrite-source.json";
pub const PREPARE_STAMP_FILE: &str = "ferrite-prepare.json";
pub const BUILT_IN_PACKS: [&str; 2] = [
    "minecraft/resourcepacks/programmer_art.zip",
    "minecraft/resourcepacks/high_contrast.zip",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LauncherKind {
    Mojang,
    Prism,
    Modrinth,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMarker {
    pub launcher: String,
    pub version: String,
    pub metadata_root: String,
    pub assets_root: String,
    pub libraries_root: String,
    pub asset_index_id: String,
    #[serde(default)]
    pub asset_index_sha1: Option<String>,
    #[serde(default)]
    pub client_jar_size: Option<u64>,
    #[serde(default)]
    pub override_root: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EnvRoots {
    pub appdata: Option<PathBuf>,
    pub userprofile: Option<PathBuf>,
    pub localappdata: Option<PathBuf>,
    pub mc_dir_override: Option<String>,
    pub custom_dir: Option<String>,
}

impl EnvRoots {
    pub fn from_env(custom_dir: Option<&str>) -> Self {
        Self {
            appdata: env::var_os("APPDATA").map(PathBuf::from),
            userprofile: env::var_os("USERPROFILE").map(PathBuf::from),
            localappdata: env::var_os("LOCALAPPDATA").map(PathBuf::from),
            mc_dir_override: env::var("FERRITE_MINECRAFT_DIR").ok(),
            custom_dir: custom_dir.map(|s| s.to_string()),
        }
    }

    pub fn active_override(&self) -> Option<(OverrideOrigin, String)> {
        if let Some(raw) = self.mc_dir_override.as_deref() {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some((OverrideOrigin::EnvVar, trimmed.to_string()));
            }
        }
        if let Some(raw) = self.custom_dir.as_deref() {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some((OverrideOrigin::CustomSetting, trimmed.to_string()));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideOrigin {
    EnvVar,
    CustomSetting,
}

#[derive(Debug, Clone)]
struct CandidateRoot {
    label: String,
    path: PathBuf,
    kind: CandidateKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateKind {
    Mojang,
    Prism,
    Modrinth,
    /// Vanilla-subdir probe only (ATLauncher, GDLauncher, FTB, Technic, XMCL, Lunar, Feather, Badlion, LabyMod).
    VanillaProbe,
    /// Technic: valid assets/ probe only unless standard vanilla JAR/JSON exists.
    TechnicProbe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    pub launcher_name: String,
    pub kind: LauncherKind,
    pub metadata_root: PathBuf,
    pub manifest_path: PathBuf,
    pub client_jar: PathBuf,
    pub client_jar_size: Option<u64>,
    pub client_jar_sha1: Option<String>,
    pub libraries_root: PathBuf,
    pub assets_root: PathBuf,
    pub asset_index_id: String,
    pub asset_index_sha1: Option<String>,
    pub combined_from_assets_name: Option<String>,
    pub override_root: Option<String>,
    pub diagnostics: Vec<String>,
}

impl ResolvedSource {
    pub fn display_label(&self) -> String {
        match &self.combined_from_assets_name {
            Some(assets_name) => format!(
                "{} ({}) + assets from {assets_name}",
                self.launcher_name,
                self.metadata_root.display()
            ),
            None => format!(
                "{} ({})",
                self.launcher_name,
                self.metadata_root.display()
            ),
        }
    }

    pub fn to_marker(&self, version: &str) -> SourceMarker {
        SourceMarker {
            launcher: self.launcher_name.clone(),
            version: version.to_string(),
            metadata_root: normalize_path_for_display(&self.metadata_root),
            assets_root: normalize_path_for_display(&self.assets_root),
            libraries_root: normalize_path_for_display(&self.libraries_root),
            asset_index_id: self.asset_index_id.clone(),
            asset_index_sha1: self.asset_index_sha1.clone(),
            client_jar_size: self.client_jar_size,
            override_root: self.override_root.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum CacheState {
    Marked(SourceMarker),
    Unmarked,
}

#[derive(Debug, Clone)]
pub enum DetectionOutcome {
    PreparedCache {
        state: CacheState,
        display: String,
        diagnostics: Vec<String>,
    },
    LocalSource(ResolvedSource),
    Missing {
        error: String,
        checked: Vec<String>,
        diagnostics: Vec<String>,
    },
}

/// RAII temporary file guard that deletes the file on drop even on panic.
#[cfg(test)]
pub struct TempFileGuard {
    path: PathBuf,
}

#[cfg(test)]
impl TempFileGuard {
    pub fn write_new(path: PathBuf, contents: &[u8]) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, contents)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResolveOptions {
    pub refresh: bool,
    /// When true, validate client JAR SHA-1 and required non-client library JARs.
    pub prepare_verify: bool,
    /// Require full `ferrite-prepare --check` completeness when accepting prepared cache.
    pub require_full_cache_check: bool,
}

pub fn normalize_path_for_display(path: &Path) -> String {
    let resolved = if path.exists() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let raw = resolved.to_string_lossy().replace('/', "\\");
    let stripped = strip_verbatim_prefix(&raw);
    trim_trailing_separators(stripped)
}

fn strip_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            rest.to_string()
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    }
}

fn trim_trailing_separators(raw: String) -> String {
    let bytes = raw.as_bytes();
    // Bare drive root like `C:\` or `C:` keeps trailing `\`.
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &raw[2..];
        if rest.is_empty() || rest.bytes().all(|b| b == b'\\') {
            return format!("{}:\\", &raw[..1]);
        }
    }
    let trimmed = raw.trim_end_matches('\\');
    if trimmed.is_empty() {
        raw
    } else {
        trimmed.to_string()
    }
}

pub fn dedup_key(path: &Path) -> String {
    let normalized = normalize_path_for_display(path);
    if cfg!(windows) {
        normalized.to_ascii_lowercase()
    } else {
        normalized
    }
}

/// Validates a single filename stem used as `assets/indexes/<id>.json`.
pub fn validate_asset_index_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("assetIndex.id is empty".into());
    }
    if id.contains('\0') {
        return Err("assetIndex.id contains NUL byte".into());
    }
    if id == "." || id == ".." {
        return Err(format!("unsafe assetIndex.id '{id}'"));
    }
    if id.contains('/') || id.contains('\\') || id.contains(':') {
        return Err(format!("unsafe assetIndex.id '{id}'"));
    }
    if Path::new(id).is_absolute() {
        return Err(format!("unsafe absolute assetIndex.id '{id}'"));
    }
    Ok(())
}

/// Validates a relative artifact path under `libraries/` (allows `/`).
pub fn validate_library_rel_path(rel: &str) -> Result<PathBuf, String> {
    if rel.is_empty() {
        return Err("library path is empty".into());
    }
    if rel.contains('\0') {
        return Err("library path contains NUL byte".into());
    }
    if rel.starts_with('/') || rel.starts_with('\\') || rel.contains('\\') || rel.contains(':') {
        return Err(format!("unsafe library path '{rel}'"));
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(format!("unsafe absolute library path '{rel}'"));
    }
    let mut out = PathBuf::new();
    let mut segments = 0usize;
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                out.push(seg);
                segments += 1;
            }
            _ => return Err(format!("unsafe library path component in '{rel}'")),
        }
    }
    if segments == 0 {
        return Err(format!("empty library path '{rel}'"));
    }
    Ok(out)
}

fn is_valid_sha1_hex(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn file_sha1_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn bytes_sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

/// Validates the prepared cache at `resources/<ver>`.
pub fn check_prepared_cache(
    ver_dir: &Path,
    version: &str,
    require_full: bool,
) -> Result<CacheState, String> {
    let manifest_path = ver_dir.join("ferrite-resources.json");
    if !manifest_path.is_file() {
        return Err("missing ferrite-resources.json".into());
    }
    let raw = fs::read(&manifest_path).map_err(|e| format!("ferrite-resources.json: {e}"))?;
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Err("ferrite-resources.json is empty".into());
    }
    let manifest: Value =
        serde_json::from_slice(&raw).map_err(|e| format!("ferrite-resources.json invalid: {e}"))?;

    if require_full {
        if manifest.get("schema").and_then(Value::as_i64) != Some(PREPARED_SCHEMA) {
            return Err(format!(
                "ferrite-resources.json schema mismatch (expected {PREPARED_SCHEMA})"
            ));
        }
        if manifest.get("minecraft").and_then(Value::as_str) != Some(version) {
            return Err(format!(
                "ferrite-resources.json minecraft version mismatch (expected {version})"
            ));
        }
        // Reject any empty top-level *.json file.
        if let Ok(entries) = fs::read_dir(ver_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("json")
                    && fs::metadata(&p).is_ok_and(|m| m.len() == 0)
                {
                    return Err(format!("{} is empty", entry.file_name().to_string_lossy()));
                }
            }
        }
        let stamp_path = ver_dir.join(PREPARE_STAMP_FILE);
        let stamp_bytes = fs::read(&stamp_path).map_err(|_| format!("missing {PREPARE_STAMP_FILE}"))?;
        let stamp: Value = serde_json::from_slice(&stamp_bytes)
            .map_err(|e| format!("{PREPARE_STAMP_FILE} invalid: {e}"))?;
        if stamp.get("output_version").and_then(Value::as_i64) != Some(PREPARED_OUTPUT_VERSION) {
            return Err(format!(
                "{PREPARE_STAMP_FILE} output_version mismatch (expected {PREPARED_OUTPUT_VERSION})"
            ));
        }
        for pack in BUILT_IN_PACKS {
            if !ver_dir.join("assets").join(pack).is_file() {
                return Err(format!("missing built-in pack {pack}"));
            }
        }
        if lacks_panorama(ver_dir) {
            return Err("missing or invalid title panorama".into());
        }
        if !ver_dir.join("assets/minecraft/font/unifont.zip").is_file() {
            return Err("missing assets/minecraft/font/unifont.zip".into());
        }
        if !ver_dir.join("assets/pack.mcmeta").is_file() {
            return Err("missing assets/pack.mcmeta".into());
        }
        if !ver_dir.join("assets/minecraft/sounds.json").is_file() {
            return Err("missing assets/minecraft/sounds.json".into());
        }
    }

    let marker_path = ver_dir.join(SOURCE_MARKER_FILE);
    match fs::read_to_string(&marker_path) {
        Ok(text) => match serde_json::from_str::<SourceMarker>(&text) {
            Ok(marker) => Ok(CacheState::Marked(marker)),
            Err(_) => Ok(CacheState::Unmarked),
        },
        Err(_) => Ok(CacheState::Unmarked),
    }
}

fn lacks_panorama(resources: &Path) -> bool {
    let background = resources.join("assets/minecraft/textures/gui/title/background");
    let mut expected = None;
    for face in 0..6 {
        let Ok(png) = fs::read(background.join(format!("panorama_{face}.png"))) else {
            return true;
        };
        if png.get(..16) != Some(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") {
            return true;
        }
        let Some(dimensions) = png.get(16..24) else {
            return true;
        };
        let width =
            u32::from_be_bytes([dimensions[0], dimensions[1], dimensions[2], dimensions[3]]);
        let height =
            u32::from_be_bytes([dimensions[4], dimensions[5], dimensions[6], dimensions[7]]);
        if width <= 1 || width != height || expected.is_some_and(|size| size != width) {
            return true;
        }
        expected = Some(width);
    }
    !background.join("panorama_overlay.png").is_file()
}

pub fn write_source_marker(ver_dir: &Path, marker: &SourceMarker) -> Result<()> {
    fs::create_dir_all(ver_dir)?;
    let path = ver_dir.join(SOURCE_MARKER_FILE);
    let tmp = ver_dir.join(format!("{SOURCE_MARKER_FILE}.tmp"));
    let json = serde_json::to_string_pretty(marker)?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn build_candidate_roots(env_roots: &EnvRoots, diagnostics: &mut Vec<String>) -> Vec<CandidateRoot> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut push_root = |label: &str, path: PathBuf, kind: CandidateKind| {
        let key = dedup_key(&path);
        if seen.insert(key) {
            out.push(CandidateRoot {
                label: label.to_string(),
                path,
                kind,
            });
        }
    };

    if let Some(appdata) = &env_roots.appdata {
        let mc = appdata.join(".minecraft");
        push_root("Official Launcher", mc.clone(), CandidateKind::Mojang);
        for extra in probe_launcher_profiles_game_dirs(&mc, diagnostics) {
            push_root("Official Launcher (gameDir)", extra, CandidateKind::Mojang);
        }
        let sk = appdata.join(".sklauncher");
        if sk.join("versions").is_dir() || sk.join("assets").is_dir() {
            push_root("SKlauncher", sk, CandidateKind::Mojang);
        }
        push_root(
            "Legacy/TLauncher",
            appdata.join(".tlauncher").join("legacy").join("Minecraft").join("game"),
            CandidateKind::Mojang,
        );
        push_root("Prism Launcher", appdata.join("PrismLauncher"), CandidateKind::Prism);
        push_root("PolyMC", appdata.join("PolyMC"), CandidateKind::Prism);
        push_root("MultiMC", appdata.join("MultiMC"), CandidateKind::Prism);
        push_root("Modrinth App", appdata.join("ModrinthApp").join("meta"), CandidateKind::Modrinth);
        push_root(
            "Modrinth App (legacy)",
            appdata.join("com.modrinth.theseus").join("meta"),
            CandidateKind::Modrinth,
        );
        push_root("ATLauncher", appdata.join("ATLauncher"), CandidateKind::VanillaProbe);
        push_root("GDLauncher", appdata.join("gdlauncher_next"), CandidateKind::VanillaProbe);
        push_root("GDLauncher Carbon", appdata.join("gdlauncher_carbon"), CandidateKind::VanillaProbe);
        push_root("Technic", appdata.join(".technic"), CandidateKind::TechnicProbe);
        push_root("XMCL", appdata.join("xmcl"), CandidateKind::VanillaProbe);
        push_root("Feather", appdata.join(".feather"), CandidateKind::VanillaProbe);
        push_root("Badlion Client", appdata.join("Badlion Client"), CandidateKind::VanillaProbe);
        push_root("LabyMod", appdata.join(".labymod-neo"), CandidateKind::VanillaProbe);
    }

    if let Some(localappdata) = &env_roots.localappdata {
        push_root("FTB App", localappdata.join(".ftba").join("bin"), CandidateKind::VanillaProbe);
    }

    if let Some(userprofile) = &env_roots.userprofile {
        push_root(
            "CurseForge",
            userprofile.join("curseforge").join("minecraft").join("Install"),
            CandidateKind::Mojang,
        );
        push_root("FTB App", userprofile.join(".ftba").join("bin"), CandidateKind::VanillaProbe);
        push_root("Lunar Client", userprofile.join(".lunarclient"), CandidateKind::VanillaProbe);
    }

    out
}

fn probe_launcher_profiles_game_dirs(mc_dir: &Path, diagnostics: &mut Vec<String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for file_name in [
        "launcher_profiles.json",
        "launcher_profiles_microsoft_store.json",
    ] {
        let path = mc_dir.join(file_name);
        if !path.is_file() {
            continue;
        }
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                diagnostics.push(format!("Could not read {}: {e}", path.display()));
                continue;
            }
        };
        let parsed: Value = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
            Ok(v) => v,
            Err(e) => {
                diagnostics.push(format!("Malformed {}: {e}", path.display()));
                continue;
            }
        };
        let Some(profiles) = parsed.get("profiles").and_then(Value::as_object) else {
            continue;
        };
        for (name, profile) in profiles {
            let Some(gd) = profile.get("gameDir").and_then(Value::as_str) else {
                continue;
            };
            let trimmed = gd.trim();
            if trimmed.is_empty() {
                continue;
            }
            let p = Path::new(trimmed);
            let resolved = if p.is_absolute() {
                p.to_path_buf()
            } else {
                mc_dir.join(p)
            };
            if resolved.join("versions").is_dir() || resolved.join("assets").is_dir() {
                dirs.push(resolved);
            } else {
                diagnostics.push(format!(
                    "Skipping profile '{name}' gameDir (no versions/ or assets/): {}",
                    resolved.display()
                ));
            }
        }
    }
    dirs
}

#[derive(Debug, Default)]
struct PrismDirs {
    assets: PathBuf,
    libraries: PathBuf,
    meta: PathBuf,
}

fn unescape_qt_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                Some('"') => {
                    chars.next();
                    out.push('"');
                }
                _ => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_prism_cfg(root: &Path, diagnostics: &mut Vec<String>) -> PrismDirs {
    let mut dirs = PrismDirs {
        assets: root.join("assets"),
        libraries: root.join("libraries"),
        meta: root.join("meta"),
    };
    for name in ["prismlauncher.cfg", "polymc.cfg", "multimc.cfg"] {
        let cfg_path = root.join(name);
        if !cfg_path.is_file() {
            continue;
        }
        let text = match fs::read_to_string(&cfg_path) {
            Ok(t) => t,
            Err(e) => {
                diagnostics.push(format!("Could not read {}: {e}", cfg_path.display()));
                break;
            }
        };
        for (line_no, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim_end_matches('\r').trim();
            if line.is_empty()
                || line.starts_with('[')
                || line.starts_with('#')
                || line.starts_with(';')
            {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                diagnostics.push(format!(
                    "Malformed line {} in {}: missing '='",
                    line_no + 1,
                    cfg_path.display()
                ));
                continue;
            };
            let key = key.trim();
            let mut val = val.trim();
            if val.len() >= 2
                && ((val.starts_with('"') && val.ends_with('"'))
                    || (val.starts_with('\'') && val.ends_with('\'')))
            {
                val = &val[1..val.len() - 1];
            }
            let val = val.trim();
            if val.is_empty() {
                continue;
            }
            let unescaped = unescape_qt_value(val);
            let p = Path::new(&unescaped);
            let resolved = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            };
            match key {
                "AssetsDir" => dirs.assets = resolved,
                "LibrariesDir" => dirs.libraries = resolved,
                "MetaDir" => dirs.meta = resolved,
                _ => {}
            }
        }
        break;
    }
    dirs
}

#[derive(Debug, Clone)]
struct ClientCandidate {
    launcher_name: String,
    kind: LauncherKind,
    metadata_root: PathBuf,
    manifest_path: PathBuf,
    client_jar: PathBuf,
    client_jar_size: Option<u64>,
    client_jar_sha1: Option<String>,
    libraries_root: PathBuf,
    asset_index_id: String,
    asset_index_sha1: Option<String>,
    asset_index_size: Option<u64>,
    assets_root_hint: PathBuf,
    libraries_ok: bool,
    libraries_error: Option<String>,
}

#[derive(Debug, Clone)]
struct AssetsCandidate {
    launcher_name: String,
    assets_root: PathBuf,
    index_sha1: String,
}

fn check_inherits_from(manifest: &Value) -> Result<(), String> {
    match manifest.get("inheritsFrom") {
        None | Some(Value::Null) => Ok(()),
        Some(_) => Err("version JSON uses inheritsFrom (modded/wrapper profile)".into()),
    }
}

fn maven_name_to_rel_path(name: &str) -> Result<String, String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 || parts.len() > 4 {
        return Err(format!("invalid Maven coordinate '{name}'"));
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let classifier = parts.get(3).copied();
    if group.is_empty() || artifact.is_empty() || version.is_empty() {
        return Err(format!("incomplete Maven coordinate '{name}'"));
    }
    let group_path = group.replace('.', "/");
    let file_name = match classifier {
        Some(cls) if !cls.is_empty() => format!("{artifact}-{version}-{cls}.jar"),
        _ => format!("{artifact}-{version}.jar"),
    };
    let rel = format!("{group_path}/{artifact}/{version}/{file_name}");
    validate_library_rel_path(&rel)?;
    Ok(rel)
}

fn rule_os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn rule_arch_matches(pattern: &str) -> bool {
    let arch = env::consts::ARCH;
    let p = pattern.to_ascii_lowercase();
    if p == "x86_64" || p == "amd64" || p == "x64" {
        arch == "x86_64"
    } else if p == "x86" || p == "i386" || p == "i686" {
        arch == "x86"
    } else if p == "arm64" || p == "aarch64" {
        arch == "aarch64"
    } else {
        arch.eq_ignore_ascii_case(&p)
    }
}

pub fn library_rules_allow(rules: Option<&Vec<Value>>) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    let os_name = rule_os_name();
    for rule in rules {
        let action = match rule.get("action").and_then(Value::as_str) {
            Some("allow") => true,
            Some("disallow") => false,
            _ => continue,
        };
        if let Some(features) = rule.get("features").and_then(Value::as_object) {
            if !features.is_empty() {
                // Unknown features are treated as unmatched.
                continue;
            }
        }
        let mut os_matches = true;
        if let Some(os) = rule.get("os").and_then(Value::as_object) {
            if let Some(name) = os.get("name").and_then(Value::as_str) {
                if name != os_name {
                    os_matches = false;
                }
            }
            if let Some(arch) = os.get("arch").and_then(Value::as_str) {
                if !rule_arch_matches(arch) {
                    os_matches = false;
                }
            }
        }
        if os_matches {
            allowed = action;
        }
    }
    allowed
}

fn check_required_libraries(
    manifest: &Value,
    libraries_root: &Path,
    verify_sha1: bool,
) -> Result<(), String> {
    let Some(libs) = manifest.get("libraries").and_then(Value::as_array) else {
        return Ok(());
    };
    let mut missing = Vec::new();
    for lib in libs {
        let rules = lib.get("rules").and_then(Value::as_array);
        if !library_rules_allow(rules) {
            continue;
        }
        let artifact = lib.get("downloads").and_then(|d| d.get("artifact"));
        let rel_str = if let Some(p) = artifact.and_then(|a| a.get("path")).and_then(Value::as_str) {
            if !p.is_empty() {
                p.to_string()
            } else if let Some(name) = lib.get("name").and_then(Value::as_str) {
                maven_name_to_rel_path(name)?
            } else {
                continue;
            }
        } else if let Some(name) = lib.get("name").and_then(Value::as_str) {
            maven_name_to_rel_path(name)?
        } else {
            continue;
        };
        let rel_path = validate_library_rel_path(&rel_str)?;
        let full = libraries_root.join(&rel_path);
        if !full.is_file() {
            missing.push(rel_str);
            continue;
        }
        if let Some(expected_size) = artifact.and_then(|a| a.get("size")).and_then(Value::as_u64) {
            let actual_size = fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
            if actual_size != expected_size {
                return Err(format!(
                    "library size mismatch for {rel_str}: expected {expected_size}, got {actual_size}"
                ));
            }
        }
        if verify_sha1
            && let Some(expected_sha1) = artifact
                .and_then(|a| a.get("sha1"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            if !is_valid_sha1_hex(expected_sha1) {
                return Err(format!("invalid expected sha1 for library {rel_str}"));
            }
            let actual = file_sha1_hex(&full).map_err(|e| format!("{}: {e}", full.display()))?;
            if !actual.eq_ignore_ascii_case(expected_sha1) {
                return Err(format!(
                    "library sha1 mismatch for {rel_str}: expected {expected_sha1}, got {actual}"
                ));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("missing required libraries: {}", missing.join(", ")))
    }
}

fn verify_client_jar(
    jar_path: &Path,
    expected_size: Option<u64>,
    expected_sha1: Option<&str>,
    verify_sha1: bool,
) -> Result<(), String> {
    let meta = fs::metadata(jar_path)
        .map_err(|e| format!("missing client jar {}: {e}", jar_path.display()))?;
    if !meta.is_file() {
        return Err(format!("client jar is not a file: {}", jar_path.display()));
    }
    if let Some(size) = expected_size
        && meta.len() != size
    {
        return Err(format!(
            "client jar size mismatch ({}): expected {size}, got {}",
            jar_path.display(),
            meta.len()
        ));
    }
    if verify_sha1
        && let Some(sha1) = expected_sha1.filter(|s| !s.is_empty())
    {
        if !is_valid_sha1_hex(sha1) {
            return Err(format!("invalid expected client jar sha1 '{sha1}'"));
        }
        let actual =
            file_sha1_hex(jar_path).map_err(|e| format!("{}: {e}", jar_path.display()))?;
        if !actual.eq_ignore_ascii_case(sha1) {
            return Err(format!(
                "client jar sha1 mismatch ({}): expected {sha1}, got {actual}",
                jar_path.display()
            ));
        }
    }
    Ok(())
}

fn verify_assets_store(
    assets_root: &Path,
    asset_index_id: &str,
    expected_size: Option<u64>,
    expected_sha1: Option<&str>,
) -> Result<String, String> {
    validate_asset_index_id(asset_index_id)?;
    let index_path = assets_root
        .join("indexes")
        .join(format!("{asset_index_id}.json"));
    let meta = fs::metadata(&index_path)
        .map_err(|e| format!("missing asset index {}: {e}", index_path.display()))?;
    if let Some(size) = expected_size
        && meta.len() != size
    {
        return Err(format!(
            "asset index size mismatch ({}): expected {size}, got {}",
            index_path.display(),
            meta.len()
        ));
    }
    let raw = fs::read(&index_path).map_err(|e| format!("{}: {e}", index_path.display()))?;
    let actual_sha1 = bytes_sha1_hex(&raw);
    if let Some(sha1) = expected_sha1.filter(|s| !s.is_empty()) {
        if !is_valid_sha1_hex(sha1) {
            return Err(format!("invalid expected assetIndex sha1 '{sha1}'"));
        }
        if !actual_sha1.eq_ignore_ascii_case(sha1) {
            return Err(format!(
                "asset index sha1 mismatch ({}): expected {sha1}, got {actual_sha1}",
                index_path.display()
            ));
        }
    }
    let text = std::str::from_utf8(&raw)
        .map_err(|e| format!("asset index {} is not valid UTF-8: {e}", index_path.display()))?;
    let parsed: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("malformed asset index {}: {e}", index_path.display()))?;
    let Some(objects) = parsed.get("objects").and_then(Value::as_object) else {
        return Err(format!(
            "asset index {} missing objects map",
            index_path.display()
        ));
    };
    if objects.is_empty() {
        return Err(format!(
            "asset index {} has empty objects map",
            index_path.display()
        ));
    }
    let mut unique_hashes = BTreeSet::new();
    for (name, entry) in objects {
        let Some(hash) = entry.get("hash").and_then(Value::as_str) else {
            return Err(format!("asset object '{name}' missing hash"));
        };
        if !is_valid_sha1_hex(hash) {
            return Err(format!("asset object '{name}' has invalid hash '{hash}'"));
        }
        unique_hashes.insert(hash.to_ascii_lowercase());
    }
    let mut missing_objects = 0usize;
    let mut first_missing = None;
    for lower in unique_hashes {
        let obj_path = assets_root
            .join("objects")
            .join(&lower[..2])
            .join(&lower);
        if !obj_path.is_file() {
            if first_missing.is_none() {
                first_missing = Some(lower);
            }
            missing_objects += 1;
        }
    }
    if missing_objects > 0 {
        return Err(format!(
            "assets store {} missing {missing_objects} object(s) (first: {})",
            assets_root.display(),
            first_missing.unwrap_or_default()
        ));
    }
    Ok(actual_sha1)
}

fn read_mojang_client_candidate(
    label: &str,
    root: &Path,
    version: &str,
    opts: &ResolveOptions,
) -> Result<ClientCandidate, String> {
    let manifest_path = root.join("versions").join(version).join(format!("{version}.json"));
    if !manifest_path.is_file() {
        return Err(format!("missing {}", manifest_path.display()));
    }
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("could not read {}: {e}", manifest_path.display()))?;
    let manifest: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("malformed {}: {e}", manifest_path.display()))?;
    check_inherits_from(&manifest)?;
    if let Some(id) = manifest.get("id").and_then(Value::as_str)
        && id != version
    {
        return Err(format!(
            "version id mismatch in {}: expected {version}, got {id}",
            manifest_path.display()
        ));
    }
    let asset_index = manifest
        .get("assetIndex")
        .ok_or_else(|| format!("missing assetIndex in {}", manifest_path.display()))?;
    let asset_index_id = asset_index
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing assetIndex.id in {}", manifest_path.display()))?
        .to_string();
    validate_asset_index_id(&asset_index_id)?;
    let asset_index_sha1 = asset_index
        .get("sha1")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let asset_index_size = asset_index.get("size").and_then(Value::as_u64);

    let client_dl = manifest.get("downloads").and_then(|d| d.get("client"));
    let client_jar_size = client_dl.and_then(|d| d.get("size")).and_then(Value::as_u64);
    let client_jar_sha1 = client_dl
        .and_then(|d| d.get("sha1"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let client_jar = root.join("versions").join(version).join(format!("{version}.jar"));
    verify_client_jar(
        &client_jar,
        client_jar_size,
        client_jar_sha1.as_deref(),
        opts.prepare_verify,
    )?;

    let libraries_root = root.join("libraries");
    let (libraries_ok, libraries_error) = if opts.prepare_verify {
        match check_required_libraries(&manifest, &libraries_root, true) {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        }
    } else {
        (true, None)
    };

    Ok(ClientCandidate {
        launcher_name: label.to_string(),
        kind: LauncherKind::Mojang,
        metadata_root: root.to_path_buf(),
        manifest_path,
        client_jar,
        client_jar_size,
        client_jar_sha1,
        libraries_root,
        asset_index_id,
        asset_index_sha1,
        asset_index_size,
        assets_root_hint: root.join("assets"),
        libraries_ok,
        libraries_error,
    })
}

fn read_prism_client_candidate(
    label: &str,
    root: &Path,
    version: &str,
    opts: &ResolveOptions,
    diagnostics: &mut Vec<String>,
) -> Result<ClientCandidate, String> {
    let dirs = parse_prism_cfg(root, diagnostics);
    let manifest_path = dirs.meta.join("net.minecraft").join(format!("{version}.json"));
    if !manifest_path.is_file() {
        return Err(format!("missing {}", manifest_path.display()));
    }
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("could not read {}: {e}", manifest_path.display()))?;
    let manifest: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("malformed {}: {e}", manifest_path.display()))?;
    check_inherits_from(&manifest)?;
    if let Some(ver) = manifest.get("version").and_then(Value::as_str)
        && ver != version
    {
        return Err(format!(
            "version mismatch in {}: expected {version}, got {ver}",
            manifest_path.display()
        ));
    }
    let asset_index = manifest
        .get("assetIndex")
        .ok_or_else(|| format!("missing assetIndex in {}", manifest_path.display()))?;
    let asset_index_id = asset_index
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing assetIndex.id in {}", manifest_path.display()))?
        .to_string();
    validate_asset_index_id(&asset_index_id)?;
    let asset_index_sha1 = asset_index
        .get("sha1")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let asset_index_size = asset_index.get("size").and_then(Value::as_u64);

    let main_jar = manifest.get("mainJar");
    let main_artifact = main_jar
        .and_then(|mj| mj.get("downloads"))
        .and_then(|d| d.get("artifact"));
    let client_jar_size = main_artifact.and_then(|a| a.get("size")).and_then(Value::as_u64);
    let client_jar_sha1 = main_artifact
        .and_then(|a| a.get("sha1"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let rel_jar = if let Some(explicit_path) = main_artifact
        .and_then(|a| a.get("path"))
        .and_then(Value::as_str)
    {
        // Present path that fails safety validation MUST reject without fallback.
        validate_library_rel_path(explicit_path)?
    } else if let Some(name) = main_jar.and_then(|mj| mj.get("name")).and_then(Value::as_str) {
        let maven_rel = maven_name_to_rel_path(name)?;
        validate_library_rel_path(&maven_rel)?
    } else {
        let fallback_rel = format!("com/mojang/minecraft/{version}/minecraft-{version}-client.jar");
        validate_library_rel_path(&fallback_rel)?
    };
    let client_jar = dirs.libraries.join(&rel_jar);
    verify_client_jar(
        &client_jar,
        client_jar_size,
        client_jar_sha1.as_deref(),
        opts.prepare_verify,
    )?;

    let (libraries_ok, libraries_error) = if opts.prepare_verify {
        match check_required_libraries(&manifest, &dirs.libraries, true) {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        }
    } else {
        (true, None)
    };

    Ok(ClientCandidate {
        launcher_name: label.to_string(),
        kind: LauncherKind::Prism,
        metadata_root: root.to_path_buf(),
        manifest_path,
        client_jar,
        client_jar_size,
        client_jar_sha1,
        libraries_root: dirs.libraries,
        asset_index_id,
        asset_index_sha1,
        asset_index_size,
        assets_root_hint: dirs.assets,
        libraries_ok,
        libraries_error,
    })
}

fn read_modrinth_client_candidate(
    label: &str,
    root: &Path,
    version: &str,
    opts: &ResolveOptions,
) -> Result<ClientCandidate, String> {
    let mut candidate = read_mojang_client_candidate(label, root, version, opts)?;
    candidate.kind = LauncherKind::Modrinth;
    Ok(candidate)
}

fn try_adapter_on_override(
    root: &Path,
    version: &str,
    opts: &ResolveOptions,
    diagnostics: &mut Vec<String>,
) -> Result<ClientCandidate, Vec<String>> {
    let mut errs = Vec::new();
    match read_mojang_client_candidate("Custom (Mojang)", root, version, opts) {
        Ok(c) => return Ok(c),
        Err(e) => errs.push(format!("Mojang layout: {e}")),
    }
    match read_prism_client_candidate("Custom (Prism/MultiMC/PolyMC)", root, version, opts, diagnostics) {
        Ok(c) => return Ok(c),
        Err(e) => errs.push(format!("Prism layout: {e}")),
    }
    match read_modrinth_client_candidate("Custom (Modrinth)", root, version, opts) {
        Ok(c) => return Ok(c),
        Err(e) => errs.push(format!("Modrinth layout: {e}")),
    }
    Err(errs)
}

pub fn resolve_for_version(
    version: &str,
    resources_dir: &Path,
    env_roots: &EnvRoots,
    opts: &ResolveOptions,
) -> DetectionOutcome {
    let mut diagnostics = Vec::new();
    let active_override = env_roots.active_override();

    // Rule 1: Explicit override (FERRITE_MINECRAFT_DIR > UI custom folder)
    if let Some((origin, override_str)) = active_override {
        let override_path = PathBuf::from(&override_str);
        let override_norm = normalize_path_for_display(&override_path);
        let origin_label = match origin {
            OverrideOrigin::EnvVar => "FERRITE_MINECRAFT_DIR",
            OverrideOrigin::CustomSetting => "Custom folder",
        };
        if !override_path.is_dir() {
            return DetectionOutcome::Missing {
                error: format!(
                    "{origin_label} does not exist or is not a directory: {override_norm}"
                ),
                checked: vec![format!("{origin_label}: {override_norm}")],
                diagnostics,
            };
        }
        let client = match try_adapter_on_override(&override_path, version, opts, &mut diagnostics) {
            Ok(c) => c,
            Err(errs) => {
                return DetectionOutcome::Missing {
                    error: format!(
                        "{origin_label} ({override_norm}) is missing valid Minecraft {version} files: {}. Launch {version} once in that launcher or clear the override.",
                        errs.join("; ")
                    ),
                    checked: vec![format!("{origin_label}: {override_norm}")],
                    diagnostics,
                };
            }
        };
        if opts.prepare_verify && !client.libraries_ok {
            return DetectionOutcome::Missing {
                error: format!(
                    "{origin_label} ({override_norm}) failed library verification for {version}: {}. Launch {version} once in that launcher.",
                    client.libraries_error.unwrap_or_default()
                ),
                checked: vec![format!("{origin_label}: {override_norm}")],
                diagnostics,
            };
        }
        let assets_sha1 = match verify_assets_store(
            &client.assets_root_hint,
            &client.asset_index_id,
            client.asset_index_size,
            client.asset_index_sha1.as_deref(),
        ) {
            Ok(sha) => sha,
            Err(e) => {
                return DetectionOutcome::Missing {
                    error: format!(
                        "{origin_label} ({override_norm}) has incomplete/invalid assets for {version}: {e}. Launch {version} once in that launcher."
                    ),
                    checked: vec![format!("{origin_label}: {override_norm}")],
                    diagnostics,
                };
            }
        };

        let resolved = ResolvedSource {
            launcher_name: client.launcher_name,
            kind: client.kind,
            metadata_root: client.metadata_root,
            manifest_path: client.manifest_path,
            client_jar: client.client_jar,
            client_jar_size: client.client_jar_size,
            client_jar_sha1: client.client_jar_sha1,
            libraries_root: client.libraries_root,
            assets_root: client.assets_root_hint,
            asset_index_id: client.asset_index_id,
            asset_index_sha1: Some(assets_sha1),
            combined_from_assets_name: None,
            override_root: Some(override_norm.clone()),
            diagnostics: diagnostics.clone(),
        };

        // Reuse prepared cache ONLY if not refreshing and source marker matches override.
        if !opts.refresh
            && let Ok(CacheState::Marked(marker)) =
                check_prepared_cache(resources_dir, version, opts.require_full_cache_check)
        {
            let expected = resolved.to_marker(version);
            if marker.version == expected.version
                && marker.override_root == expected.override_root
                && marker.metadata_root == expected.metadata_root
                && marker.assets_root == expected.assets_root
                && marker.asset_index_id == expected.asset_index_id
                && marker.asset_index_sha1 == expected.asset_index_sha1
            {
                return DetectionOutcome::PreparedCache {
                    display: format!("{} ({})", marker.launcher, marker.metadata_root),
                    state: CacheState::Marked(marker),
                    diagnostics,
                };
            }
        }
        return DetectionOutcome::LocalSource(resolved);
    }

    // Rule 2: Prepared local cache (skipped when Refresh is requested)
    if !opts.refresh
        && let Ok(state) = check_prepared_cache(resources_dir, version, opts.require_full_cache_check)
    {
        let display = match &state {
            CacheState::Marked(marker) => format!("{} ({})", marker.launcher, marker.metadata_root),
            CacheState::Unmarked => "Unmarked local cache".to_string(),
        };
        return DetectionOutcome::PreparedCache {
            state,
            display,
            diagnostics,
        };
    }

    // Rule 3: Auto-detect across candidate Windows launcher roots
    let candidates = build_candidate_roots(env_roots, &mut diagnostics);
    let mut checked = Vec::new();
    let mut clients: Vec<ClientCandidate> = Vec::new();
    let mut assets_stores: HashMap<String, Vec<AssetsCandidate>> = HashMap::new();
    let mut failure_reasons = Vec::new();

    for cand in candidates {
        let display = normalize_path_for_display(&cand.path);
        if !cand.path.is_dir() {
            continue;
        }
        checked.push(format!("{}: {display}", cand.label));

        match cand.kind {
            CandidateKind::Mojang | CandidateKind::VanillaProbe => {
                match read_mojang_client_candidate(&cand.label, &cand.path, version, opts) {
                    Ok(c) => {
                        if let Ok(idx_sha) = verify_assets_store(
                            &c.assets_root_hint,
                            &c.asset_index_id,
                            c.asset_index_size,
                            c.asset_index_sha1.as_deref(),
                        ) {
                            assets_stores
                                .entry(c.asset_index_id.clone())
                                .or_default()
                                .push(AssetsCandidate {
                                    launcher_name: cand.label.clone(),
                                    assets_root: c.assets_root_hint.clone(),
                                    index_sha1: idx_sha,
                                });
                            if !opts.prepare_verify || c.libraries_ok {
                                return DetectionOutcome::LocalSource(ResolvedSource {
                                    launcher_name: c.launcher_name,
                                    kind: c.kind,
                                    metadata_root: c.metadata_root,
                                    manifest_path: c.manifest_path,
                                    client_jar: c.client_jar,
                                    client_jar_size: c.client_jar_size,
                                    client_jar_sha1: c.client_jar_sha1,
                                    libraries_root: c.libraries_root,
                                    assets_root: c.assets_root_hint,
                                    asset_index_id: c.asset_index_id,
                                    asset_index_sha1: c.asset_index_sha1,
                                    combined_from_assets_name: None,
                                    override_root: None,
                                    diagnostics,
                                });
                            }
                        } else {
                            failure_reasons.push(format!(
                                "{}: assets incomplete for {version}",
                                cand.label
                            ));
                        }
                        clients.push(c);
                    }
                    Err(e) => {
                        failure_reasons.push(format!("{} ({display}): {e}", cand.label));
                    }
                }
            }
            CandidateKind::Prism => {
                match read_prism_client_candidate(
                    &cand.label,
                    &cand.path,
                    version,
                    opts,
                    &mut diagnostics,
                ) {
                    Ok(c) => {
                        if let Ok(idx_sha) = verify_assets_store(
                            &c.assets_root_hint,
                            &c.asset_index_id,
                            c.asset_index_size,
                            c.asset_index_sha1.as_deref(),
                        ) {
                            assets_stores
                                .entry(c.asset_index_id.clone())
                                .or_default()
                                .push(AssetsCandidate {
                                    launcher_name: cand.label.clone(),
                                    assets_root: c.assets_root_hint.clone(),
                                    index_sha1: idx_sha,
                                });
                            if !opts.prepare_verify || c.libraries_ok {
                                return DetectionOutcome::LocalSource(ResolvedSource {
                                    launcher_name: c.launcher_name,
                                    kind: c.kind,
                                    metadata_root: c.metadata_root,
                                    manifest_path: c.manifest_path,
                                    client_jar: c.client_jar,
                                    client_jar_size: c.client_jar_size,
                                    client_jar_sha1: c.client_jar_sha1,
                                    libraries_root: c.libraries_root,
                                    assets_root: c.assets_root_hint,
                                    asset_index_id: c.asset_index_id,
                                    asset_index_sha1: c.asset_index_sha1,
                                    combined_from_assets_name: None,
                                    override_root: None,
                                    diagnostics,
                                });
                            }
                        } else {
                            failure_reasons.push(format!(
                                "{}: assets incomplete for {version}",
                                cand.label
                            ));
                        }
                        clients.push(c);
                    }
                    Err(e) => {
                        failure_reasons.push(format!("{} ({display}): {e}", cand.label));
                    }
                }
            }
            CandidateKind::Modrinth => {
                match read_modrinth_client_candidate(&cand.label, &cand.path, version, opts) {
                    Ok(c) => {
                        if let Ok(idx_sha) = verify_assets_store(
                            &c.assets_root_hint,
                            &c.asset_index_id,
                            c.asset_index_size,
                            c.asset_index_sha1.as_deref(),
                        ) {
                            assets_stores
                                .entry(c.asset_index_id.clone())
                                .or_default()
                                .push(AssetsCandidate {
                                    launcher_name: cand.label.clone(),
                                    assets_root: c.assets_root_hint.clone(),
                                    index_sha1: idx_sha,
                                });
                            if !opts.prepare_verify || c.libraries_ok {
                                return DetectionOutcome::LocalSource(ResolvedSource {
                                    launcher_name: c.launcher_name,
                                    kind: c.kind,
                                    metadata_root: c.metadata_root,
                                    manifest_path: c.manifest_path,
                                    client_jar: c.client_jar,
                                    client_jar_size: c.client_jar_size,
                                    client_jar_sha1: c.client_jar_sha1,
                                    libraries_root: c.libraries_root,
                                    assets_root: c.assets_root_hint,
                                    asset_index_id: c.asset_index_id,
                                    asset_index_sha1: c.asset_index_sha1,
                                    combined_from_assets_name: None,
                                    override_root: None,
                                    diagnostics,
                                });
                            }
                        } else {
                            failure_reasons.push(format!(
                                "{}: assets incomplete for {version}",
                                cand.label
                            ));
                        }
                        clients.push(c);
                    }
                    Err(e) => {
                        failure_reasons.push(format!("{} ({display}): {e}", cand.label));
                    }
                }
            }
            CandidateKind::TechnicProbe => {
                if let Ok(c) = read_mojang_client_candidate(&cand.label, &cand.path, version, opts)
                {
                    if let Ok(idx_sha) = verify_assets_store(
                        &c.assets_root_hint,
                        &c.asset_index_id,
                        c.asset_index_size,
                        c.asset_index_sha1.as_deref(),
                    ) {
                        assets_stores
                            .entry(c.asset_index_id.clone())
                            .or_default()
                            .push(AssetsCandidate {
                                launcher_name: cand.label.clone(),
                                assets_root: c.assets_root_hint.clone(),
                                index_sha1: idx_sha,
                            });
                        if !opts.prepare_verify || c.libraries_ok {
                            return DetectionOutcome::LocalSource(ResolvedSource {
                                launcher_name: c.launcher_name,
                                kind: c.kind,
                                metadata_root: c.metadata_root,
                                manifest_path: c.manifest_path,
                                client_jar: c.client_jar,
                                client_jar_size: c.client_jar_size,
                                client_jar_sha1: c.client_jar_sha1,
                                libraries_root: c.libraries_root,
                                assets_root: c.assets_root_hint,
                                asset_index_id: c.asset_index_id,
                                asset_index_sha1: c.asset_index_sha1,
                                combined_from_assets_name: None,
                                override_root: None,
                                diagnostics,
                            });
                        }
                    }
                    clients.push(c);
                } else {
                    let assets_dir = cand.path.join("assets");
                    if assets_dir.join("indexes").is_dir() && assets_dir.join("objects").is_dir() {
                        if let Ok(entries) = fs::read_dir(assets_dir.join("indexes")) {
                            for entry in entries.flatten() {
                                let p = entry.path();
                                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                                    continue;
                                }
                                let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                                    continue;
                                };
                                if validate_asset_index_id(stem).is_err() {
                                    continue;
                                }
                                if let Ok(sha) = verify_assets_store(&assets_dir, stem, None, None) {
                                    assets_stores
                                        .entry(stem.to_string())
                                        .or_default()
                                        .push(AssetsCandidate {
                                            launcher_name: cand.label.clone(),
                                            assets_root: assets_dir.clone(),
                                            index_sha1: sha,
                                        });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Second pass: valid cross-root combine when no single root was complete.
    // Also record any assets/ folders from candidates that had a valid client candidate matched above.
    for client in &clients {
        if opts.prepare_verify && !client.libraries_ok {
            failure_reasons.push(format!(
                "{}: {}",
                client.launcher_name,
                client.libraries_error.as_deref().unwrap_or("missing libraries")
            ));
            continue;
        }
        // Check already-verified assets stores first
        if let Some(pool) = assets_stores.get(&client.asset_index_id) {
            for asset in pool {
                if let Some(expected_sha) = client.asset_index_sha1.as_deref()
                    && !asset.index_sha1.eq_ignore_ascii_case(expected_sha)
                {
                    continue;
                }
                return DetectionOutcome::LocalSource(ResolvedSource {
                    launcher_name: client.launcher_name.clone(),
                    kind: client.kind,
                    metadata_root: client.metadata_root.clone(),
                    manifest_path: client.manifest_path.clone(),
                    client_jar: client.client_jar.clone(),
                    client_jar_size: client.client_jar_size,
                    client_jar_sha1: client.client_jar_sha1.clone(),
                    libraries_root: client.libraries_root.clone(),
                    assets_root: asset.assets_root.clone(),
                    asset_index_id: client.asset_index_id.clone(),
                    asset_index_sha1: Some(asset.index_sha1.clone()),
                    combined_from_assets_name: Some(asset.launcher_name.clone()),
                    override_root: None,
                    diagnostics,
                });
            }
        }
        // Also check other existing candidate roots' assets/ directly against this client's index metadata.
        for other in build_candidate_roots(env_roots, &mut Vec::new()) {
            let assets_dir = if other.kind == CandidateKind::Prism {
                parse_prism_cfg(&other.path, &mut Vec::new()).assets
            } else {
                other.path.join("assets")
            };
            if !assets_dir.is_dir() {
                continue;
            }
            if let Ok(idx_sha) = verify_assets_store(
                &assets_dir,
                &client.asset_index_id,
                client.asset_index_size,
                client.asset_index_sha1.as_deref(),
            ) {
                return DetectionOutcome::LocalSource(ResolvedSource {
                    launcher_name: client.launcher_name.clone(),
                    kind: client.kind,
                    metadata_root: client.metadata_root.clone(),
                    manifest_path: client.manifest_path.clone(),
                    client_jar: client.client_jar.clone(),
                    client_jar_size: client.client_jar_size,
                    client_jar_sha1: client.client_jar_sha1.clone(),
                    libraries_root: client.libraries_root.clone(),
                    assets_root: assets_dir,
                    asset_index_id: client.asset_index_id.clone(),
                    asset_index_sha1: Some(idx_sha),
                    combined_from_assets_name: Some(other.label),
                    override_root: None,
                    diagnostics,
                });
            }
        }
    }

    let checked_summary = if checked.is_empty() {
        "no launcher folders found on disk".to_string()
    } else {
        checked.join("; ")
    };
    let details = if failure_reasons.is_empty() {
        String::new()
    } else {
        format!(" Details: {}.", failure_reasons.into_iter().take(4).collect::<Vec<_>>().join(" | "))
    };
    DetectionOutcome::Missing {
        error: format!(
            "Could not find complete local Minecraft {version} files. Checked: {checked_summary}.{details} Launch {version} once in your launcher, or pick a custom folder in Settings."
        ),
        checked,
        diagnostics,
    }
}

pub fn find_ferrite_prepare_exe_in(
    exe_dir: Option<&Path>,
    appdata: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "ferrite-prepare.exe"
    } else {
        "ferrite-prepare"
    };
    if let Some(dir) = exe_dir {
        let sibling = dir.join(exe_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    if let Some(appdata_dir) = appdata {
        let managed = appdata_dir.join(".ferrite").join(exe_name);
        if managed.is_file() {
            return Some(managed);
        }
    }
    if let Some(pv) = path_var {
        for dir in env::split_paths(pv) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn find_ferrite_prepare_exe() -> Option<PathBuf> {
    let current = env::current_exe().ok();
    let exe_dir = current.as_deref().and_then(Path::parent);
    let appdata = env::var_os("APPDATA").map(PathBuf::from);
    let path_var = env::var_os("PATH");
    find_ferrite_prepare_exe_in(exe_dir, appdata.as_deref(), path_var.as_deref())
}

fn find_research_lock_root(prepare_exe: &Path) -> Option<PathBuf> {
    if let Some(dir) = prepare_exe.parent()
        && dir.join("research-lock.json").is_file()
    {
        return Some(dir.to_path_buf());
    }
    if let Ok(current) = env::current_exe()
        && let Some(dir) = current.parent()
    {
        for ancestor in dir.ancestors().take(4) {
            if ancestor.join("research-lock.json").is_file() {
                return Some(ancestor.to_path_buf());
            }
        }
    }
    None
}

pub fn run_local_prepare(
    version: &str,
    source: &ResolvedSource,
    resources_dir: &Path,
    server_jar_env: Option<&str>,
) -> Result<()> {
    let prepare_exe = find_ferrite_prepare_exe().ok_or_else(|| {
        anyhow::anyhow!(
            "ferrite-prepare.exe not found beside FerriteLauncher.exe or in PATH. \
Build/place ferrite-prepare.exe alongside FerriteLauncher.exe, or provide an already-prepared resources folder at {}.",
            resources_dir.display()
        )
    })?;
    if source.kind != LauncherKind::Prism
        && server_jar_env.map(str::trim).unwrap_or("").is_empty()
    {
        bail!(
            "Minecraft {version} from {} requires a local server.jar (automatic Mojang downloads are disabled). \
Set FERRITE_SERVER_JAR to your downloaded {version} server jar, or use a Prism/MultiMC/PolyMC install.",
            source.launcher_name
        );
    }

    let mut cmd = Command::new(&prepare_exe);
    cmd.arg("--prepare")
        .arg("--mc-version")
        .arg(version)
        .arg("--output")
        .arg(resources_dir)
        .arg("--progress")
        .arg("json");
    if let Some(lock_root) = find_research_lock_root(&prepare_exe) {
        cmd.arg("--root").arg(lock_root);
    }
    match source.kind {
        LauncherKind::Prism => {
            cmd.arg("--prism-dir").arg(&source.metadata_root);
        }
        LauncherKind::Mojang | LauncherKind::Modrinth => {
            cmd.env("FERRITE_MINECRAFT_DIR", &source.metadata_root);
            cmd.arg("--minecraft-dir").arg(&source.metadata_root);
        }
    }
    if source.combined_from_assets_name.is_some() {
        cmd.arg("--assets-dir").arg(&source.assets_root);
    }
    if let Some(sj) = server_jar_env.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.env("FERRITE_SERVER_JAR", sj);
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .output()
        .with_context(|| format!("running {}", prepare_exe.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        bail!(
            "ferrite-prepare failed ({}): {} {}",
            output.status,
            stderr.trim(),
            stdout.trim()
        );
    }
    write_source_marker(resources_dir, &source.to_marker(version))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!(
                "ferrite-mc-sources-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_bytes(path: &Path, bytes: &[u8]) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn write_asset_store(assets_root: &Path, index_id: &str, obj_bytes: &[u8]) -> (String, u64) {
        let obj_hash = bytes_sha1_hex(obj_bytes);
        let obj_path = assets_root
            .join("objects")
            .join(&obj_hash[..2])
            .join(&obj_hash);
        write_bytes(&obj_path, obj_bytes);
        let index_json = format!(
            r#"{{"objects":{{"minecraft/lang/en_us.json":{{"hash":"{}","size":{}}}}}}}"#,
            obj_hash,
            obj_bytes.len()
        );
        let idx_bytes = index_json.as_bytes();
        write_bytes(
            &assets_root.join("indexes").join(format!("{index_id}.json")),
            idx_bytes,
        );
        (bytes_sha1_hex(idx_bytes), idx_bytes.len() as u64)
    }

    fn write_mojang_install(
        root: &Path,
        version: &str,
        index_id: &str,
        include_assets: bool,
        extra_libs: &str,
    ) -> (String, String, u64) {
        let client_bytes = format!("client-{version}").into_bytes();
        let client_sha1 = bytes_sha1_hex(&client_bytes);
        let client_size = client_bytes.len() as u64;
        write_bytes(
            &root.join("versions").join(version).join(format!("{version}.jar")),
            &client_bytes,
        );
        let (idx_sha1, idx_size) = if include_assets {
            write_asset_store(&root.join("assets"), index_id, b"hello-asset")
        } else {
            (bytes_sha1_hex(b"missing"), 0)
        };
        let manifest = format!(
            r#"{{
                "id": "{version}",
                "assetIndex": {{"id": "{index_id}", "sha1": "{idx_sha1}", "size": {idx_size}}},
                "downloads": {{"client": {{"sha1": "{client_sha1}", "size": {client_size}}}}},
                "libraries": [{extra_libs}]
            }}"#
        );
        write_bytes(
            &root.join("versions").join(version).join(format!("{version}.json")),
            manifest.as_bytes(),
        );
        (client_sha1, idx_sha1, idx_size)
    }

    fn write_prism_install(root: &Path, version: &str, index_id: &str, explicit_main_jar: Option<&str>) {
        let client_bytes = format!("prism-client-{version}").into_bytes();
        let client_sha1 = bytes_sha1_hex(&client_bytes);
        let client_size = client_bytes.len() as u64;
        let jar_rel = explicit_main_jar
            .unwrap_or(&format!("com/mojang/minecraft/{version}/minecraft-{version}-client.jar"))
            .to_string();
        write_bytes(&root.join("libraries").join(&jar_rel), &client_bytes);
        let (idx_sha1, idx_size) = write_asset_store(&root.join("assets"), index_id, b"prism-asset");
        let main_jar_json = match explicit_main_jar {
            Some(p) => format!(
                r#"{{"name":"com.mojang:minecraft:{version}:client","downloads":{{"artifact":{{"path":"{p}","sha1":"{client_sha1}","size":{client_size}}}}}}}"#
            ),
            None => format!(
                r#"{{"name":"com.mojang:minecraft:{version}:client","downloads":{{"artifact":{{"sha1":"{client_sha1}","size":{client_size}}}}}}}"#
            ),
        };
        let manifest = format!(
            r#"{{
                "version": "{version}",
                "assetIndex": {{"id": "{index_id}", "sha1": "{idx_sha1}", "size": {idx_size}}},
                "mainJar": {main_jar_json},
                "libraries": []
            }}"#
        );
        write_bytes(
            &root.join("meta/net.minecraft").join(format!("{version}.json")),
            manifest.as_bytes(),
        );
    }

    fn write_complete_cache(dir: &Path, version: &str, marker: Option<&SourceMarker>) {
        write_bytes(
            &dir.join("ferrite-resources.json"),
            format!(r#"{{"schema":{PREPARED_SCHEMA},"minecraft":"{version}"}}"#).as_bytes(),
        );
        write_bytes(
            &dir.join(PREPARE_STAMP_FILE),
            format!(r#"{{"output_version":{PREPARED_OUTPUT_VERSION}}}"#).as_bytes(),
        );
        for pack in BUILT_IN_PACKS {
            write_bytes(&dir.join("assets").join(pack), b"PKpack");
        }
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(2u32.to_be_bytes());
        png.extend(2u32.to_be_bytes());
        for face in 0..6 {
            write_bytes(
                &dir.join(format!("assets/minecraft/textures/gui/title/background/panorama_{face}.png")),
                &png,
            );
        }
        write_bytes(
            &dir.join("assets/minecraft/textures/gui/title/background/panorama_overlay.png"),
            b"overlay",
        );
        write_bytes(&dir.join("assets/minecraft/font/unifont.zip"), b"PKfont");
        write_bytes(&dir.join("assets/pack.mcmeta"), b"{}");
        write_bytes(&dir.join("assets/minecraft/sounds.json"), b"{}");
        if let Some(m) = marker {
            write_source_marker(dir, m).unwrap();
        }
    }

    fn empty_env(appdata: Option<PathBuf>) -> EnvRoots {
        EnvRoots {
            appdata,
            userprofile: None,
            localappdata: None,
            mc_dir_override: None,
            custom_dir: None,
        }
    }

    #[test]
    fn resolves_mojang_and_custom_gamedir_across_versions() {
        for ver in ["26.2", "26.3", "26.4"] {
            let tmp = TempDir::new(&format!("mojang-{ver}"));
            let appdata = tmp.path().join("appdata");
            let mc = appdata.join(".minecraft");
            let extra = tmp.path().join("alt_gamedir");
            write_mojang_install(&extra, ver, "34", true, "");
            write_bytes(
                &mc.join("launcher_profiles.json"),
                format!(r#"{{"profiles":{{"alt":{{"gameDir":"{}"}}}}}}"#, extra.display().to_string().replace('\\', "\\\\")).as_bytes(),
            );
            let out = resolve_for_version(ver, &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions { prepare_verify: true, ..Default::default() });
            match out {
                DetectionOutcome::LocalSource(s) => {
                    assert_eq!(s.kind, LauncherKind::Mojang);
                    assert_eq!(dedup_key(&s.metadata_root), dedup_key(&extra));
                }
                other => panic!("expected LocalSource for {ver}, got {other:?}"),
            }
        }
    }

    #[test]
    fn resolves_prism_cfg_overrides_and_fallbacks() {
        let tmp = TempDir::new("prism-cfg");
        let appdata = tmp.path().join("appdata");
        let prism = appdata.join("PrismLauncher");
        let rel_assets = prism.join("custom_assets");
        let abs_libs = tmp.path().join("shared_libs");
        let cfg = format!(
            "[General]\r\n# comment\r\n; another\r\nAssetsDir=\"custom_assets\"\r\nLibrariesDir=\"{}\"\r\nEmptyKey=\r\nFoo=a=b\r\n",
            abs_libs.display().to_string().replace('\\', "\\\\")
        );
        write_bytes(&prism.join("prismlauncher.cfg"), cfg.as_bytes());
        // Absent MetaDir falls back to <root>/meta; absent artifact.path falls back to Maven name.
        let jar_bytes = b"prism-jar-26.3";
        let jar_sha = bytes_sha1_hex(jar_bytes);
        write_bytes(&abs_libs.join("com/mojang/minecraft/26.3/minecraft-26.3-client.jar"), jar_bytes);
        let (idx_sha, idx_size) = write_asset_store(&rel_assets, "34", b"obj");
        let manifest = format!(
            r#"{{"version":"26.3","assetIndex":{{"id":"34","sha1":"{idx_sha}","size":{idx_size}}},"mainJar":{{"name":"com.mojang:minecraft:26.3:client","downloads":{{"artifact":{{"sha1":"{jar_sha}","size":{}}}}}}},"libraries":[]}}"#,
            jar_bytes.len()
        );
        write_bytes(&prism.join("meta/net.minecraft/26.3.json"), manifest.as_bytes());

        let out = resolve_for_version("26.3", &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions { prepare_verify: true, ..Default::default() });
        match out {
            DetectionOutcome::LocalSource(s) => {
                assert_eq!(s.kind, LauncherKind::Prism);
                assert_eq!(dedup_key(&s.assets_root), dedup_key(&rel_assets));
                assert_eq!(dedup_key(&s.libraries_root), dedup_key(&abs_libs));
            }
            other => panic!("expected Prism LocalSource, got {other:?}"),
        }
    }

    #[test]
    fn resolves_modrinth_layout() {
        let tmp = TempDir::new("modrinth");
        let appdata = tmp.path().join("appdata");
        let meta = appdata.join("ModrinthApp/meta");
        write_mojang_install(&meta, "26.4", "34", true, "");
        let out = resolve_for_version("26.4", &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions { prepare_verify: true, ..Default::default() });
        match out {
            DetectionOutcome::LocalSource(s) => assert_eq!(s.kind, LauncherKind::Modrinth),
            other => panic!("expected Modrinth LocalSource, got {other:?}"),
        }
    }

    #[test]
    fn path_dedup_normalization_rules() {
        assert_eq!(trim_trailing_separators(r"C:\".into()), r"C:\");
        assert_eq!(trim_trailing_separators(r"C:\\\".into()), r"C:\");
        assert_eq!(trim_trailing_separators(r"C:\Games\MC\\\".into()), r"C:\Games\MC");
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\Games\MC"), r"C:\Games\MC");
        assert_eq!(strip_verbatim_prefix(r"\\?\UNC\server\share\mc"), r"\\server\share\mc");
        let a = Path::new(r"C:/NonExistent/TestDir/");
        let b = Path::new(r"c:\nonexistent\testdir");
        if cfg!(windows) {
            assert_eq!(dedup_key(a), dedup_key(b));
        }
        assert!(normalize_path_for_display(a).contains("TestDir"));
    }

    #[test]
    fn rejects_inherits_from_and_version_mismatch_allows_null() {
        assert!(check_inherits_from(&serde_json::json!({})).is_ok());
        assert!(check_inherits_from(&serde_json::json!({"inheritsFrom": null})).is_ok());
        assert!(check_inherits_from(&serde_json::json!({"inheritsFrom": "26.3"})).is_err());

        let tmp = TempDir::new("mismatch");
        let appdata = tmp.path().join("appdata");
        let mc = appdata.join(".minecraft");
        write_bytes(
            &mc.join("versions/26.3/26.3.json"),
            br#"{"id":"26.2","assetIndex":{"id":"34"}}"#,
        );
        let out = resolve_for_version("26.3", &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions::default());
        assert!(matches!(out, DetectionOutcome::Missing { .. }));
    }

    #[test]
    fn path_safety_validators_and_unsafe_main_jar_rejected() {
        for bad in ["", ".", "..", "a/b", r"a\b", "C:x", "a\0b"] {
            assert!(validate_asset_index_id(bad).is_err(), "should reject {bad:?}");
        }
        assert!(validate_asset_index_id("34").is_ok());

        for bad in ["", "/abs", r"\abs", "a\\b", "C:/x", "../x", "a/../b", "./b", "a\0b"] {
            assert!(validate_library_rel_path(bad).is_err(), "should reject {bad:?}");
        }
        assert!(validate_library_rel_path("com/mojang/minecraft/26.3/client.jar").is_ok());

        // Unsafe explicit mainJar.downloads.artifact.path MUST NOT fall back.
        let tmp = TempDir::new("unsafe-prism");
        let appdata = tmp.path().join("appdata");
        let prism = appdata.join("PrismLauncher");
        write_prism_install(&prism, "26.3", "34", None);
        // Overwrite with unsafe explicit path even though Maven jar exists on disk.
        let (idx_sha, idx_size) = write_asset_store(&prism.join("assets"), "34", b"ok");
        let bad_manifest = format!(
            r#"{{"version":"26.3","assetIndex":{{"id":"34","sha1":"{idx_sha}","size":{idx_size}}},"mainJar":{{"name":"com.mojang:minecraft:26.3:client","downloads":{{"artifact":{{"path":"../evil.jar"}}}}}},"libraries":[]}}"#
        );
        write_bytes(&prism.join("meta/net.minecraft/26.3.json"), bad_manifest.as_bytes());
        let out = resolve_for_version("26.3", &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions::default());
        assert!(matches!(out, DetectionOutcome::Missing { .. }));
    }

    #[test]
    fn rejects_wrong_client_size_and_sha1() {
        let tmp = TempDir::new("bad-jar");
        let jar = tmp.path().join("client.jar");
        write_bytes(&jar, b"actual-bytes");
        let wrong_sha = "0000000000000000000000000000000000000000";
        assert!(verify_client_jar(&jar, Some(999), None, true).is_err());
        assert!(verify_client_jar(&jar, Some(12), Some(wrong_sha), true).is_err());
        assert!(verify_client_jar(&jar, Some(12), Some(&bytes_sha1_hex(b"actual-bytes")), true).is_ok());
    }

    #[test]
    fn single_complete_root_preferred_and_cross_root_combine_validated() {
        let tmp = TempDir::new("combine");
        let appdata = tmp.path().join("appdata");
        let mc = appdata.join(".minecraft");
        let prism = appdata.join("PrismLauncher");
        // Partial .minecraft (no assets) + complete Prism -> Prism wins directly.
        write_mojang_install(&mc, "26.3", "34", false, "");
        write_prism_install(&prism, "26.3", "34", None);
        let out = resolve_for_version("26.3", &tmp.path().join("cache"), &empty_env(Some(appdata.clone())), &ResolveOptions::default());
        match out {
            DetectionOutcome::LocalSource(s) => {
                assert_eq!(s.kind, LauncherKind::Prism);
                assert!(s.combined_from_assets_name.is_none());
            }
            other => panic!("expected complete Prism root, got {other:?}"),
        }

        // Cross-root combine: .minecraft client + Technic matching assets.
        let tmp2 = TempDir::new("combine-ok");
        let appdata2 = tmp2.path().join("appdata");
        let mc2 = appdata2.join(".minecraft");
        let technic = appdata2.join(".technic");
        let (t_sha, t_size) = write_asset_store(&technic.join("assets"), "34", b"hello-asset");
        let client_bytes = b"client-26.2";
        let client_sha = bytes_sha1_hex(client_bytes);
        write_bytes(&mc2.join("versions/26.2/26.2.jar"), client_bytes);
        let mf_path = mc2.join("versions/26.2/26.2.json");
        let mf_json = format!(
            r#"{{"id":"26.2","assetIndex":{{"id":"34","sha1":"{t_sha}","size":{t_size}}},"downloads":{{"client":{{"sha1":"{client_sha}","size":{}}}}},"libraries":[]}}"#,
            client_bytes.len()
        );
        write_bytes(&mf_path, mf_json.as_bytes());
        let out2 = resolve_for_version("26.2", &tmp2.path().join("cache"), &empty_env(Some(appdata2)), &ResolveOptions::default());
        match out2 {
            DetectionOutcome::LocalSource(s) => {
                assert_eq!(s.kind, LauncherKind::Mojang);
                assert_eq!(s.combined_from_assets_name.as_deref(), Some("Technic"));
            }
            other => panic!("expected combined source, got {other:?}"),
        }

        // Cross-root combine rejected on mismatched assetIndex.id / sha1 / size.
        let tmp3 = TempDir::new("combine-mismatch");
        let appdata3 = tmp3.path().join("appdata");
        let mc3 = appdata3.join(".minecraft");
        let technic3 = appdata3.join(".technic");
        let (_bad_sha, _bad_size) = write_asset_store(&technic3.join("assets"), "99", b"wrong-index");
        write_mojang_install(&mc3, "26.2", "34", false, "");
        assert!(matches!(
            resolve_for_version("26.2", &tmp3.path().join("cache"), &empty_env(Some(appdata3)), &ResolveOptions::default()),
            DetectionOutcome::Missing { .. }
        ));
    }

    #[test]
    fn rejects_incomplete_assets_and_bad_hashes() {
        let tmp = TempDir::new("bad-assets");
        let assets = tmp.path().join("assets");
        write_bytes(&assets.join("indexes/34.json"), br#"{"objects":{}}"#);
        assert!(verify_assets_store(&assets, "34", None, None).is_err());

        write_bytes(&assets.join("indexes/34.json"), br#"{"objects":{"a":{"hash":"zzzz"}}}"#);
        assert!(verify_assets_store(&assets, "34", None, None).is_err());

        let valid_hash = bytes_sha1_hex(b"missing-object");
        write_bytes(&assets.join("indexes/34.json"), format!(r#"{{"objects":{{"a":{{"hash":"{valid_hash}"}}}}}}"#).as_bytes());
        assert!(verify_assets_store(&assets, "34", None, None).is_err());

        // Size mismatch rejected before reading.
        assert!(verify_assets_store(&assets, "34", Some(99999), None).is_err());
    }

    #[test]
    fn library_rules_and_missing_library_check() {
        let osx_rule = vec![serde_json::json!({"action": "allow", "os": {"name": "osx"}})];
        assert_eq!(library_rules_allow(Some(&osx_rule)), cfg!(target_os = "macos"));
        let feat_rule = vec![serde_json::json!({"action": "allow", "features": {"is_demo_user": true}})];
        assert!(!library_rules_allow(Some(&feat_rule)));

        let tmp = TempDir::new("libs");
        let manifest = serde_json::json!({
            "libraries": [{"name": "com.example:lib:1.0"}]
        });
        assert!(check_required_libraries(&manifest, tmp.path(), true).is_err());
        write_bytes(&tmp.path().join("com/example/lib/1.0/lib-1.0.jar"), b"jar");
        assert!(check_required_libraries(&manifest, tmp.path(), true).is_ok());
    }

    #[test]
    fn malformed_optional_configs_logged_without_panic() {
        let tmp = TempDir::new("malformed");
        let appdata = tmp.path().join("appdata");
        write_bytes(&appdata.join(".minecraft/launcher_profiles.json"), b"{bad json");
        write_bytes(&appdata.join("PrismLauncher/prismlauncher.cfg"), b"no_equals_here\n");
        let out = resolve_for_version("26.3", &tmp.path().join("cache"), &empty_env(Some(appdata)), &ResolveOptions::default());
        match out {
            DetectionOutcome::Missing { diagnostics, checked, .. } => {
                assert!(!checked.is_empty());
                assert!(diagnostics.iter().any(|d| d.contains("Malformed")));
            }
            other => panic!("expected Missing with diagnostics, got {other:?}"),
        }
    }

    #[test]
    fn override_precedence_unmarked_cache_and_refresh() {
        let tmp = TempDir::new("override");
        let cache = tmp.path().join("resources/26.3");
        write_complete_cache(&cache, "26.3", None);

        // No override, no refresh -> unmarked local cache reused.
        let out = resolve_for_version("26.3", &cache, &empty_env(None), &ResolveOptions { require_full_cache_check: true, ..Default::default() });
        match out {
            DetectionOutcome::PreparedCache { state: CacheState::Unmarked, display, .. } => {
                assert_eq!(display, "Unmarked local cache");
            }
            other => panic!("expected Unmarked cache, got {other:?}"),
        }

        // Empty/whitespace override treated as unset.
        let ws_env = EnvRoots {
            appdata: None,
            userprofile: None,
            localappdata: None,
            mc_dir_override: Some("   ".into()),
            custom_dir: Some("".into()),
        };
        assert!(matches!(
            resolve_for_version("26.3", &cache, &ws_env, &ResolveOptions { require_full_cache_check: true, ..Default::default() }),
            DetectionOutcome::PreparedCache { .. }
        ));

        // FERRITE_MINECRAFT_DIR overrides UI custom folder and fails loudly if incomplete.
        let portable = tmp.path().join("portable_prism");
        write_prism_install(&portable, "26.3", "34", None);
        let bad_env = tmp.path().join("bad_env");
        fs::create_dir_all(&bad_env).unwrap();
        let env_wins = EnvRoots {
            appdata: None,
            userprofile: None,
            localappdata: None,
            mc_dir_override: Some(bad_env.display().to_string()),
            custom_dir: Some(portable.display().to_string()),
        };
        assert!(matches!(
            resolve_for_version("26.3", &cache, &env_wins, &ResolveOptions::default()),
            DetectionOutcome::Missing { .. }
        ));

        // Clearing env override lets portable Prism custom override resolve & bypass unmarked cache.
        let custom_env = EnvRoots {
            appdata: None,
            userprofile: None,
            localappdata: None,
            mc_dir_override: None,
            custom_dir: Some(portable.display().to_string()),
        };
        assert!(matches!(
            resolve_for_version("26.3", &cache, &custom_env, &ResolveOptions::default()),
            DetectionOutcome::LocalSource(_)
        ));

        // Refresh bypasses unmarked cache even without override.
        assert!(matches!(
            resolve_for_version("26.3", &cache, &empty_env(None), &ResolveOptions { refresh: true, ..Default::default() }),
            DetectionOutcome::Missing { .. }
        ));
    }

    #[test]
    fn find_ferrite_prepare_exe_priority_order() {
        let tmp = TempDir::new("prepare-lookup");
        let exe_name = if cfg!(windows) {
            "ferrite-prepare.exe"
        } else {
            "ferrite-prepare"
        };
        let exe_dir = tmp.path().join("exe_dir");
        let appdata = tmp.path().join("appdata");
        let path_dir = tmp.path().join("path_dir");
        let exe_bin = exe_dir.join(exe_name);
        let managed_bin = appdata.join(".ferrite").join(exe_name);
        let path_bin = path_dir.join(exe_name);
        let path_os = path_dir.as_os_str();

        assert!(find_ferrite_prepare_exe_in(Some(&exe_dir), Some(&appdata), Some(path_os)).is_none());

        write_bytes(&path_bin, b"path");
        assert_eq!(
            find_ferrite_prepare_exe_in(Some(&exe_dir), Some(&appdata), Some(path_os)),
            Some(path_bin.clone())
        );

        write_bytes(&managed_bin, b"managed");
        assert_eq!(
            find_ferrite_prepare_exe_in(Some(&exe_dir), Some(&appdata), Some(path_os)),
            Some(managed_bin.clone())
        );

        write_bytes(&exe_bin, b"beside");
        assert_eq!(
            find_ferrite_prepare_exe_in(Some(&exe_dir), Some(&appdata), Some(path_os)),
            Some(exe_bin)
        );
    }

    #[test]
    fn temp_file_guard_cleans_up_on_drop() {
        let tmp = TempDir::new("raii");
        let path = tmp.path().join("adapted.json");
        {
            let guard = TempFileGuard::write_new(path.clone(), b"{}").unwrap();
            assert!(guard.path().is_file());
        }
        assert!(!path.exists());
    }
}
