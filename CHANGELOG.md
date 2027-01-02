# Changelog

All notable changes to **Chromix** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.2.0] - 2027-01-02

### Added
- **Honest Empty Hardware State + Opt-in Demo Studio:** Starts cleanly with zero fake devices at `0%` CPU when no controllable RGB hardware is detected, with quick actions to Rescan (now hot-plugging newly connected devices automatically), Add WLED Strip, or launch the opt-in Demo Studio.
- **Complete Keyboard Capability Tiers & 2.5D Interactive Stage:** Added `LedLayout` (`SingleZone`, `Linear`, `KeyboardZones`, `KeyboardMatrix`, `FanRing`) and `monochrome` capability flags, a sculpted 2.5D 60% ANSI 61-key + 12-LED Underglow mechanical keyboard stage (`WASD` / `Underglow` 1-click painting + 2D horizontal spatial effect rendering), 4-Zone keyboard stage, and monochrome single-color backlight mode.
- **Windows System Tray Background Mode:** Closing the window hides the UI (`0%` GPU) while keeping the real-time lighting engine running in the background, with `Open Chromix` and `Quit Chromix` tray controls.
- **Code Signing Policy:** Documented SignPath Foundation open-source code signing policy in `README.md`.

### Fixed
- Hid irrelevant `Speed` and `Direction` controls in static and non-directional modes via `EffectKind::uses_direction()`.
- Preserved saturation and value when adjusting the `Hue` fader (while still lifting out of pure black/white).
- Prevented `Sync all` mode from overwriting multi-LED effects when inspecting a 1-zone or monochrome device, and prevented `Custom LEDs` buffer truncation across devices.
- Upgraded `Hex` input to support `#RGB`, `#RRGGBB`, and `0xRRGGBB`, auto-apply complete 6-digit hex codes live, keep invalid input intact with an inline error, and separated `applied-hex` from raw typing.
- Eliminated Studio vertical clipping of the `Hex` row on `1280x840`/`1080p` screens and switched Device Dock updates to zero-allocation in-place row updates.

## [1.1.0] - 2027-01-02

### Added
- **Verified In-App Self-Updater:** Checks GitHub Releases over HTTPS (`native-tls` / Windows Schannel), strictly validates download URLs against the official repository prefix, requires and verifies `SHA256SUMS.txt` byte-for-byte before swapping `chromix.exe` safely via `self-replace`, and enforces a `100 MiB` download limit with RAII temp-file cleanup.
- **Update Modal & Restart Consent UI:** Clear status pill in the top capsule dock and clickable version trigger in the footer open a dedicated **Software Update** dialog showing release notes, download progress, verification status, and explicit **Restart Now** / **Later** confirmation before relaunching.
- **Unit Tests:** Added 6 updater tests covering SemVer comparison (including prerelease filtering), `SHA256SUMS.txt` parsing, URL allowlist validation, release note formatting, and streaming SHA-256 + size-limit verification.

## [1.0.0] - 2027-01-02

### Added
- **WLED LAN UI & Persistence:** Add and remove WLED controllers (ESP32/ESP8266, UDP DRGB port `21324`) directly from the **Devices** tab with IPv4/IPv6 + port + LED count (`1..=490`) validation and automatic persistence in `settings.json`.
- **Live Engine Hot-Swap:** Added `AddDevice` and `ReplaceDevices` engine commands so adding or removing WLED strips updates the real-time thread without restarting or dropping frames.
- **Dedicated `Transport::Udp`:** Accurate transport labeling for LAN UDP controllers instead of reporting them as USB.
- **Dynamic Win32 Version Metadata:** `crates/rgb-ui/build.rs` now reads `CARGO_PKG_VERSION` directly so `chromix.exe` properties stay in sync with `Cargo.toml`.
- **Release Automation:** Added `.github/workflows/release.yml` to build Windows x64 release binaries (`chromix.exe`, `chromix-service.exe`), generate `SHA256SUMS.txt`, and publish GitHub Releases on `v*` tags.
- **Core Desktop App & Engine:**
  - Claude matte Light/Dark Slint UI with custom motion-graphic components (`MgCapsuleNav`, `MgFader`, `MgHueFader`, `MgColorSlot`, `MgLedStage`).
  - 8 real-time lighting modes (`Solid`, `Gradient`, `Breathing`, `Rainbow`, `Wave`, `Comet`, `Spectrum`, `Custom LEDs`) driven by a monotonic `f64` phase clock.
  - Zero-CPU idle sleep for static modes, 25 FPS UI preview cap, and `30 Hz Eco` mode for laptops.
  - Crash-safe atomic JSON persistence (`settings.json`, `profiles.json`) with 250 ms debounce and shutdown flush.
  - 17 allowlisted vendor HID protocol encoders (51 `VID:PID` entries) plus descriptor-only TOML plugin loading.
  - Standalone `chromix-service.exe` headless daemon with local Windows Named Pipe IPC (`\\.\pipe\chromix-rgb-v1`).
  - Windows RGB conflict process detection and read-only HID/USB bus inspector.

### Fixed
- `WledDevice::connect` now binds the matching address family (`0.0.0.0:0` or `[::]:0`), rejects port `0`, and enables non-blocking UDP writes so the real-time engine thread cannot stall.

### Known Limitations
- Vendor HID protocol encoders are verified by unit tests against documented packet specs; real-world confirmation across all 17 brands depends on community hardware testing.
- SMBus control (for RAM and some motherboards) is not implemented yet.
- Windows release executables are unsigned; SmartScreen may prompt **More info → Run anyway**.
- Platform-specific integrations (conflict detection, battery/laptop profile, Named Pipe IPC) target Windows 10/11 (64-bit).
- The desktop GUI runs its own internal engine loop and does not yet attach directly to `chromix-service.exe`.
