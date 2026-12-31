//! Data-driven plugin manifests.
//!
//! A plugin is a TOML file that describes vendor/device identifiers so the
//! engine can recognise new hardware without recompiling. Manifests never
//! contain raw "magic" write sequences: executable protocol support still has
//! to be reviewed and implemented as a documented driver.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Hard upper bounds on untrusted plugin manifest files.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
pub const MAX_DEVICES_PER_PLUGIN: usize = 256;
pub const MAX_LED_COUNT: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub plugin: PluginMeta,
    #[serde(default)]
    pub devices: Vec<DeviceDescriptor>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceDescriptor {
    pub name: String,
    /// USB vendor ID as a hexadecimal string, for example `"0B05"`.
    pub vendor_id: String,
    /// USB product ID as a hexadecimal string, for example `"18F3"`.
    pub product_id: String,
    pub led_count: usize,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid manifest {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("manifest {path} is invalid: {reason}")]
    Validation { path: PathBuf, reason: String },
}

impl PluginManifest {
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn load(path: &Path) -> Result<Self, PluginError> {
        let meta = std::fs::metadata(path).map_err(|source| PluginError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if meta.len() > MAX_MANIFEST_BYTES {
            return Err(PluginError::Validation {
                path: path.to_path_buf(),
                reason: format!(
                    "manifest exceeds maximum size of {} bytes",
                    MAX_MANIFEST_BYTES
                ),
            });
        }
        let text = std::fs::read_to_string(path).map_err(|source| PluginError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let manifest: PluginManifest = toml::from_str(&text).map_err(|source| PluginError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        manifest.validate(path)?;
        Ok(manifest)
    }

    pub fn validate(&self, path: &Path) -> Result<(), PluginError> {
        let invalid = |reason: &str| PluginError::Validation {
            path: path.to_path_buf(),
            reason: reason.to_string(),
        };

        if self.plugin.id.trim().is_empty() {
            return Err(invalid("plugin.id must not be empty"));
        }
        if self.plugin.name.trim().is_empty() {
            return Err(invalid("plugin.name must not be empty"));
        }
        if self.devices.len() > MAX_DEVICES_PER_PLUGIN {
            return Err(invalid("too many device descriptors in a single plugin"));
        }
        for device in &self.devices {
            if device.name.trim().is_empty() {
                return Err(invalid("device name must not be empty"));
            }
            if parse_hex_u16(&device.vendor_id).is_none() || parse_hex_u16(&device.product_id).is_none() {
                return Err(invalid("vendor_id/product_id must be hexadecimal strings (up to 4 digits)"));
            }
            if device.led_count == 0 || device.led_count > MAX_LED_COUNT {
                return Err(invalid("led_count must be between 1 and 4096"));
            }
        }
        Ok(())
    }
}

/// Parse a hexadecimal 16-bit ID such as `"0B05"` or `"0x0b05"`.
pub fn parse_hex_u16(input: &str) -> Option<u16> {
    let s = input.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if s.is_empty() || s.len() > 4 {
        return None;
    }
    u16::from_str_radix(s, 16).ok()
}

/// Load every `*.toml` manifest in `dir`. A missing directory yields an empty
/// list; invalid manifests are skipped and logged so one bad plugin cannot
/// break the application.
pub fn load_dir(dir: &Path) -> Vec<PluginManifest> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => {
            tracing::warn!("Cannot read plugin directory {}: {err}", dir.display());
            return Vec::new();
        }
    };

    let mut manifests = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        match PluginManifest::load(&path) {
            Ok(manifest) => manifests.push(manifest),
            Err(err) => tracing::warn!("Skipping plugin: {err}"),
        }
    }
    manifests.sort_by(|a, b| a.plugin.id.cmp(&b.plugin.id));
    manifests
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[plugin]
id = "example-vendor"
name = "Example Vendor Plugin"
version = "0.1.0"
author = "Community"

[[devices]]
name = "Example Keyboard"
vendor_id = "1234"
product_id = "ABCD"
led_count = 16
notes = "Descriptor only: monitor mode until a documented protocol driver exists."
"#;

    #[test]
    fn parses_sample_manifest() {
        let manifest = PluginManifest::parse(SAMPLE).expect("sample must parse");
        assert_eq!(manifest.plugin.id, "example-vendor");
        assert_eq!(manifest.devices.len(), 1);
        assert_eq!(manifest.devices[0].led_count, 16);
        manifest.validate(Path::new("inline")).expect("sample must validate");
    }

    #[test]
    fn parses_hex_ids() {
        assert_eq!(parse_hex_u16("0B05"), Some(0x0B05));
        assert_eq!(parse_hex_u16("0x0b05"), Some(0x0B05));
        assert_eq!(parse_hex_u16("xyz"), None);
        assert_eq!(parse_hex_u16("12345"), None);
    }

    #[test]
    fn rejects_zero_led_devices() {
        let manifest = PluginManifest::parse(&SAMPLE.replace("led_count = 16", "led_count = 0"));
        // The sample text still parses; validation must reject it.
        let manifest = manifest.expect("still valid TOML");
        assert!(manifest.validate(Path::new("inline")).is_err());
    }

    #[test]
    fn rejects_excessive_led_count() {
        let manifest = PluginManifest::parse(&SAMPLE.replace("led_count = 16", "led_count = 99999"))
            .expect("still valid TOML");
        assert!(manifest.validate(Path::new("inline")).is_err());
    }
}