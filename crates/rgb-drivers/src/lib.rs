//! Vendor registry and protocol-driver catalogue.
//!
//! Milestone 1 is intentionally **monitor-only**: devices from these vendors
//! are detected and labelled, but no vendor-specific write commands are sent
//! until a documented protocol implementation exists for them (Device Safety).

pub mod hid_driver;
pub mod vendors;
pub mod vendors_ext;

use rgb_hal::{DetectedHardware, Transport};
use serde::{Deserialize, Serialize};

pub use hid_driver::{DriverRegistry, HidPacketEncoder, HidRgbDevice, ProtocolDriver};
pub use vendors_ext::WledDevice;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportLevel {
    /// Enumerated and labelled only; never written to.
    MonitorOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorInfo {
    pub vendor_id: u16,
    pub name: &'static str,
    pub family: &'static str,
    pub support: SupportLevel,
}

const fn vendor(vendor_id: u16, name: &'static str, family: &'static str) -> VendorInfo {
    VendorInfo {
        vendor_id,
        name,
        family,
        support: SupportLevel::MonitorOnly,
    }
}

/// Known RGB-capable USB vendor IDs.
pub const KNOWN_VENDORS: &[VendorInfo] = &[
    vendor(0x0B05, "ASUS", "ASUS Aura / Armoury Crate"),
    vendor(0x1462, "MSI", "MSI Mystic Light"),
    vendor(0x1458, "Gigabyte", "RGB Fusion"),
    vendor(0x048D, "Gigabyte (ITE)", "RGB Fusion 2.0 (IT8297)"),
    vendor(0x1849, "ASRock", "Polychrome RGB"),
    vendor(0x26CE, "ASRock", "Polychrome USB RGB"),
    vendor(0x1B1C, "Corsair", "iCUE"),
    vendor(0x1532, "Razer", "Razer Chroma"),
    vendor(0x046D, "Logitech", "Logitech G LIGHTSYNC"),
    vendor(0x1038, "SteelSeries", "SteelSeries GG"),
    vendor(0x2516, "Cooler Master", "MasterPlus+"),
    vendor(0x1E71, "NZXT", "NZXT CAM"),
    vendor(0x0951, "HyperX", "HyperX NGENUITY"),
    vendor(0x03F0, "HyperX (HP)", "HyperX NGENUITY"),
    vendor(0x0CF2, "Lian Li", "L-Connect"),
    vendor(0x264A, "Thermaltake", "TT RGB Plus"),
    vendor(0x31E3, "Wooting", "Wootility"),
    vendor(0x3434, "Keychron", "QMK / VIA"),
    vendor(0x320F, "Glorious", "Glorious Core / QMK"),
    vendor(0x258A, "Sinowealth", "Redragon / Glorious / RK"),
    vendor(0x0C45, "Sonix / Redragon", "Redragon / Royal Kludge"),
    vendor(0x1E7D, "Roccat", "Roccat Swarm"),
];

pub fn vendor_by_id(vendor_id: u16) -> Option<&'static VendorInfo> {
    KNOWN_VENDORS.iter().find(|v| v.vendor_id == vendor_id)
}

pub fn vendor_name(vendor_id: u16) -> Option<&'static str> {
    vendor_by_id(vendor_id).map(|v| v.name)
}

/// Human-readable description of a detected device, using the vendor registry
/// when the USB vendor ID is known.
pub fn describe_hardware(hw: &DetectedHardware) -> String {
    let transport = transport_label(hw.transport);
    if let Some(name) = vendor_name(hw.vendor_id) {
        format!("{name} · {} · {} ({transport})", hw.product, hw.vid_pid())
    } else if !hw.manufacturer.is_empty() {
        format!("{} · {} ({transport})", hw.manufacturer, hw.product)
    } else {
        format!("{} ({transport})", hw.product)
    }
}

fn transport_label(transport: Transport) -> &'static str {
    transport.label()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_known_vendors() {
        assert_eq!(vendor_name(0x0B05), Some("ASUS"));
        assert_eq!(vendor_name(0x1462), Some("MSI"));
        assert_eq!(vendor_name(0x1458), Some("Gigabyte"));
        assert_eq!(vendor_name(0x1B1C), Some("Corsair"));
        assert_eq!(vendor_name(0x1532), Some("Razer"));
        assert_eq!(vendor_name(0x1234), None);
    }

    #[test]
    fn every_catalogued_vendor_is_monitor_only() {
        assert!(KNOWN_VENDORS.iter().all(|v| v.support == SupportLevel::MonitorOnly));
    }
}