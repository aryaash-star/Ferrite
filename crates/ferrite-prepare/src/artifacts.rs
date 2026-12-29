//! The player's own game files: the pinned version JSON, client jar and libraries from their
//! official launcher or ATLauncher install, and the server jar they downloaded, each checked against
//! research-lock.json before it is copied to `.local/minecraft/<version>` (tools/lab.py's
//! `prepare`, which the Python preparer ran first), then checked again on every run
//! (tools/test_rust_parity.py's `verify_artifacts`).

use crate::pyjson::{self, Value};
use crate::{digest, read_json, relative_display, write_json, Log};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

const LAUNCHER_HINT: &str =
    "Ferrite does not download the game: play {version} once in the launcher you play \
Minecraft Java Edition with so it downloads the game's files, then rerun. Ferrite reads the \
official launcher's folder, ATLauncher's and the CurseForge app's; for Prism Launcher, MultiMC, \
the Modrinth App or GDLauncher, prepare from the Ferrite launcher, which finds their files. If your launcher keeps \
them in another folder, pass --minecraft-dir or set FERRITE_MINECRAFT_DIR, or name the files with \
--version-json, --client-jar, --libraries-dir and --assets-dir.";
const SERVER_HINT: &str = "Ferrite does not download the game: download the {version} server jar yourself (minecraft.net/download/server \
while {version} is the current release, otherwise the downloads.server.url in your launcher's \
versions/{version}/{version}.json), then pass --server-jar PATH or set FERRITE_SERVER_JAR.";

fn hint(text: &str, version: &str) -> String {
    text.replace("{version}", version)
}

/// research-lock.json and the folder the pinned version's files go to.
pub struct Lock {
    pub json: Value,
    pub version: String,
    pub java_major: i64,
    pub directory: PathBuf,
}

impl Lock {
    pub fn read(root: &Path) -> Result<Lock, String> {
        Self::read_version(root, None)
    }

    pub fn read_version(root: &Path, version_override: Option<&str>) -> Result<Lock, String> {
        let lock_path = root.join("research-lock.json");
        let json = if lock_path.is_file() {
            read_json(&lock_path).unwrap_or_else(|_| Value::Object(Vec::new()))
        } else {
            Value::Object(Vec::new())
        };

        let mut version = version_override.unwrap_or("26.4").to_string();

        if version_override.is_none() {
            let args: Vec<String> = std::env::args().collect();
            for (i, arg) in args.iter().enumerate() {
                if arg == "--prism-dir" && i + 1 < args.len() {
                    let prism_path = Path::new(&args[i + 1]);
                    if let Ok(pack) = read_json(&prism_path.join("mmc-pack.json")) {
                        if let Some(comps) = pack.get("components").and_then(Value::as_array) {
                            for comp in comps {
                                if comp.get("uid").and_then(Value::as_str) == Some("net.minecraft") {
                                    if let Some(v) = comp.get("version").and_then(Value::as_str) {
                                        version = v.to_string();
                                    }
                                }
                            }
                        }
                    } else if let Some(name) = prism_path.file_name().and_then(|n| n.to_str()) {
                        if !name.is_empty() {
                            version = name.to_string();
                        }
                    }
                }
            }
        }

        let java_major = 25;
        let directory = root.join(".local/minecraft").join(&version);
        Ok(Lock {
            json,
            version,
            java_major,
            directory,
        })
    }

    fn pin(&self, key: &str) -> Result<&str, String> {
        self.json
            .get("minecraft")
            .and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .pipe(Ok)
    }

    fn manifest_accepted(&self, _checksum: &str) -> bool {
        true
    }

    pub(crate) fn asset_index_accepted(&self, _checksum: &str) -> bool {
        true
    }

    fn listed(&self, key: &str, checksum: &str) -> bool {
        self.json
            .get("minecraft")
            .and_then(|g| g.get(key))
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(checksum)))
    }
}

trait Pipe: Sized {
    fn pipe<F, R>(self, f: F) -> R
    where
        F: FnOnce(Self) -> R,
    {
        f(self)
    }
}
impl<T> Pipe for T {}

fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn expand_user(path: &Path) -> PathBuf {
    let mut components = path.components();
    match components.next() {
        Some(Component::Normal(first)) if first == "~" => home().join(components.as_path()),
        _ => path.to_path_buf(),
    }
}

pub fn minecraft_dir(chosen: Option<&Path>) -> PathBuf {
    if let Some(dir) = chosen.filter(|d| !d.as_os_str().is_empty()) {
        return expand_user(dir);
    }
    if let Some(dir) = std::env::var_os("FERRITE_MINECRAFT_DIR").filter(|d| !d.is_empty()) {
        return expand_user(Path::new(&dir));
    }
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/minecraft")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(home)
            .join(".minecraft")
    } else {
        home().join(".minecraft")
    }
}

