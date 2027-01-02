//! Safe, bounded persistence for user lighting profiles and trusted plugin loading.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use rgb_core::{EffectSpec, Profile};
use rgb_drivers::WledDevice;
use rgb_plugins::PluginManifest;
use serde::{Deserialize, Serialize};

pub const MAX_PROFILES_BYTES: u64 = 1024 * 1024; // 1 MiB
pub const MAX_PROFILES: usize = 100;
pub const MAX_PROFILE_NAME_LEN: usize = 80;
pub const MAX_SETTINGS_BYTES: u64 = 512 * 1024; // 512 KiB
pub const MAX_WLED_DEVICES: usize = 32;
pub const MAX_WLED_NAME_LEN: usize = 48;

fn default_dark_theme() -> bool {
    true
}

fn default_wled_port() -> u16 {
    WledDevice::DEFAULT_PORT
}

/// Persisted LAN WLED (UDP DRGB) controller entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WledConfig {
    pub name: String,
    pub host: String,
    #[serde(default = "default_wled_port")]
    pub port: u16,
    pub led_count: usize,
}

impl WledConfig {
    pub fn device_id(&self) -> String {
        if let Ok(ip) = self.host.parse::<IpAddr>() {
            let addr = SocketAddr::new(ip, self.port);
            format!("wled:{addr}")
        } else {
            format!("wled:{}:{}", self.host, self.port)
        }
    }

    pub fn socket_addr(&self) -> Option<SocketAddr> {
        let ip = self.host.parse::<IpAddr>().ok()?;
        if self.port == 0 {
            return None;
        }
        Some(SocketAddr::new(ip, self.port))
    }
}

/// Validate and normalize user-entered WLED controller settings.
pub fn validate_wled_input(
    raw_name: &str,
    raw_host: &str,
    raw_leds: &str,
) -> Result<WledConfig, &'static str> {
    let trimmed_host = raw_host.trim();
    if trimmed_host.is_empty() {
        return Err("Enter a WLED IP address (for example 192.168.1.50).");
    }

    let (ip_str, port) = if let Ok(addr) = trimmed_host.parse::<SocketAddr>() {
        if addr.port() == 0 {
            return Err("WLED UDP port must be between 1 and 65535.");
        }
        (addr.ip().to_string(), addr.port())
    } else if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
        (ip.to_string(), WledDevice::DEFAULT_PORT)
    } else {
        return Err("Enter a valid IPv4 or IPv6 address (optional :port).");
    };

    let led_count = raw_leds
        .trim()
        .parse::<usize>()
        .map_err(|_| "Enter a valid LED count between 1 and 490.")?;
    if !(1..=WledDevice::MAX_DRGB_LEDS).contains(&led_count) {
        return Err("WLED LED count must be between 1 and 490.");
    }

    let name = raw_name.trim();
    let clean_name = if name.is_empty() {
        format!("WLED ({ip_str})")
    } else {
        if name.chars().count() > MAX_WLED_NAME_LEN {
            return Err("WLED name is too long (maximum 48 characters).");
        }
        if name.chars().any(|c| c.is_control()) {
            return Err("WLED name cannot contain control characters.");
        }
        name.to_string()
    };

    Ok(WledConfig {
        name: clean_name,
        host: ip_str,
        port,
        led_count,
    })
}

/// Persisted workspace state automatically saved on every change and restored
/// at startup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_dark_theme")]
    pub dark_theme: bool,
    #[serde(default)]
    pub sync_all: bool,
    #[serde(default)]
    pub eco_fps: Option<bool>,
    #[serde(default)]
    pub selected_device_id: Option<String>,
    #[serde(default)]
    pub device_effects: BTreeMap<String, EffectSpec>,
    #[serde(default)]
    pub wled_devices: Vec<WledConfig>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_theme: true,
            sync_all: false,
            eco_fps: None,
            selected_device_id: None,
            device_effects: BTreeMap::new(),
            wled_devices: Vec::new(),
        }
    }
}

fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("io", "Chromix", "Chromix")
        .map(|dirs| dirs.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".chromix"))
}

pub fn profiles_location() -> (PathBuf, PathBuf) {
    let dir = config_dir();
    let path = dir.join("profiles.json");
    (dir, path)
}

