//! End-to-end headless startup + integrated server + worldgen verification across 26.2/26.3/26.4 bundles.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn resource_dir(version: &str) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(appdata)
        .join(".ferrite")
        .join("resources")
        .join(version);
    dir.exists().then_some(dir)
}

fn spawn_headless_world(cwd: &Path, resources: &Path, control_file: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_ferrite-client"))
        .args([
            "--headless",
            "--resources",
            resources.to_str().expect("utf8 resources path"),
            "--home",
            "home",
            "--game-dir",
            "game",
            "--world",
            "compat_world",
            "--render-distance",
            "2",
            "--control-socket",
            control_file.to_str().expect("utf8 control file path"),
            "--timeout-seconds",
            "120",
        ])
        .current_dir(cwd)
        .env("FERRITE_HOME", cwd.join("home"))
        .env("XDG_DATA_HOME", cwd.join("xdg_data"))
        .env("XDG_CONFIG_HOME", cwd.join("xdg_config"))
        .env("FERRITE_NO_AUDIO", "1")
        .env_remove("FERRITE_SESSION_FILE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ferrite-client")
}

fn drive_until_in_world(child: &mut Child, control_file: &Path) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(120);
    let info: serde_json::Value = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("process exited early with status {status:?} before opening control socket"));
        }
        if let Ok(bytes) = std::fs::read(control_file)
            && !bytes.is_empty()
            && let Ok(v) = serde_json::from_slice(&bytes)
        {
            break v;
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for control socket descriptor".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let port = info["port"]
        .as_u64()
        .ok_or_else(|| format!("missing tcp port in {info}"))?;
    let token = info["token"]
        .as_str()
        .ok_or_else(|| format!("missing auth token in {info}"))?;

    let stream = TcpStream::connect(("127.0.0.1", port as u16))
        .map_err(|e| format!("connect control socket: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut writer = stream;

    let mut send = |line: &str| -> Result<serde_json::Value, String> {
        writeln!(writer, "{line}").map_err(|e| format!("write {line}: {e}"))?;
        writer.flush().map_err(|e| format!("flush {line}: {e}"))?;
        let mut resp = String::new();
        reader
            .read_line(&mut resp)
            .map_err(|e| format!("read reply for {line}: {e}"))?;
        serde_json::from_str(&resp)
            .map_err(|e| format!("parse reply for {line} ({resp:?}): {e}"))
    };

    let auth = send(&format!("auth {token}"))?;
    if auth.get("error").is_some() {
        return Err(format!("control auth rejected: {auth}"));
    }

    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("process exited unexpectedly with {status:?}"));
        }
        let status = send("status")?;
        if status.get("player").is_some_and(serde_json::Value::is_object) {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting to enter world; last status={status}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let _ = send("quit");
    Ok(())
}

#[test]
fn headless_client_and_integrated_server_open_world_on_all_bundles() {
    let mut tested = 0;
    for version in ["26.2", "26.3", "26.4"] {
        let Some(resources) = resource_dir(version) else {
            continue;
        };
        tested += 1;
        let cwd = std::env::temp_dir().join(format!(
            "ferrite-resource-compat-{version}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&cwd);
        std::fs::create_dir_all(&cwd).unwrap();
        let control_file = cwd.join("control.json");
        let mut child = spawn_headless_world(&cwd, &resources, &control_file);
        let drive = drive_until_in_world(&mut child, &control_file);
        if drive.is_err() {
            let _ = child.kill();
        }
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_dir_all(&cwd);
        assert!(
            drive.is_ok() && output.status.code() == Some(0),
            "headless world startup failed on {version} ({}): {:?}, exit={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            resources.display(),
            drive,
            output.status.code(),
        );
        assert!(
            !stderr.contains("biome attributes: attributes are not an object")
                && !stderr.contains("attributes are not an object")
                && !stderr.contains("unknown item tint source")
                && !stderr.contains("exclusive state or provider")
                && !stderr.contains("missing fluid identifier"),
            "unexpected compatibility warnings on {version}:\nstderr:\n{stderr}"
        );
    }
    assert!(tested > 0, "expected at least one %APPDATA%\\.ferrite\\resources\\<ver> bundle");
}