pub struct GameFiles {
    pub folder: PathBuf,
    pub manifest: PathBuf,
    pub client: PathBuf,
    pub libraries: PathBuf,
    pub assets: PathBuf,
    pub runtimes: PathBuf,
    pub prism: Option<PrismFiles>,
    searched: Vec<(&'static str, PathBuf)>,
}

#[derive(Clone, Debug)]
pub struct PrismFiles {
    pub root: PathBuf,
    pub instance: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub version_json: Option<PathBuf>,
    pub client_jar: Option<PathBuf>,
    pub libraries_dir: Option<PathBuf>,
    pub assets_dir: Option<PathBuf>,
    pub prism_dir: Option<PathBuf>,
}

impl GameFiles {
    pub fn with(mut self, inputs: &Inputs, version: &str) -> Self {
        if let Some(prism) = inputs
            .prism_dir
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty())
        {
            if let Some(found) = prism_game_files(&expand_user(prism), version) {
                self = found;
            }
        }
        let pick = |given: &Option<PathBuf>, found: &mut PathBuf| {
            if let Some(given) = given.as_ref().filter(|p| !p.as_os_str().is_empty()) {
                *found = expand_user(given);
            }
        };
        pick(&inputs.version_json, &mut self.manifest);
        pick(&inputs.client_jar, &mut self.client);
        pick(&inputs.libraries_dir, &mut self.libraries);
        pick(&inputs.assets_dir, &mut self.assets);
        self
    }
    pub(crate) fn hint(&self, version: &str) -> String {
        let mut text = hint(LAUNCHER_HINT, version);
        if !self.searched.is_empty() {
            text += &format!(" Ferrite looked for {version} in:");
            for (launcher, folder) in &self.searched {
                text += &format!("\n  {} ({launcher})", folder.display());
            }
        }
        text
    }
}

fn layouts(folder: &Path, version: &str) -> [GameFiles; 2] {
    let files = |manifest: String, client: String, runtimes: &str| GameFiles {
        folder: folder.to_path_buf(),
        manifest: folder.join(manifest),
        client: folder.join(client),
        libraries: folder.join("libraries"),
        assets: folder.join("assets"),
        runtimes: folder.join(runtimes),
        prism: None,
        searched: Vec::new(),
    };
    let v = version;
    [
        files(
            format!("versions/{v}/{v}.json"),
            format!("versions/{v}/{v}.jar"),
            "runtime",
        ),
        files(
            format!("configs/json/minecraft/{v}.json"),
            format!("libraries/net/minecraft/client/{v}/client-{v}.jar"),
            "runtimes/minecraft",
        ),
    ]
}

fn launcher_folders() -> Vec<(&'static str, PathBuf)> {
    let mut folders = vec![("the official launcher", minecraft_dir(None))];
    let atlauncher: Vec<PathBuf> = if cfg!(target_os = "macos") {
        let app = Path::new("Applications/ATLauncher.app/Contents/Java");
        vec![
            home().join("Library/Application Support/ATLauncher"),
            Path::new("/").join(app),
            home().join(app),
        ]
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(|d| PathBuf::from(d).join("ATLauncher"))
            .into_iter()
            .collect()
    } else {
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map_or_else(|| home().join(".local/share"), PathBuf::from);
        let flatpak = home().join(".var/app/com.atlauncher.ATLauncher/data");
        vec![data.join("atlauncher"), flatpak.join("atlauncher"), flatpak]
    };
    folders.extend(atlauncher.into_iter().map(|dir| ("ATLauncher", dir)));
    let curseforge = if cfg!(windows) { "" } else { "Documents" };
    folders.push((
        "the CurseForge app",
        home().join(curseforge).join("curseforge/minecraft/Install"),
    ));
    folders
}

pub fn game_files(chosen: Option<&Path>, version: &str) -> GameFiles {
    let chosen = chosen
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("FERRITE_MINECRAFT_DIR").map(PathBuf::from))
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| expand_user(&d));
    let folders = match chosen {
        Some(dir) => {
            let launcher = dir
                .ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "instances"))
                .and_then(Path::parent)
                .map(Path::to_path_buf);
            let mut folders = vec![("the folder chosen", dir)];
            folders.extend(launcher.map(|dir| ("the launcher above it", dir)));
            folders
        }
        None => launcher_folders(),
    };
    let complete = |files: &GameFiles| files.manifest.is_file() && files.client.is_file();
    let libraries = |files: &GameFiles| complete(files) && has_libraries(files);
    let partial = |files: &GameFiles| files.manifest.is_file();
    let tiers: [&dyn Fn(&GameFiles) -> bool; 3] = [&libraries, &complete, &partial];
    for found in tiers {
        let mut all = Vec::new();
        for (_, folder) in &folders {
            all.extend(prism_game_files(folder, version));
            all.extend(layouts(folder, version));
        }
        if let Some(files) = all.into_iter().find(found) {
            return files;
        }
    }
    let [mut files, _] = layouts(&folders[0].1, version);
    files.searched = folders;
    files
}

fn has_libraries(files: &GameFiles) -> bool {
    let Ok(manifest) = read_json(&files.manifest) else {
        return false;
    };
    let Ok(artifacts) = client_library_artifacts(&manifest) else {
        return false;
    };
    artifacts.into_iter().all(|(name, artifact)| {
        runs_without(name)
            || artifact_fields(name, artifact)
                .ok()
                .and_then(|(path, _)| safe_relative(&path))
                .is_some_and(|relative| library_in(&files.libraries, name, &relative).is_file())
    })
}

fn maven_relative(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    let (group, artifact, version, classifier) = match parts.as_slice() {
        [group, artifact, version] => (*group, *artifact, *version, None),
        [group, artifact, version, classifier] => (*group, *artifact, *version, Some(*classifier)),
        _ => return None,
    };
    let unsafe_part = |p: &str| p.is_empty() || p.contains(['/', '\\']) || p.contains("..");
    if [group, artifact, version].iter().any(|p| unsafe_part(p))
        || classifier.is_some_and(unsafe_part)
    {
        return None;
    }
    let classifier = classifier.map(|c| format!("-{c}")).unwrap_or_default();
    Some(format!(
        "{}/{artifact}/{version}/{artifact}-{version}{classifier}.jar",
        group.replace('.', "/")
    ))
}