pub fn settings_location() -> (PathBuf, PathBuf) {
    let dir = config_dir();
    let path = dir.join("settings.json");
    (dir, path)
}

/// Validate and normalize a user-entered profile name.
pub fn validate_profile_name(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a profile name first.");
    }
    if trimmed.chars().count() > MAX_PROFILE_NAME_LEN {
        return Err("Profile name is too long (maximum 80 characters).");
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Profile name cannot contain control characters.");
    }
    Ok(trimmed.to_string())
}

/// Load profiles safely with a hard file-size limit and value sanitization.
pub fn load_profiles(path: &Path) -> Vec<Profile> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => {
            tracing::warn!("Could not stat {}: {err}", path.display());
            return Vec::new();
        }
    };
    if meta.len() > MAX_PROFILES_BYTES {
        tracing::warn!(
            "Ignoring oversized profiles file {} ({} bytes > {})",
            path.display(),
            meta.len(),
            MAX_PROFILES_BYTES
        );
        return Vec::new();
    }

    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Vec<Profile>>(&text) {
            Ok(profiles) => profiles
                .into_iter()
                .take(MAX_PROFILES)
                .filter_map(|p| {
                    let name = validate_profile_name(&p.name).ok()?;
                    Some(Profile::new(name, p.effect))
                })
                .collect(),
            Err(err) => {
                tracing::warn!("Ignoring unreadable profiles file {}: {err}", path.display());
                Vec::new()
            }
        },
        Err(err) => {
            tracing::warn!("Could not read {}: {err}", path.display());
            Vec::new()
        }
    }
}

/// Crash-safe JSON write: writes to `.json.tmp` with `sync_all`, backs up any
/// existing file to `.json.bak`, renames temp into place, and restores the
/// backup if the rename fails.
fn atomic_write_json(dir: &Path, path: &Path, json: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;

    let tmp = path.with_extension("json.tmp");
    let bak = path.with_extension("json.bak");

    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }

    let had_existing = path.exists();
    if had_existing {
        if bak.exists() {
            let _ = std::fs::remove_file(&bak);
        }
        std::fs::rename(path, &bak)?;
    }

    if let Err(err) = std::fs::rename(&tmp, path) {
        if had_existing && bak.exists() {
            let _ = std::fs::rename(&bak, path);
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(err.into());
    }

    if bak.exists() {
        let _ = std::fs::remove_file(&bak);
    }
    Ok(())
}

/// Crash-safe profile persistence.
pub fn persist_profiles(dir: &Path, path: &Path, profiles: &[Profile]) -> anyhow::Result<()> {
    if profiles.len() > MAX_PROFILES {
        anyhow::bail!("cannot save more than {MAX_PROFILES} profiles");
    }
    let json = serde_json::to_string_pretty(profiles)?;
    atomic_write_json(dir, path, &json)
}

/// Load persisted application settings with a hard file-size limit and
/// effect normalization.
pub fn load_settings(path: &Path) -> AppSettings {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return AppSettings::default(),
        Err(err) => {
            tracing::warn!("Could not stat {}: {err}", path.display());
            return AppSettings::default();
        }
    };
    if meta.len() > MAX_SETTINGS_BYTES {
        tracing::warn!(
            "Ignoring oversized settings file {} ({} bytes > {})",
            path.display(),
            meta.len(),
            MAX_SETTINGS_BYTES
        );
        return AppSettings::default();
    }

    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<AppSettings>(&text) {
            Ok(mut settings) => {
                for spec in settings.device_effects.values_mut() {
                    *spec = spec.clone().normalized();
                }
                let mut valid_wled = Vec::new();
                for entry in settings.wled_devices.into_iter().take(MAX_WLED_DEVICES) {
                    let raw_addr = if entry.port == WledDevice::DEFAULT_PORT {
                        entry.host.clone()
                    } else if entry.host.contains(':') {
                        format!("[{}]:{}", entry.host, entry.port)
                    } else {
                        format!("{}:{}", entry.host, entry.port)
                    };
                    if let Ok(cleaned) =
                        validate_wled_input(&entry.name, &raw_addr, &entry.led_count.to_string())
                        && !valid_wled
                            .iter()
                            .any(|w: &WledConfig| w.device_id() == cleaned.device_id())
                    {
                        valid_wled.push(cleaned);
                    }
                }
                settings.wled_devices = valid_wled;
                settings
            }
            Err(err) => {
                tracing::warn!("Ignoring unreadable settings file {}: {err}", path.display());
                AppSettings::default()
            }
        },
        Err(err) => {
            tracing::warn!("Could not read {}: {err}", path.display());
            AppSettings::default()
        }
    }
}

