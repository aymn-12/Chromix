use rgb_core::RgbColor;
use serde::{Deserialize, Serialize};

/// Stable identifier of a controllable device.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

/// Physical transport used to reach a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Virtual,
    Hid,
    Usb,
    Udp,
    Smbus,
}

impl Transport {
    pub fn label(self) -> &'static str {
        match self {
            Transport::Virtual => "Virtual",
            Transport::Hid => "HID",
            Transport::Usb => "USB",
            Transport::Udp => "UDP",
            Transport::Smbus => "SMBus",
        }
    }
}

/// Physical form factor of a controllable RGB device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceFormFactor {
    #[default]
    Strip,
    Fan,
    Mouse,
    Keyboard,
    LaptopKeyboard,
    Motherboard,
}

/// Visual and spatial LED arrangement declared by a device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedLayout {
    /// Single unified lighting emitter (mouse logo, 1-zone keyboard, monochrome backlight).
    SingleZone,
    /// 1D addressable LED strip or bar.
    #[default]
    Linear,
    /// Multi-zone keyboard (for example a 4-zone laptop keyboard).
    KeyboardZones,
    /// Per-key 2D mechanical keyboard matrix (61-key 60% ANSI + optional underglow).
    KeyboardMatrix,
    /// Circular fan LED ring.
    FanRing,
}

/// Capabilities declared by a device so the UI only shows controls and modes
/// that make sense for that specific hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCapabilities {
    /// Supports addressable per-LED / multi-zone effects (Gradient, Wave, Comet, Custom LEDs).
    pub per_led: bool,
    /// Supports reversing effect direction.
    pub supports_direction: bool,
    /// Supports a secondary color in effects.
    pub supports_secondary_color: bool,
    /// Hardware has a fixed single-color LED (brightness & breathing only, no RGB color picker).
    #[serde(default)]
    pub monochrome: bool,
    /// Spatial arrangement used by the UI stage and 2D effect renderer.
    #[serde(default)]
    pub layout: LedLayout,
}

impl DeviceCapabilities {
    pub const fn addressable() -> Self {
        Self {
            per_led: true,
            supports_direction: true,
            supports_secondary_color: true,
            monochrome: false,
            layout: LedLayout::Linear,
        }
    }

    pub const fn single_zone() -> Self {
        Self {
            per_led: false,
            supports_direction: false,
            supports_secondary_color: false,
            monochrome: false,
            layout: LedLayout::SingleZone,
        }
    }

    pub const fn monochrome() -> Self {
        Self {
            per_led: false,
            supports_direction: false,
            supports_secondary_color: false,
            monochrome: true,
            layout: LedLayout::SingleZone,
        }
    }

    pub const fn keyboard_zones() -> Self {
        Self {
            per_led: true,
            supports_direction: true,
            supports_secondary_color: true,
            monochrome: false,
            layout: LedLayout::KeyboardZones,
        }
    }

    pub const fn keyboard_matrix() -> Self {
        Self {
            per_led: true,
            supports_direction: true,
            supports_secondary_color: true,
            monochrome: false,
            layout: LedLayout::KeyboardMatrix,
        }
    }

    pub const fn fan_ring() -> Self {
        Self {
            per_led: true,
            supports_direction: true,
            supports_secondary_color: true,
            monochrome: false,
            layout: LedLayout::FanRing,
        }
    }
}

impl Default for DeviceCapabilities {
    fn default() -> Self {
        Self::addressable()
    }
}

/// Static description of a device.
///
/// `writable` is only `true` when a reviewed, documented protocol driver is
/// implemented for that device. Enumeration alone never enables writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: String,
    pub vendor: String,
    pub transport: Transport,
    pub led_count: usize,
    pub writable: bool,
    #[serde(default)]
    pub form_factor: DeviceFormFactor,
    #[serde(default)]
    pub capabilities: DeviceCapabilities,
}

#[derive(Debug, thiserror::Error)]
pub enum HalError {
    #[error("device is not writable (no documented protocol driver): {0}")]
    NotWritable(String),
    #[error("frame has {got} LEDs but the device expects {expected}")]
    FrameSizeMismatch { expected: usize, got: usize },
    #[error("transport error: {0}")]
    Transport(String),
}

/// Unified device API implemented by every driver.
pub trait RgbDevice: Send {
    fn info(&self) -> &DeviceInfo;

    /// Send one complete frame.
    ///
    /// Implementations must only emit commands that are documented and
    /// verified for the specific device (Device Safety requirement).
    fn write_frame(&mut self, colors: &[RgbColor]) -> Result<(), HalError>;
}