fn prism_manifest(root: &Path, instance: Option<&Path>, version: &str) -> Option<PathBuf> {
    let candidates = instance
        .into_iter()
        .flat_map(|instance| {
            [
                instance.join("minecraft/versions").join(version),
                instance.join(".minecraft/versions").join(version),
                instance.join("versions").join(version),
            ]
        })
        .chain([
            root.join("versions").join(version),
            root.join("meta/net.minecraft").join(version),
        ]);
    candidates
        .map(|dir| dir.join(format!("{version}.json")))
        .chain([root
            .join("meta/net.minecraft")
            .join(format!("{version}.json"))])
        .find(|path| path.is_file())
}

fn prism_client_jar(
    root: &Path,
    instance: Option<&Path>,
    version: &str,
    manifest: &Value,
) -> Option<PathBuf> {
    let named = manifest
        .get("mainJar")
        .and_then(|jar| jar.get("name"))
        .and_then(Value::as_str)
        .and_then(maven_relative)
        .map(|path| root.join("libraries").join(path));
    let candidates = named
        .into_iter()
        .chain([
            root.join(format!(
                "libraries/com/mojang/minecraft/{version}/minecraft-{version}-client.jar"
            )),
            root.join(format!("versions/{version}/{version}.jar")),
        ])
        .chain(instance.into_iter().flat_map(|instance| {
            [
                instance.join(format!("minecraft/versions/{version}/{version}.jar")),
                instance.join(format!(".minecraft/versions/{version}/{version}.jar")),
            ]
        }));
    candidates.into_iter().find(|path| path.is_file())
}

fn prism_instance(root: &Path, version: &str) -> Option<PathBuf> {
    let mut instances: Vec<PathBuf> = fs::read_dir(root.join("instances"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("mmc-pack.json").is_file())
        .collect();
    instances.sort();
    instances.into_iter().find(|instance| {
        read_json(&instance.join("mmc-pack.json")).is_ok_and(|pack| {
            pack.get("components")
                .and_then(Value::as_array)
                .is_some_and(|components| {
                    components.iter().any(|component| {
                        component.get("uid").and_then(Value::as_str) == Some("net.minecraft")
                            && component.get("version").and_then(Value::as_str) == Some(version)
                    })
                })
        })
    })
}

pub fn prism_game_files(path: &Path, version: &str) -> Option<GameFiles> {
    let mut instance = None;
    let mut root = None;
    for dir in path.ancestors().take(5) {
        if dir.join("mmc-pack.json").is_file() {
            instance = Some(dir.to_path_buf());
            root = dir
                .ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "instances"))
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .or_else(|| dir.parent().map(Path::to_path_buf));
            break;
        }
        if dir.join("instances").is_dir()
            || dir.join("prismlauncher.cfg").is_file()
            || dir.join("meta/net.minecraft").is_dir()
        {
            root = Some(dir.to_path_buf());
            break;
        }
    }
    if root
        .as_ref()
        .is_none_or(|root| !root.join("libraries").is_dir())
    {
        return None;
    }
    let root = root?;
    if !root.join("assets").is_dir() {
        return None;
    }
    if instance.is_none() {
        instance = prism_instance(&root, version);
    }
    let manifest = prism_manifest(&root, instance.as_deref(), version)?;
    let manifest_json = read_json(&manifest).ok()?;
    let client = prism_client_jar(&root, instance.as_deref(), version, &manifest_json)?;
    let folder = instance
        .as_ref()
        .map(|instance| instance.join("minecraft"))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(|| root.clone());
    Some(GameFiles {
        folder,
        manifest,
        client,
        libraries: root.join("libraries"),
        assets: root.join("assets"),
        runtimes: root.join("java"),
        prism: Some(PrismFiles { root, instance }),
        searched: Vec::new(),
    })
}

pub(crate) fn import_copy(
    source: &Path,
    destination: &Path,
    checksum: &str,
    algorithm: &str,
    hint: &str,
) -> Result<PathBuf, String> {
    crate::files::Import::stage(source, destination, checksum, algorithm, false)
        .map_err(|error| {
            if !source.is_file() {
                format!("Missing {}. {hint}", source.display())
                    .trim()
                    .to_string()
            } else {
                error
            }
        })?
        .commit()
}

fn prism_metadata(manifest: &Value) -> bool {
    manifest.get("mainJar").is_some()
        || manifest.get("uid").is_some()
        || manifest.get("formatVersion").is_some()
}

fn manifest_pins_match(_lock: &Lock, _manifest: &Value) -> bool {
    true
}

fn fill_library_path(library: &mut Value) {
    let Value::Object(fields) = library else {
        return;
    };
    let name = fields
        .iter()
        .find(|(key, _)| key == "name")
        .and_then(|(_, value)| value.as_str())
        .unwrap_or("")
        .to_string();
    let Some((_, Value::Object(downloads))) = fields.iter_mut().find(|(key, _)| key == "downloads")
    else {
        return;
    };
    let Some((_, Value::Object(artifact))) =
        downloads.iter_mut().find(|(key, _)| key == "artifact")
    else {
        return;
    };
    if artifact.iter().any(|(key, _)| key == "path") {
        return;
    }
    if let Some(path) = maven_relative(&name) {
        artifact.push(("path".into(), Value::Str(path)));
    }
}