/// Crash-safe settings persistence.
pub fn persist_settings(dir: &Path, path: &Path, settings: &AppSettings) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(settings)?;
    atomic_write_json(dir, path, &json)
}

/// Load plugin manifests only from trusted locations (user config dir and
/// executable-adjacent `plugins/`), never from an untrusted working directory.
pub fn load_trusted_plugins() -> Vec<PluginManifest> {
    let mut plugins = Vec::new();
    if let Some(dirs) = directories::ProjectDirs::from("io", "Chromix", "Chromix") {
        let user_plugins = dirs.config_dir().join("plugins");
        plugins.extend(rgb_plugins::load_dir(&user_plugins));
    }
    if let Some(exe_plugins) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("plugins")))
    {
        for manifest in rgb_plugins::load_dir(&exe_plugins) {
            if !plugins.iter().any(|p| p.plugin.id == manifest.plugin.id) {
                plugins.push(manifest);
            }
        }
    }
    plugins
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgb_core::{EffectKind, RgbColor};

    #[test]
    fn validates_profile_names() {
        assert_eq!(validate_profile_name("  Gaming  "), Ok("Gaming".to_string()));
        assert!(validate_profile_name("   ").is_err());
        assert!(validate_profile_name("bad\nname").is_err());
        assert!(validate_profile_name(&"a".repeat(MAX_PROFILE_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn persist_and_reload_profiles_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "unified-rgb-test-{}",
            std::process::id()
        ));
        let path = dir.join("profiles.json");
        let profiles = vec![Profile::new("Night", EffectSpec::default())];

        persist_profiles(&dir, &path, &profiles).expect("persist should succeed");
        let reloaded = load_profiles(&path);
        assert_eq!(reloaded, profiles);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persist_and_reload_settings_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "unified-rgb-settings-test-{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let mut device_effects = BTreeMap::new();
        device_effects.insert(
            "virtual:laptop-kb-16".to_string(),
            EffectSpec {
                kind: EffectKind::Wave,
                color: RgbColor::new(20, 180, 220),
                secondary_color: RgbColor::new(220, 100, 50),
                reverse: true,
                speed: 1.5,
                brightness: 0.75,
                custom_leds: Vec::new(),
            },
        );
        let settings = AppSettings {
            dark_theme: false,
            sync_all: true,
            eco_fps: Some(true),
            selected_device_id: Some("virtual:laptop-kb-16".to_string()),
            device_effects,
            wled_devices: vec![WledConfig {
                name: "Desk Strip".to_string(),
                host: "192.168.1.50".to_string(),
                port: 21324,
                led_count: 60,
            }],
        };

        persist_settings(&dir, &path, &settings).expect("persist settings should succeed");
        let reloaded = load_settings(&path);
        assert_eq!(reloaded, settings);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_wled_inputs_strictly() {
        let ok = validate_wled_input("", "192.168.1.50", "60").expect("valid ipv4");
        assert_eq!(ok.port, 21324);
        assert_eq!(ok.led_count, 60);
        assert_eq!(ok.name, "WLED (192.168.1.50)");

        let with_port =
            validate_wled_input("Wall", "192.168.1.51:21330", "120").expect("valid ip:port");
        assert_eq!(with_port.port, 21330);
        assert_eq!(with_port.device_id(), "wled:192.168.1.51:21330");

        let ipv6 = validate_wled_input("V6", "::1", "30").expect("valid ipv6");
        assert_eq!(ipv6.host, "::1");
        assert_eq!(ipv6.device_id(), "wled:[::1]:21324");

        assert!(validate_wled_input("Bad", "not-an-ip", "30").is_err());
        assert!(validate_wled_input("Bad", "192.168.1.50:0", "30").is_err());
        assert!(validate_wled_input("Bad", "192.168.1.50", "0").is_err());
        assert!(validate_wled_input("Bad", "192.168.1.50", "999").is_err());
    }
}
