<div align="center">
  <img src="packaging/icons/hicolor/256x256/apps/ferrite.png" width="96" alt="Ferrite" />
  <h1>Ferrite</h1>
  <p>A native Rust client and standalone desktop launcher for Minecraft: Java Edition (26.2-26.4) on Windows, with no Java runtime required.</p>
  <p>
    <img src="https://img.shields.io/badge/Rust-1.95%2B-orange" alt="Rust" />
    <img src="https://img.shields.io/badge/Launcher-v0.4.2-007ec6" alt="Launcher" />
    <img src="https://img.shields.io/badge/License-MIT-4c1" alt="License" />
    <img src="https://img.shields.io/badge/Platform-Windows-0078d4" alt="Platform" />
  </p>
  <p>
    <a href="https://github.com/aryaash-star/Ferrite/releases">Releases</a> &middot;
    <a href="https://github.com/aryaash-star/Ferrite/issues">Issues</a> &middot;
    <a href="LICENSE">License (MIT)</a> &middot;
    <a href="THIRD_PARTY_NOTICES.md">Third-Party Notices</a>
  </p>
</div>

Ferrite is an unofficial Minecraft: Java Edition client written in Rust targeting versions **26.2 through 26.4**. Everything ships built directly into the client with no Java runtime and no external mod loader. Resource packs, data packs, and shader packs (`shaderpacks/`) are supported; external mods and modpacks are not.

Ferrite does not download, mirror, or host any Minecraft assets. It imports resources strictly offline from a local launcher you already have installed.

## Quick Start

1. Download `FerriteLauncher.exe` from [Releases](https://github.com/aryaash-star/Ferrite/releases) and launch it.
2. On startup, the launcher checks `manifest.json` on Azure Blob Storage (`ferritecloudmc/ferrite`), downloads any missing Ferrite binaries (`ferrite-client.exe`, `ferrite-prepare.exe`), and updates itself with SHA-256 verification and atomic file replacement.
3. Point the launcher at an existing local Minecraft **26.2-26.4** install from any supported source:
   - Official Mojang launcher
   - Prism Launcher / MultiMC
   - Modrinth App
   - Custom folder override
4. Run preparation. `ferrite-prepare.exe` operates strictly offline in local-import mode to extract and prepare resources without making remote Mojang or Azure downloads.

### Running the Client Directly

If you launch `ferrite-client.exe` from a terminal instead of using `FerriteLauncher.exe`, pass both required directories:

```powershell
.\ferrite-client.exe --home "<instance-dir>" --resources "<extracted-resources-dir>"
```

## Features

- **Graphics Pipeline** - Built on `wgpu`, featuring GPU culling, compute meshing, order-independent transparency (OIT), dynamic lighting, HDR output, frame generation (optical flow and interpolation), connected textures, and resource/data/shader pack support (`shaderpacks/`).
- **Built-in HUD & PvP Overlays** - Integrated AppleSkin-style food HUD (saturation outlines plus projected hunger and regeneration previews, with the exhaustion strip omitted) and Jade-style block and entity target info overlays.
- **Replay Studio** - In-game `.mcpr` recording and playback (`/studio record start` and `/studio record stop`) with timeline scrubbing, play/pause transport, freecam camera detachment, and recorded player/world state (held slot, inventory, pose and crouch flags, time, weather, and biome/dimension/clock metadata).
- **Input & Platform Integration** - Keyboard, mouse, gamepad, and DualSense support, radial menus, narrator support, and Discord Rich Presence integration.
- **Standalone Launcher & Updates** - Self-updating `FerriteLauncher.exe` with SHA-256 verified binary sync for `FerriteLauncher.exe`, `ferrite-client.exe`, and `ferrite-prepare.exe`, plus offline local multi-launcher resource resolution.
- **Built-in Features Only** - All gameplay features are compiled straight into the client; external mod loading is not supported.

## Building from Source

Requires Windows, **Rust 1.95+**, and **Visual Studio 2022 Build Tools** (`vcvars64.bat`).

Open `cmd` (or initialize MSVC in your shell) and run:

```bat
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
cargo build --release --manifest-path ferrite-launcher\Cargo.toml -p ferrite-launcher
cargo build --release -p ferrite-client -p ferrite-prepare
```

Compiled binaries are written to:

- `ferrite-launcher\target\release\FerriteLauncher.exe`
- `target\release\ferrite-client.exe`
- `target\release\ferrite-prepare.exe`

When testing a locally built `FerriteLauncher.exe`, set `FERRITE_NO_SELF_UPDATE=1` if you want to skip self-update checks against Azure.

## Project Layout

- `ferrite-launcher/` - Standalone desktop launcher and binary updater
- `crates/` - Workspace crates (`ferrite-client`, `ferrite-prepare`, `ferrite-theme`, `ferrite-telemetry`, `ferrite-bench`)
- `appleskin/`, `assets/`, `third_party/` - Bundled assets and third-party resources
- `manifest.json` - Azure update manifest listing URLs and SHA-256 hashes for Ferrite's own binaries (no Minecraft files)
- `LICENSE` - MIT license
- `THIRD_PARTY_NOTICES.md` - Third-party notices and attributions (including AppleSkin sprites)

## Disclaimer

Ferrite is an unofficial project and is not affiliated with, endorsed by, or sponsored by Mojang AB or Microsoft. You must supply your own legitimately installed local copy of Minecraft: Java Edition. No copyrighted game assets are distributed in this repository, its releases, or its storage container.
