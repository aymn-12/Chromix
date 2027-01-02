//! Hardware Abstraction Layer: one device API for every vendor and transport.
//!
//! Milestone 1 provides:
//! - the unified [`RgbDevice`] trait and device metadata,
//! - writable virtual devices for real-time UI/engine testing,
//! - read-only HID/USB enumeration (nothing is written to real hardware),
//! - conflict detection for other RGB control software.

pub mod conflict;
pub mod device;
pub mod discovery;
pub mod system;
pub mod virtual_device;

pub use conflict::{ConflictProcess, detect_conflicts};
pub use device::{
    DeviceCapabilities, DeviceFormFactor, DeviceId, DeviceInfo, HalError, LedLayout, RgbDevice,
    Transport,
};
pub use discovery::{
    DetectedHardware, HardwareKind, PhysicalDevice, group_physical_devices, scan_hardware,
};
pub use system::{MachineKind, SystemProfile};
pub use virtual_device::{VirtualDevice, adaptive_demo_devices, demo_devices};