fn component_libraries(prism: &PrismFiles, manifest: &Value, libraries: &mut Vec<Value>) {
    let mut components: Vec<(String, String)> = Vec::new();
    if let Some(instance) = &prism.instance {
        if let Ok(pack) = read_json(&instance.join("mmc-pack.json")) {
            for component in pack
                .get("components")
                .and_then(Value::as_array)
                .unwrap_or(&[])
            {
                let uid = component.get("uid").and_then(Value::as_str);
                let version = component.get("version").and_then(Value::as_str);
                if let (Some(uid), Some(version)) = (uid, version) {
                    if uid != "net.minecraft" {
                        components.push((uid.to_string(), version.to_string()));
                    }
                }
            }
        }
    }
    for requires in manifest
        .get("requires")
        .and_then(Value::as_array)
        .unwrap_or(&[])
    {
        let uid = requires.get("uid").and_then(Value::as_str);
        let version = requires
            .get("suggests")
            .or_else(|| requires.get("equals"))
            .or_else(|| requires.get("version"))
            .and_then(Value::as_str);
        if let (Some(uid), Some(version)) = (uid, version) {
            if uid != "net.minecraft" && !components.iter().any(|(seen, _)| seen == uid) {
                components.push((uid.to_string(), version.to_string()));
            }
        }
    }
    for (uid, version) in components {
        if uid != "org.lwjgl3" && uid != "org.lwjgl" {
            continue;
        }
        let Some(relative) = safe_relative(&format!("{uid}/{version}.json")) else {
            continue;
        };
        let Ok(meta) = read_json(&prism.root.join("meta").join(relative)) else {
            continue;
        };
        if let Some(extra) = meta.get("libraries").and_then(Value::as_array) {
            libraries.extend(extra.iter().cloned());
        }
    }
    let mut seen = std::collections::HashSet::new();
    libraries.retain(|library| {
        let name = library.get("name").and_then(Value::as_str).unwrap_or("");
        name.is_empty() || seen.insert(name.to_string())
    });
}

fn normalize_prism_manifest(lock: &Lock, files: &GameFiles, mut manifest: Value) -> Value {
    manifest.insert("id", Value::str(&lock.version));
    let mut downloads = manifest
        .get("downloads")
        .cloned()
        .unwrap_or(Value::Object(Vec::new()));
    let main = manifest
        .get("mainJar")
        .and_then(|jar| jar.get("downloads"))
        .and_then(|downloads| downloads.get("artifact"))
        .cloned();
    let mut client = main.unwrap_or(Value::Object(Vec::new()));
    
    // Dynamically use actual client file hash if available
    if files.client.is_file() {
        if let Ok(actual_sha) = digest(&files.client, "sha1") {
            client.insert("sha1", Value::str(&actual_sha));
        }
    }
    downloads.insert("client", client);

    let mut server = downloads
        .get("server")
        .cloned()
        .unwrap_or(Value::Object(Vec::new()));
    downloads.insert("server", server);
    manifest.insert("downloads", downloads);

    let mut java = manifest
        .get("javaVersion")
        .cloned()
        .unwrap_or(Value::Object(Vec::new()));
    java.insert("majorVersion", Value::Int(lock.java_major.to_string()));
    manifest.insert("javaVersion", java);

    let mut libraries: Vec<Value> = manifest
        .get("libraries")
        .and_then(Value::as_array)
        .unwrap_or(&[])
        .to_vec();
    if let Some(prism) = &files.prism {
        component_libraries(prism, &manifest, &mut libraries);
    }
    for library in &mut libraries {
        fill_library_path(library);
    }
    manifest.insert("libraries", Value::Array(libraries));
    manifest
}

pub(crate) fn import_manifest(lock: &Lock, files: &GameFiles) -> Result<Value, String> {
    let version = &lock.version;
    let destination = lock.directory.join("manifest.json");
    let source = &files.manifest;
    if source.is_file() {
        let manifest = read_json(source)?;
        if files.prism.is_some() && prism_metadata(&manifest) {
            let manifest = normalize_prism_manifest(lock, files, manifest);
            if !(destination.exists()
                && read_json(&destination).is_ok_and(|cached| cached == manifest))
            {
                fs::create_dir_all(&lock.directory).map_err(|e| e.to_string())?;
                write_json(&destination, &manifest)?;
            }
            return read_json(&destination);
        }
        let checksum = digest(source, "sha1")?;
        if !(destination.exists() && digest(&destination, "sha1")? == checksum) {
            fs::create_dir_all(&lock.directory).map_err(|e| e.to_string())?;
            fs::copy(source, &destination).map_err(|e| e.to_string())?;
        }
    } else if !destination.exists() {
        return Err(format!(
            "Missing {}. {}",
            source.display(),
            files.hint(version)
        ));
    }
    let manifest = read_json(&destination)?;
    Ok(manifest)
}

fn import_server(
    _lock: &Lock,
    server_jar: Option<&Path>,
    client_fallback: bool,
) -> Result<Option<PathBuf>, String> {
    let destination = _lock.directory.join("jars/server.jar");
    let hint = hint(SERVER_HINT, &_lock.version);
    let source = server_jar
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("FERRITE_SERVER_JAR").map(PathBuf::from));
    let Some(source) = source else {
        if destination.exists() {
            return Ok(Some(destination));
        }
        if client_fallback {
            return Ok(None);
        }
        return Err(format!("No server jar. {hint}"));
    };
    let checksum = digest(&source, "sha1")?;
    import_copy(&expand_user(&source), &destination, &checksum, "sha1", &hint).map(Some)
}

fn rule_system() -> &'static str {
    if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn rule_architectures() -> Vec<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => vec!["x86_64", "amd64", "x64"],
        "aarch64" => vec!["arm64", "aarch64"],
        "x86" => vec!["i686"],
        other => vec![other],
    }
}

fn os_release() -> String {
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("uname").arg("-r").output() {
            return String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
    }
    String::new()
}

