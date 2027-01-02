<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logos/chromix-concept-1-aperture.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logos/chromix-concept-1-aperture-light.svg" />
    <img alt="Chromix" src="assets/logos/chromix-concept-1-aperture-light.svg" width="420" />
  </picture>

  <p><strong>Open-source desktop RGB and ARGB controller built in Rust and Slint.</strong></p>

  <p>
    <img alt="Release" src="https://img.shields.io/badge/Release-v1.0.0-D97757?style=flat-square" />
    <img alt="Rust" src="https://img.shields.io/badge/Rust-2024%20edition-D97757?style=flat-square&logo=rust&logoColor=white" />
    <img alt="Slint" src="https://img.shields.io/badge/GUI-Slint%201.19-34D399?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/Platform-Windows%2010%2F11-9C87F5?style=flat-square" />
    <img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-262624?style=flat-square" />
  </p>
</div>

## Why Chromix

PC lighting usually means installing a separate background suite for each brand (Armoury Crate, iCUE, Mystic Light, RGB Fusion, Synapse). Chromix replaces that pile with a single native Rust application that talks directly to allowlisted hardware protocols with no cloud accounts and no telemetry.

If no software-controllable RGB hardware is connected yet, Chromix starts in **Preview mode** with virtual devices tailored to your machine (laptop or desktop), explains why real hardware is view-only, and lets you test every lighting effect immediately.

## Highlights

- **Claude matte UI (Light and Dark):** Custom Slint components (`MgCapsuleNav`, `MgFader`, `MgHueFader`, `MgColorSlot`, and `MgLedStage`) with zero default fluent sliders and instant theme switching.
- **8 real-time lighting modes:** `Solid`, `Gradient`, `Breathing`, `Rainbow`, `Wave`, `Comet`, `Spectrum`, and `Custom LEDs` (click individual LEDs in the stage to paint them).
- **Adaptive hardware stage:** Single-zone devices render as a centered glowing orb; multi-LED strips, fans, and keyboards render as interactive diffused arrays. Unsupported controls (like secondary color or direction on 1-zone devices) hide automatically.
- **Low overhead:** A monotonic `f64` phase clock runs on a dedicated background thread. Static modes sleep on the channel at near-zero CPU/GPU usage, unchanged frames are skipped, UI previews cap at 25 FPS while hardware updates at full rate, and laptops get a `30 Hz Eco` toggle.
- **WLED LAN control:** Add and remove ESP32/ESP8266 WLED strips over UDP DRGB directly from the **Devices** tab, with strict IP/port/LED validation and automatic persistence in `settings.json`.
- **Automatic persistence:** Theme, sync mode, laptop eco FPS, active device, saved WLED controllers, and every per-device effect save automatically to `settings.json` with a 250 ms debounce and atomic temp-file writes, alongside named snapshots in `profiles.json`.
- **Conflict detection:** Scans running processes on Windows and warns if vendor RGB software is competing for the same controllers.
- **Device safety by design:** Enumeration is strictly read-only. Drivers only open a real HID interface when it exposes a vendor-defined usage page (`0xFF00..=0xFFFF`) **and** matches an explicit `VID:PID` allowlist. Standard mice and keyboards (`UP 0x0001`) are never written to.
- **Headless daemon with local IPC:** `chromix-service.exe --daemon` keeps lighting alive without the window and listens on the local Windows Named Pipe `\\.\pipe\chromix-rgb-v1`.

## Architecture

```mermaid
flowchart TB
  UI["chromix (Slint GUI)<br/>Studio · Devices · Profiles"] --> CORE["rgb-core<br/>Color math · 8 effects · PhaseClock · IPC"]
  SVC["chromix-service (Tokio daemon)<br/>Named Pipe IPC"] --> CORE
  CORE --> HAL["rgb-hal<br/>RgbDevice trait · HID/USB scan · SystemProfile · Conflicts"]
  HAL --> DRV["rgb-drivers<br/>DriverRegistry · 17 HID drivers · WLED UDP"]
  HAL --> PLG["rgb-plugins<br/>TOML device descriptors (monitor-only)"]
  DRV --> HW["USB / HID / LAN Hardware"]
```

## Supported Protocols

All hardware drivers require an explicit `VID:PID` match and a vendor-defined HID usage page before opening any device.