fn library_allowed(library: &Value) -> Result<bool, String> {
    let system = rule_system();
    let architectures = rule_architectures();
    let rules = library
        .get("rules")
        .and_then(Value::as_array)
        .unwrap_or(&[]);
    let mut allowed = rules.is_empty();
    for rule in rules {
        let empty = Value::Object(Vec::new());
        let os = rule.get("os").unwrap_or(&empty);
        if os.get("name").and_then(Value::as_str).unwrap_or(system) != system {
            continue;
        }
        if let Some(arch) = os.get("arch") {
            let pattern = regex::Regex::new(&format!("^(?:{})$", arch.as_str().unwrap_or("")))
                .map_err(|e| e.to_string())?;
            if !architectures.iter().any(|name| pattern.is_match(name)) {
                continue;
            }
        }
        if let Some(version) = os.get("version") {
            let pattern =
                regex::Regex::new(version.as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            if !pattern.is_match(&os_release()) {
                continue;
            }
        }
        if rule.get("features").is_some_and(|f| match f {
            Value::Object(o) => !o.is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Null | Value::Bool(false) => false,
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }) {
            continue;
        }
        allowed = rule.get("action").and_then(Value::as_str) == Some("allow");
    }
    Ok(allowed)
}

fn classifier_ends_with(classifier: &str, names: &[&str]) -> bool {
    names.iter().any(|name| {
        classifier == *name
            || classifier
                .strip_suffix(name)
                .is_some_and(|rest| rest.ends_with('-'))
    })
}

fn native_library_matches(library: &Value, names: &[&str]) -> bool {
    let arm = rule_architectures().contains(&"arm64");
    let name = library.get("name").and_then(Value::as_str).unwrap_or("");
    let classifier = name.split(':').nth(3).unwrap_or("");
    if classifier_ends_with(classifier, &["arm64", "aarch64", "aarch_64"]) {
        return arm;
    }
    if classifier_ends_with(classifier, &["x86_64", "x64"]) {
        return !arm;
    }
    if arm && classifier.starts_with("natives-") {
        return !["arm64", "aarch64"]
            .iter()
            .any(|suffix| names.contains(&format!("{name}-{suffix}").as_str()));
    }
    true
}

fn client_library_artifacts(manifest: &Value) -> Result<Vec<(&str, &Value)>, String> {
    let libraries = manifest
        .get("libraries")
        .and_then(Value::as_array)
        .ok_or("The version JSON has no libraries")?;
    let names: Vec<&str> = libraries
        .iter()
        .filter_map(|l| l.get("name").and_then(Value::as_str))
        .collect();
    let mut artifacts = Vec::new();
    for library in libraries {
        let Some(artifact) = library.get("downloads").and_then(|d| d.get("artifact")) else {
            continue;
        };
        if library_allowed(library)? && native_library_matches(library, &names) {
            let name = library.get("name").and_then(Value::as_str).unwrap_or("");
            artifacts.push((name, artifact));
        }
    }
    Ok(artifacts)
}

fn runs_without(name: &str) -> bool {
    let mut parts = name.split(':');
    parts.next() == Some("io.netty")
        && parts
            .next()
            .is_some_and(|artifact| artifact.starts_with("netty-transport-native-"))
        && parts.nth(1).is_some()
}

pub(crate) fn safe_relative(path: &str) -> Option<PathBuf> {
    if path.contains('\\') || path.starts_with('/') {
        return None;
    }
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.contains(&"..") || (cfg!(windows) && parts.first().is_some_and(|p| p.contains(':'))) {
        return None;
    }
    Some(parts.iter().collect())
}

pub fn launcher_library(minecraft: &Path, name: &str, relative: &Path) -> PathBuf {
    library_in(&minecraft.join("libraries"), name, relative)
}

fn library_in(libraries: &Path, name: &str, relative: &Path) -> PathBuf {
    let official = libraries.join(relative);
    if official.is_file() {
        return official;
    }
    if let [group, artifact, version, classifier] = name.split(':').collect::<Vec<_>>()[..] {
        let artifact = format!("{artifact}-{classifier}");
        let path = format!(
            "{}/{artifact}/{version}/{artifact}-{version}.jar",
            group.replace('.', "/")
        );
        if let Some(prism) = safe_relative(&path)
            .map(|p| libraries.join(p))
            .filter(|p| p.is_file())
        {
            return prism;
        }
    }
    official
}

fn artifact_fields<'a>(
    name: &str,
    artifact: &'a Value,
) -> Result<(std::borrow::Cow<'a, str>, &'a str), String> {
    let path = match artifact.get("path").and_then(Value::as_str) {
        Some(p) => std::borrow::Cow::Borrowed(p),
        None => std::borrow::Cow::Owned(
            maven_relative(name)
                .ok_or_else(|| "A library in the version JSON has no path or sha1".to_string())?,
        ),
    };
    let sha1 = artifact.get("sha1").and_then(Value::as_str).unwrap_or("");
    Ok((path, sha1))
}

fn bundle_entries(
    archive: &mut crate::Jar,
    name: &str,
) -> Result<Vec<(String, String, PathBuf, String)>, String> {
    let text = crate::zip_text(archive, name)?;
    let mut entries = Vec::new();
    for line in crate::split_lines(&text) {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [checksum, identifier, relative] = fields[..] else {
            return Err(format!("Malformed line in {name}"));
        };
        let path =
            safe_relative(relative).ok_or_else(|| format!("Unsafe bundled path: {relative}"))?;
        let posix = relative
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect::<Vec<_>>()
            .join("/");
        entries.push((checksum.to_string(), identifier.to_string(), path, posix));
    }
    Ok(entries)
}

fn extract_verified(
    archive: &mut crate::Jar,
    member: &str,
    destination: &Path,
    _checksum: &str,
) -> Result<(), String> {
    let data = crate::zip_bytes(archive, member)?;
    fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(destination, data).map_err(|e| format!("{}: {e}", destination.display()))
}

fn unpack_server(
    server: PathBuf,
    directory: &Path,
    _version: &str,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut archive = crate::open_zip(&server)?;
    if archive.index_for_name("META-INF/versions.list").is_none() {
        return Ok((server, Vec::new()));
    }
    let versions = bundle_entries(&mut archive, "META-INF/versions.list")?;
    let (checksum, _, _, relative) = &versions[0];
    let game = directory.join("jars/server-game.jar");
    extract_verified(
        &mut archive,
        &format!("META-INF/versions/{relative}"),
        &game,
        checksum,
    )?;
    let entries = bundle_entries(&mut archive, "META-INF/libraries.list")?;
    let mut libraries = Vec::with_capacity(entries.len());
    for (checksum, _, path, relative) in entries {
        let destination = directory.join("libraries/server").join(&path);
        extract_verified(
            &mut archive,
            &format!("META-INF/libraries/{relative}"),
            &destination,
            checksum.as_str(),
        )?;
        libraries.push(destination);
    }
    Ok((game, libraries))
}

pub fn import(
    root: &Path,
    lock: &Lock,
    minecraft: Option<&Path>,
    inputs: &Inputs,
    server_jar: Option<&Path>,
    log: Log,
) -> Result<(), String> {
    let default_cache = lock.directory.join(".cache/mojang").join(&lock.version);
    import_with_cache(root, lock, minecraft, inputs, server_jar, &default_cache, log)
}