| Family | Transport | Protocol |
| --- | --- | --- |
| ASUS Aura | HID | Direct USB report (`0xEC`) |
| MSI Mystic Light | HID | Static/direct report (`0x52`) |
| Gigabyte RGB Fusion 2.0 (IT8297) | HID | Direct zone report (`0xCC`, BGR) |
| Corsair Lighting Node / Commander | HID | Planar RGB packets + commit |
| Razer Chroma | HID | 90-byte extended matrix with XOR checksum |
| Logitech G LIGHTSYNC | HID++ 2.0 | Long report (`0x11`) |
| QMK / OpenRGB Raw HID | HID | Chunked direct RGB (`UP 0xFF60 / U 0x0061`) |
| SteelSeries | HID | Direct RGB zone report |
| HyperX NGENUITY | HID | Direct color report |
| ASRock Polychrome | HID | USB zone controller report |
| Cooler Master ARGB | HID | Direct LED report |
| NZXT Hue 2 / Smart Device V2 | HID | Direct GRB report (`0x22`) |
| Lian Li UNI HUB SL | HID | Direct RBG report (`0xE0`) |
| Thermaltake TT RGB Plus | HID | Per-LED GRB report |
| Wooting | HID | Direct RGB report (`0xD0 0xDA`) |
| Sinowealth / Redragon / Glorious | HID | Direct RGB report |
| Roccat Swarm | HID | Direct RGB report |
| WLED (ESP32 / ESP8266) | LAN UDP | DRGB protocol (port `21324`) |

> **Compatibility & Verification Note (v1.0.0):** All 17 vendor HID encoders are unit-tested against their documented packet layouts and protected by strict `VID:PID` + vendor usage page (`0xFF00–0xFFFF`) allowlists. Real-world hardware verification across every brand is community-driven — please open an issue with your `VID:PID` and device behavior if you test a controller. SMBus RAM/motherboard lighting is planned for a future release, and Windows binaries are currently unsigned (SmartScreen may show **More info → Run anyway**).

Additional hardware can be recognized without recompiling via descriptor-only TOML files in `%APPDATA%\Chromix\Chromix\config\plugins\` (see [plugins/example-vendor.toml](plugins/example-vendor.toml)). Manifests never contain raw write commands.

## Quick Start

### Prerequisites

- Windows 10 or 11 (64-bit)
- Rust toolchain (`stable-x86_64-pc-windows-msvc`)
- Visual Studio Build Tools with **Desktop development with C++** (`link.exe`, `rc.exe`, and Windows SDK)

### Run from source

```powershell
# Launch the desktop GUI (debug)
cargo ui

# Launch the optimized release GUI
cargo ui-rel

# Run a read-only hardware, driver, and conflict scan
cargo svc

# Run all workspace unit tests
cargo test --workspace
```

### Build distributable release executables

```powershell
cargo build --release --workspace
```

The standalone stripped binaries are written to:

- `target\release\chromix.exe` (desktop GUI with embedded icon and version metadata)
- `target\release\chromix-service.exe` (headless lighting engine and IPC daemon)

Run the background service:

```powershell
.\target\release\chromix-service.exe --scan-only
.\target\release\chromix-service.exe --daemon --effect wave --fps 60
```

Settings and profiles are stored locally at `%APPDATA%\Chromix\Chromix\config\`:

- `settings.json` (auto-saved on every change)
- `profiles.json` (named lighting presets)

## Project Structure

```text
.
├── assets/logos/           Chromix Tri-Aperture SVGs, PNG, and Windows ICO
├── crates/
│   ├── rgb-core/           Pure color math, 8 lighting effects, PhaseClock, IPC types
│   ├── rgb-hal/            Unified RgbDevice trait, read-only HID/USB discovery, SystemProfile, conflicts
│   ├── rgb-drivers/        Allowlisted vendor HID encoders, DriverRegistry, WLED UDP
│   ├── rgb-plugins/        Validated TOML plugin manifest loader
│   ├── rgb-service/        chromix-service CLI and Tokio Named Pipe daemon
│   └── rgb-ui/             chromix Slint desktop app, engine thread, auto-save storage
├── plugins/
│   └── example-vendor.toml Sample descriptor-only plugin manifest
├── LICENSE                 MIT License
└── README.md
```

## Contributing

Bug reports, verified protocol captures (with exact `VID:PID`, `usage_page`, and packet layouts), and pull requests are welcome. Please keep every new driver allowlisted to its documented vendor HID interface and include unit tests for its packet encoder.

Before opening a PR, run:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- **Scope:** Only official release binaries (`chromix.exe` and `chromix-service.exe`) built automatically from tagged commits via GitHub Actions (`.github/workflows/release.yml`) are submitted for signing.
- **Team & Review:** Signing requests are reviewed and approved by the repository maintainer (`aymn-12`) with GitHub two-factor authentication (2FA) enabled.
- **Privacy:** Chromix operates locally with zero telemetry, analytics, or user data collection. Network activity is strictly limited to HTTPS update checks against GitHub Releases (with mandatory `SHA256SUMS.txt` verification) and user-configured local WLED LAN controllers.

## License

Chromix is released under the [MIT License](LICENSE).