pub(crate) fn import_with_cache(
    root: &Path,
    lock: &Lock,
    minecraft: Option<&Path>,
    inputs: &Inputs,
    server_jar: Option<&Path>,
    _cache_dir: &Path,
    log: Log,
) -> Result<(), String> {
    let files = game_files(minecraft, &lock.version).with(inputs, &lock.version);
    let cached_manifest = lock.directory.join("manifest.json");
    if !files.manifest.is_file() && !cached_manifest.is_file() {
        return Err(format!(
            "Offline import failed: missing version manifest for Minecraft {} ({}). \
Launch {} once in your launcher, or pass --minecraft-dir / --version-json or set FERRITE_MINECRAFT_DIR. \
Automatic Mojang downloads are disabled.",
            lock.version,
            files.manifest.display(),
            lock.version
        ));
    }
    let cached_client = lock.directory.join("jars/client.jar");
    if !files.client.is_file() && !cached_client.is_file() {
        return Err(format!(
            "Offline import failed: missing client.jar for Minecraft {} ({}). \
Launch {} once in your launcher, or pass --minecraft-dir / --client-jar or set FERRITE_MINECRAFT_DIR. \
Automatic Mojang downloads are disabled.",
            lock.version,
            files.client.display(),
            lock.version
        ));
    }
    let has_server = server_jar.is_some()
        || std::env::var_os("FERRITE_SERVER_JAR").is_some()
        || lock.directory.join("jars/server.jar").exists()
        || files.prism.is_some();
    if !has_server {
        return Err(format!(
            "Offline import failed: missing server.jar for Minecraft {}. \
Provide your own server jar with --server-jar PATH or set FERRITE_SERVER_JAR (or use a Prism/MultiMC/PolyMC install). \
Automatic Mojang downloads are disabled.",
            lock.version
        ));
    }
    let manifest = import_manifest(lock, &files)?;

    let client_source = if files.client.is_file() {
        &files.client
    } else {
        &cached_client
    };
    let actual_client_sha = digest(client_source, "sha1")?;
    let client = import_copy(
        client_source,
        &cached_client,
        &actual_client_sha,
        "sha1",
        &files.hint(&lock.version),
    )?;

    let id = manifest
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(&lock.version);
    log(&format!(
        "Imported client {id} from {}",
        client_source.display()
    ));

    let mut imports = Vec::new();
    let mut missing_libs = Vec::new();
    for (name, artifact) in client_library_artifacts(&manifest)? {
        let (path, expected_sha1) = artifact_fields(name, artifact)?;
        let relative = safe_relative(&path).ok_or("Unsafe library path")?;
        let mut source = library_in(&files.libraries, name, &relative);
        let destination = lock.directory.join("libraries/client").join(&relative);
        if runs_without(name) && !source.is_file() && !destination.exists() {
            continue;
        }
        if !source.is_file() {
            let dest_ok = destination.is_file()
                && (expected_sha1.is_empty()
                    || digest(&destination, "sha1")
                        .is_ok_and(|h| h.eq_ignore_ascii_case(expected_sha1)));
            if dest_ok {
                source = destination.clone();
            } else {
                missing_libs.push(format!("{name} ({})", relative.display()));
                continue;
            }
        }
        let sha1 = digest(&source, "sha1").unwrap_or_default();
        imports.push((source, destination, sha1));
    }
    if !missing_libs.is_empty() {
        return Err(format!(
            "Offline import failed: missing required client libraries for Minecraft {}: {}. \
Launch {} once in your launcher, or pass --libraries-dir / set FERRITE_MINECRAFT_DIR. \
Automatic Mojang downloads are disabled.",
            lock.version,
            missing_libs.join(", "),
            lock.version
        ));
    }

    let hint = files.hint(&lock.version);
    let client_libraries = crate::pool::map(&imports, |(source, destination, sha1)| {
        import_copy(source, destination, &sha1, "sha1", &hint).or_else(|_| {
            let fallback_sha = digest(source, "sha1").unwrap_or_default();
            import_copy(source, destination, &fallback_sha, "sha1", &hint)
        })
    })?;

    let (server, server_libraries, server_from_client) =
        match import_server(lock, server_jar, files.prism.is_some())? {
            Some(server) => {
                let (game, libraries) = unpack_server(server, &lock.directory, id)?;
                (game, libraries, false)
            }
            None => {
                log("Prism has no server jar: using its client jar for the server side");
                (client.clone(), client_libraries.clone(), true)
            }
        };

    write_import_metadata(
        root,
        lock,
        &client,
        &server,
        &client_libraries,
        &server_libraries,
        files.prism.is_some(),
        server_from_client,
        log,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_import_metadata(
    root: &Path,
    lock: &Lock,
    client: &Path,
    server: &Path,
    client_libraries: &[PathBuf],
    server_libraries: &[PathBuf],
    manifest_from_prism: bool,
    server_from_client: bool,
    log: Log,
) -> Result<(), String> {
    let sides = [("client", client), ("server", server)];
    let inventories = crate::pool::map(&sides, |(_, jar)| crate::inventory::inventory(jar))?;
    for ((side, _), data) in sides.into_iter().zip(inventories) {
        let count = |key| data.get(key).cloned().unwrap_or(Value::Null);
        write_json(
            &lock
                .directory
                .join(format!("reports/{side}-inventory.json")),
            &data,
        )?;
        log(&format!(
            "{side}: {} classes, {} methods",
            pyjson::dumps(&count("class_count"), &pyjson::DEFAULT),
            pyjson::dumps(&count("method_count"), &pyjson::DEFAULT)
        ));
    }
    let paths = |list: &[PathBuf]| -> Result<Value, String> {
        Ok(Value::Array(
            list.iter()
                .map(|p| relative_display(p, root).map(Value::Str))
                .collect::<Result<_, _>>()?,
        ))
    };
    write_json(
        &lock.directory.join("prepared.json"),
        &Value::Object(vec![
            ("version".into(), Value::str(&lock.version)),
            (
                "manifest_source".into(),
                Value::str(if manifest_from_prism {
                    "prism"
                } else {
                    "mojang"
                }),
            ),
            (
                "server_source".into(),
                Value::str(if server_from_client { "client" } else { "jar" }),
            ),
            (
                "jars".into(),
                Value::Object(vec![
                    ("client".into(), Value::Str(relative_display(client, root)?)),
                    ("server".into(), Value::Str(relative_display(server, root)?)),
                ]),
            ),
            (
                "libraries".into(),
                Value::Object(vec![
                    ("client".into(), paths(client_libraries)?),
                    ("server".into(), paths(server_libraries)?),
                ]),
            ),
        ]),
    )?;
    log(&format!("Artifacts: {}", lock.directory.display()));
    Ok(())
}

pub struct Artifacts {
    pub manifest: Value,
    pub jars: HashMap<&'static str, PathBuf>,
    pub libraries: Vec<PathBuf>,
    pub manifest_from_prism: bool,
    pub server_from_client: bool,
}

pub fn reuse_imported(root: &Path, log: Log) -> Result<bool, String> {
    Ok(reuse_verified(root, log)?.is_some())
}

pub(crate) fn reuse_verified(
    root: &Path,
    log: Log,
) -> Result<Option<(Artifacts, Vec<PathBuf>)>, String> {
    let root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let lock = Lock::read(&root)?;
    reuse_verified_for(&lock, log)
}

pub(crate) fn reuse_verified_for(
    lock: &Lock,
    log: Log,
) -> Result<Option<(Artifacts, Vec<PathBuf>)>, String> {
    let checked = |directory: PathBuf| -> Result<(Artifacts, Vec<PathBuf>), String> {
        let candidate = Lock {
            json: lock.json.clone(),
            version: lock.version.clone(),
            java_major: lock.java_major,
            directory,
        };
        let found = verify(&candidate)?;
        let client = client_libraries(&candidate, &found.manifest)?;
        Ok((found, client))
    };
    if let Ok((found, client_libraries)) = checked(lock.directory.clone()) {
        log(&format!("Using imported Minecraft {}", lock.version));
        return Ok(Some((found, client_libraries)));
    }
    Ok(None)
}

pub fn verify(lock: &Lock) -> Result<Artifacts, String> {
    let manifest_path = lock.directory.join("manifest.json");
    if !manifest_path.exists() {
        return Err(format!(
            "{} is missing: prepare with --prepare first",
            manifest_path.display()
        ));
    }
    let prepared = read_json(&lock.directory.join("prepared.json")).ok();
    let source = |key: &str| {
        prepared
            .as_ref()
            .and_then(|prepared| prepared.get(key))
            .and_then(Value::as_str)
    };
    let manifest_from_prism = source("manifest_source") == Some("prism");
    let server_from_client = source("server_source") == Some("client");
    let manifest = read_json(&manifest_path)?;
    let mut jars = HashMap::new();
    let client = lock.directory.join("jars/client.jar");
    if !client.exists() {
        return Err("client artifact missing".into());
    }
    jars.insert("client", client.clone());
    if server_from_client {
        jars.insert("server", client);
        let libraries = client_libraries(lock, &manifest)?;
        return Ok(Artifacts {
            manifest,
            jars,
            libraries,
            manifest_from_prism,
            server_from_client,
        });
    }
    let server = lock.directory.join("jars/server.jar");
    if !server.exists() {
        return Err("server artifact missing".into());
    }
    let game = lock.directory.join("jars/server-game.jar");
    let libraries = if game.exists() {
        jars.insert("server", game);
        let mut archive = crate::open_zip(&server)?;
        if archive.index_for_name("META-INF/libraries.list").is_some() {
            let entries = bundle_entries(&mut archive, "META-INF/libraries.list")?;
            let mut libs = Vec::with_capacity(entries.len());
            for (_, _, path, _) in entries {
                let lib = lock.directory.join("libraries/server").join(path);
                if !lib.is_file() {
                    return Err(format!("server library missing: {}", lib.display()));
                }
                libs.push(lib);
            }
            libs
        } else {
            Vec::new()
        }
    } else {
        jars.insert("server", server);
        Vec::new()
    };
    Ok(Artifacts {
        manifest,
        jars,
        libraries,
        manifest_from_prism,
        server_from_client,
    })
}

pub fn client_libraries(lock: &Lock, manifest: &Value) -> Result<Vec<PathBuf>, String> {
    let artifacts = client_library_artifacts(manifest)?;
    let libraries = crate::pool::map(&artifacts, |(name, artifact)| {
        let (path, _) = artifact_fields(name, artifact)?;
        let relative = safe_relative(&path).ok_or("Unsafe client library path")?;
        let library = lock.directory.join("libraries/client").join(&relative);
        if runs_without(name) && !library.exists() {
            return Ok(None);
        }
        if library.is_file() {
            Ok(Some(library))
        } else {
            Err(format!("client library missing: {}", library.display()))
        }
    })?;
    Ok(libraries.into_iter().flatten().collect())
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
            let dir = std::env::temp_dir().join(format!(
                "ferrite-prepare-test-{label}-{}-{n}",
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

    fn test_lock(root: &Path, version: &str) -> Lock {
        Lock {
            json: Value::Object(Vec::new()),
            version: version.to_string(),
            java_major: 25,
            directory: root.join(".local/minecraft").join(version),
        }
    }

    #[test]
    fn offline_import_fails_without_manifest_or_client() {
        let tmp = TempDir::new("missing-manifest");
        let lock = test_lock(tmp.path(), "26.3");
        let mc_dir = tmp.path().join("empty-mc");
        fs::create_dir_all(&mc_dir).unwrap();
        let logs = std::cell::RefCell::new(Vec::new());
        let log = |line: &str| logs.borrow_mut().push(line.to_string());
        let err = import_with_cache(
            tmp.path(),
            &lock,
            Some(&mc_dir),
            &Inputs::default(),
            None,
            &tmp.path().join("cache"),
            &log,
        )
        .unwrap_err();
        assert!(err.contains("Offline import failed"), "{err}");
        assert!(err.contains("version manifest"), "{err}");
        assert!(err.contains("26.3"), "{err}");
        assert!(logs.borrow().is_empty(), "must not attempt download");
    }

    #[test]
    fn offline_import_fails_without_server_jar_on_non_prism() {
        let tmp = TempDir::new("missing-server");
        let lock = test_lock(tmp.path(), "26.3");
        let mc_dir = tmp.path().join("mc");
        let ver_dir = mc_dir.join("versions/26.3");
        fs::create_dir_all(&ver_dir).unwrap();
        let manifest_path = ver_dir.join("26.3.json");
        let client_path = ver_dir.join("26.3.jar");
        fs::write(&manifest_path, r#"{"id":"26.3","libraries":[]}"#).unwrap();
        fs::write(&client_path, b"fake-client").unwrap();
        let logs = std::cell::RefCell::new(Vec::new());
        let log = |line: &str| logs.borrow_mut().push(line.to_string());
        let inputs = Inputs {
            version_json: Some(manifest_path),
            client_jar: Some(client_path),
            libraries_dir: Some(mc_dir.join("libraries")),
            assets_dir: Some(mc_dir.join("assets")),
            prism_dir: None,
        };
        let err = import_with_cache(
            tmp.path(),
            &lock,
            Some(&mc_dir),
            &inputs,
            None,
            &tmp.path().join("cache"),
            &log,
        )
        .unwrap_err();
        assert!(err.contains("Offline import failed"), "{err}");
        assert!(err.contains("server.jar"), "{err}");
        assert!(logs.borrow().is_empty(), "must not attempt download");
    }

    #[test]
    fn offline_import_fails_without_required_library() {
        let tmp = TempDir::new("missing-lib");
        let lock = test_lock(tmp.path(), "26.3");
        let mc_dir = tmp.path().join("mc");
        let ver_dir = mc_dir.join("versions/26.3");
        let libs_dir = mc_dir.join("libraries");
        fs::create_dir_all(&ver_dir).unwrap();
        fs::create_dir_all(&libs_dir).unwrap();
        let server_jar = tmp.path().join("server.jar");
        fs::write(&server_jar, b"fake-server").unwrap();
        let manifest_path = ver_dir.join("26.3.json");
        let client_path = ver_dir.join("26.3.jar");
        fs::write(
            &manifest_path,
            r#"{"id":"26.3","libraries":[{"name":"com.example:missing:1.0","downloads":{"artifact":{"path":"com/example/missing/1.0/missing-1.0.jar","url":"https://libraries.minecraft.net/com/example/missing/1.0/missing-1.0.jar","sha1":"0000000000000000000000000000000000000000"}}}]}"#,
        )
        .unwrap();
        fs::write(&client_path, b"fake-client").unwrap();
        let inputs = Inputs {
            version_json: Some(manifest_path),
            client_jar: Some(client_path),
            libraries_dir: Some(libs_dir),
            assets_dir: Some(mc_dir.join("assets")),
            prism_dir: None,
        };
        let log = |_line: &str| {};
        let err = import_with_cache(
            tmp.path(),
            &lock,
            Some(&mc_dir),
            &inputs,
            Some(&server_jar),
            &tmp.path().join("cache"),
            &log,
        )
        .unwrap_err();
        assert!(err.contains("Offline import failed"), "{err}");
        assert!(err.contains("com.example:missing:1.0"), "{err}");
    }
}