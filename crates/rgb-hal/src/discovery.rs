use serde::{Deserialize, Serialize};

use crate::device::Transport;

/// High-level device category inferred from standard USB HID Usage Tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareKind {
    Mouse,
    Keyboard,
    Controller,
    VendorControl,
    Other,
}

impl HardwareKind {
    pub fn label(self) -> &'static str {
        match self {
            HardwareKind::Mouse => "MOUSE",
            HardwareKind::Keyboard => "KEYBOARD",
            HardwareKind::Controller => "CONTROLLER",
            HardwareKind::VendorControl => "VENDOR HID",
            HardwareKind::Other => "SYSTEM / BUS",
        }
    }

    pub fn is_peripheral(self) -> bool {
        matches!(
            self,
            HardwareKind::Mouse | HardwareKind::Keyboard | HardwareKind::Controller
        )
    }
}

/// A HID or USB device interface found on the bus.
///
/// Scanning is strictly read-only: devices are enumerated but never opened
/// for writing and no vendor command is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedHardware {
    pub transport: Transport,
    pub vendor_id: u16,
    pub product_id: u16,
    pub product: String,
    pub manufacturer: String,
    /// USB/HID interface number when reported by the OS.
    pub interface_number: Option<i32>,
    /// HID Usage Page (`0xFF00..=0xFFFF` indicates a vendor-defined control interface).
    pub usage_page: Option<u16>,
    /// HID Usage ID within `usage_page`.
    pub usage: Option<u16>,
}

impl DetectedHardware {
    pub fn vid_pid(&self) -> String {
        format!("{:04X}:{:04X}", self.vendor_id, self.product_id)
    }

    /// Returns `true` when this HID interface exposes a vendor-defined usage page
    /// (`0xFF00..=0xFFFF`), which is typically where RGB control protocols live.
    pub fn is_vendor_hid(&self) -> bool {
        matches!(self.usage_page, Some(0xFF00..=0xFFFF))
    }

    /// Infer the device category from standard HID Usage Page / Usage IDs.
    pub fn kind(&self) -> HardwareKind {
        if self.is_vendor_hid() {
            return HardwareKind::VendorControl;
        }
        match (self.usage_page, self.usage) {
            (Some(0x0001), Some(0x0002)) => HardwareKind::Mouse,
            (Some(0x0001), Some(0x0006)) => HardwareKind::Keyboard,
            (Some(0x0001), Some(0x0004 | 0x0005)) => HardwareKind::Controller,
            _ => HardwareKind::Other,
        }
    }

    /// Human-readable explanation of whether this interface can accept RGB commands.
    pub fn capability_note(&self) -> &'static str {
        match self.kind() {
            HardwareKind::VendorControl => "Vendor HID control interface (monitor-only until driver added)",
            HardwareKind::Mouse => "Standard HID Mouse (no vendor RGB control interface on this endpoint)",
            HardwareKind::Keyboard => "Standard HID Keyboard (no vendor RGB control interface on this endpoint)",
            HardwareKind::Controller => "Standard HID Controller (read-only)",
            HardwareKind::Other => "System / bus interface (read-only)",
        }
    }

    /// Short read-only HID/USB descriptor summary for the inspector UI.
    pub fn descriptor_summary(&self) -> String {
        match (self.interface_number, self.usage_page, self.usage) {
            (Some(iface), Some(up), Some(u)) => {
                format!("IF {iface} · UP 0x{up:04X} · U 0x{u:04X}")
            }
            (None, Some(up), Some(u)) => format!("UP 0x{up:04X} · U 0x{u:04X}"),
            (Some(iface), _, _) => format!("IF {iface}"),
            _ => self.transport.label().to_string(),
        }
    }
}

/// Enumerate HID and USB devices (read-only).
///
/// Never fails: an unavailable transport is logged and simply contributes no
/// entries. HID identities are preferred; USB entries that duplicate the same
/// vendor/product pair are merged into the HID entry.
pub fn scan_hardware() -> Vec<DetectedHardware> {
    let mut found = scan_hid();
    for usb in scan_usb() {
        let duplicate = found
            .iter()
            .any(|d| d.vendor_id == usb.vendor_id && d.product_id == usb.product_id);
        if !duplicate {
            found.push(usb);
        }
    }
    found.sort_by(|a, b| {
        a.vendor_id
            .cmp(&b.vendor_id)
            .then(a.product_id.cmp(&b.product_id))
            .then(a.interface_number.cmp(&b.interface_number))
            .then(a.usage_page.cmp(&b.usage_page))
            .then_with(|| a.product.cmp(&b.product))
    });
    found
}

fn scan_hid() -> Vec<DetectedHardware> {
    let api = match hidapi::HidApi::new() {
        Ok(api) => api,
        Err(err) => {
            tracing::warn!("HID enumeration unavailable: {err}");
            return Vec::new();
        }
    };

    let mut out: Vec<DetectedHardware> = Vec::new();
    for info in api.device_list() {
        let product = info.product_string().unwrap_or("").trim().to_string();
        let manufacturer = info.manufacturer_string().unwrap_or("").trim().to_string();
        let iface = (info.interface_number() >= 0).then_some(info.interface_number());
        let usage_page = (info.usage_page() != 0).then_some(info.usage_page());
        let usage = (info.usage() != 0).then_some(info.usage());

        // Preserve distinct HID interfaces and usage pages so vendor-defined
        // RGB control interfaces (0xFF00..=0xFFFF) are never hidden behind the
        // primary mouse/keyboard interface.
        let duplicate = out.iter().any(|d| {
            d.vendor_id == info.vendor_id()
                && d.product_id == info.product_id()
                && d.interface_number == iface
                && d.usage_page == usage_page
                && d.usage == usage
        });
        if duplicate {
            continue;
        }

        out.push(DetectedHardware {
            transport: Transport::Hid,
            vendor_id: info.vendor_id(),
            product_id: info.product_id(),
            product: if product.is_empty() {
                "Unknown HID device".to_string()
            } else {
                product
            },
            manufacturer,
            interface_number: iface,
            usage_page,
            usage,
        });
    }
    out
}

fn scan_usb() -> Vec<DetectedHardware> {
    let devices = match rusb::devices() {
        Ok(devices) => devices,
        Err(err) => {
            tracing::warn!("USB enumeration unavailable: {err}");
            return Vec::new();
        }
    };

    let mut out: Vec<DetectedHardware> = Vec::new();
    for device in devices.iter() {
        let desc = match device.device_descriptor() {
            Ok(desc) => desc,
            Err(err) => {
                tracing::debug!("Skipping USB device without readable descriptor: {err}");
                continue;
            }
        };
        let (vid, pid) = (desc.vendor_id(), desc.product_id());
        if vid == 0 && pid == 0 {
            continue;
        }
        if out.iter().any(|d| d.vendor_id == vid && d.product_id == pid) {
            continue;
        }
        out.push(DetectedHardware {
            transport: Transport::Usb,
            vendor_id: vid,
            product_id: pid,
            product: format!("USB device {vid:04X}:{pid:04X}"),
            manufacturer: String::new(),
            interface_number: None,
            usage_page: None,
            usage: None,
        });
    }
    out
}

/// A physical device aggregated from all of its HID/USB interfaces, formatted
/// with a human-friendly name and plain-language RGB capability status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub display_name: String,
    pub category: HardwareKind,
    pub transport: Transport,
    pub interface_count: usize,
    pub has_vendor_hid: bool,
    pub vendor_usage_pages: Vec<u16>,
    pub status_label: String,
    pub status_detail: String,
}

impl PhysicalDevice {
    pub fn vid_pid(&self) -> String {
        format!("{:04X}:{:04X}", self.vendor_id, self.product_id)
    }
}

/// Group raw HID/USB bus entries by physical `(vendor_id, product_id)` into
/// clean user-facing device cards.
pub fn group_physical_devices(entries: &[DetectedHardware]) -> Vec<PhysicalDevice> {
    let mut grouped: Vec<(u16, u16, Vec<&DetectedHardware>)> = Vec::new();
    for hw in entries {
        if let Some((_, _, list)) = grouped
            .iter_mut()
            .find(|(vid, pid, _)| *vid == hw.vendor_id && *pid == hw.product_id)
        {
            list.push(hw);
        } else {
            grouped.push((hw.vendor_id, hw.product_id, vec![hw]));
        }
    }

    let mut out: Vec<PhysicalDevice> = grouped
        .into_iter()
        .map(|(vid, pid, list)| build_physical_device(vid, pid, &list))
        .collect();

    out.sort_by_key(|d| {
        let rank = if d.has_vendor_hid && d.category.is_peripheral() {
            0u8
        } else if d.category.is_peripheral() {
            1u8
        } else if d.has_vendor_hid {
            2u8
        } else {
            3u8
        };
        (rank, d.display_name.clone())
    });
    out
}

fn build_physical_device(
    vendor_id: u16,
    product_id: u16,
    entries: &[&DetectedHardware],
) -> PhysicalDevice {
    let is_internal_touchpad = is_internal_i2c_or_touchpad(vendor_id, entries);
    let has_vendor_hid = !is_internal_touchpad && entries.iter().any(|e| e.is_vendor_hid());
    let mut vendor_usage_pages: Vec<u16> = entries
        .iter()
        .filter_map(|e| e.usage_page.filter(|up| (0xFF00..=0xFFFF).contains(up)))
        .collect();
    vendor_usage_pages.sort_unstable();
    vendor_usage_pages.dedup();

    let category = if is_internal_touchpad {
        HardwareKind::Other
    } else if entries.iter().any(|e| e.kind() == HardwareKind::Mouse) {
        HardwareKind::Mouse
    } else if entries.iter().any(|e| e.kind() == HardwareKind::Keyboard) {
        HardwareKind::Keyboard
    } else if entries.iter().any(|e| e.kind() == HardwareKind::Controller) {
        HardwareKind::Controller
    } else if has_vendor_hid {
        HardwareKind::VendorControl
    } else {
        HardwareKind::Other
    };

    let transport = entries
        .iter()
        .find(|e| e.transport == Transport::Hid)
        .map(|e| e.transport)
        .unwrap_or_else(|| entries.first().map(|e| e.transport).unwrap_or(Transport::Usb));

    let raw_product = entries
        .iter()
        .map(|e| e.product.trim())
        .find(|p| !p.is_empty() && !p.eq_ignore_ascii_case("Unknown HID device") && !p.starts_with("USB device "))
        .unwrap_or("");

    let raw_mfr = entries
        .iter()
        .map(|e| e.manufacturer.trim())
        .find(|m| !m.is_empty() && !m.eq_ignore_ascii_case("(Standard system devices)"))
        .unwrap_or("");

    let display_name = if is_internal_touchpad {
        "Built-in Laptop Touchpad".to_string()
    } else {
        friendly_device_name(raw_mfr, raw_product, category, vendor_id, product_id)
    };

    let (status_label, status_detail) = if is_internal_touchpad {
        (
            "Internal Touchpad".to_string(),
            "Laptop I2C touchpad (vendor HID channel is for gestures/firmware, not RGB).".to_string(),
        )
    } else if has_vendor_hid {
        (
            "Vendor HID Interface".to_string(),
            "Exposes a vendor HID channel; may support a documented RGB protocol driver.".to_string(),
        )
    } else if category.is_peripheral() {
        (
            "Hardware RGB Only".to_string(),
            "Standard USB peripheral without a software RGB control channel.".to_string(),
        )
    } else {
        (
            "System Device".to_string(),
            "Internal system or bus controller (read-only).".to_string(),
        )
    };

    PhysicalDevice {
        vendor_id,
        product_id,
        display_name,
        category,
        transport,
        interface_count: entries.len(),
        has_vendor_hid,
        vendor_usage_pages,
        status_label,
        status_detail,
    }
}

fn is_internal_i2c_or_touchpad(vendor_id: u16, entries: &[&DetectedHardware]) -> bool {
    // Known laptop precision touchpad controllers (AlpsAlpine, Synaptics, ELAN, Goodix).
    const TOUCHPAD_VENDORS: &[u16] = &[0x044E, 0x06CB, 0x04F3, 0x27C6];
    if TOUCHPAD_VENDORS.contains(&vendor_id) {
        return true;
    }
    entries.iter().any(|e| {
        let p = e.product.to_ascii_lowercase();
        let m = e.manufacturer.to_ascii_lowercase();
        p.contains("hidi2c") || p.contains("touchpad") || m.contains("alps") || m.contains("synaptics")
    })
}

fn friendly_device_name(
    manufacturer: &str,
    product: &str,
    category: HardwareKind,
    vid: u16,
    pid: u16,
) -> String {
    if !product.is_empty() {
        let cleaned = normalize_casing(product);
        if !manufacturer.is_empty()
            && !cleaned
                .to_ascii_lowercase()
                .contains(&manufacturer.to_ascii_lowercase())
        {
            return format!("{manufacturer} {cleaned}");
        }
        return cleaned;
    }

    let generic = match category {
        HardwareKind::Mouse => "Mouse / Touchpad",
        HardwareKind::Keyboard => "Keyboard",
        HardwareKind::Controller => "Game Controller",
        HardwareKind::VendorControl => "HID Controller",
        HardwareKind::Other => "USB Device",
    };

    if !manufacturer.is_empty() {
        format!("{manufacturer} {generic}")
    } else {
        format!("{generic} ({vid:04X}:{pid:04X})")
    }
}

fn normalize_casing(input: &str) -> String {
    // Convert shouting ALL-CAPS product strings like "USB OPTICAL MOUSE" to
    // readable Title Case while preserving acronyms like "USB", "HID", "RGB".
    let has_lower = input.chars().any(|c| c.is_ascii_lowercase());
    if has_lower {
        return input.to_string();
    }
    input
        .split_whitespace()
        .map(|word| {
            if matches!(word, "USB" | "HID" | "RGB" | "ARGB" | "LED" | "DPI" | "I2C") {
                word.to_string()
            } else {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => {
                        let mut s = first.to_uppercase().to_string();
                        s.push_str(&chars.as_str().to_lowercase());
                        s
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_vendor_defined_hid_usage_page() {
        let mouse_std = DetectedHardware {
            transport: Transport::Hid,
            vendor_id: 0x0000,
            product_id: 0x3825,
            product: "HID-compliant mouse".into(),
            manufacturer: String::new(),
            interface_number: Some(0),
            usage_page: Some(0x0001),
            usage: Some(0x0002),
        };
        assert!(!mouse_std.is_vendor_hid());
        assert_eq!(mouse_std.descriptor_summary(), "IF 0 · UP 0x0001 · U 0x0002");

        let vendor_rgb = DetectedHardware {
            usage_page: Some(0xFF00),
            usage: Some(0x0001),
            ..mouse_std
        };
        assert!(vendor_rgb.is_vendor_hid());
    }

    #[test]
    fn groups_duplicate_interfaces_and_formats_friendly_names() {
        let entries = vec![
            DetectedHardware {
                transport: Transport::Hid,
                vendor_id: 0x0000,
                product_id: 0x3825,
                product: "USB OPTICAL MOUSE".into(),
                manufacturer: "(Standard system devices)".into(),
                interface_number: Some(0),
                usage_page: Some(0x0001),
                usage: Some(0x0002),
            },
            DetectedHardware {
                transport: Transport::Hid,
                vendor_id: 0x044E,
                product_id: 0x120B,
                product: "HIDI2C Device".into(),
                manufacturer: "Microsoft".into(),
                interface_number: None,
                usage_page: Some(0x0001),
                usage: Some(0x0002),
            },
            DetectedHardware {
                transport: Transport::Hid,
                vendor_id: 0x044E,
                product_id: 0x120B,
                product: "HIDI2C Device".into(),
                manufacturer: "Microsoft".into(),
                interface_number: None,
                usage_page: Some(0xFF01),
                usage: Some(0x0001),
            },
        ];

        let grouped = group_physical_devices(&entries);
        assert_eq!(grouped.len(), 2);

        let mouse = grouped.iter().find(|d| d.product_id == 0x3825).expect("mouse");
        assert_eq!(mouse.display_name, "USB Optical Mouse");
        assert_eq!(mouse.status_label, "Hardware RGB Only");
        assert!(!mouse.has_vendor_hid);

        let i2c = grouped.iter().find(|d| d.product_id == 0x120B).expect("i2c");
        assert_eq!(i2c.interface_count, 2);
        assert_eq!(i2c.display_name, "Built-in Laptop Touchpad");
        assert_eq!(i2c.status_label, "Internal Touchpad");
        assert!(!i2c.has_vendor_hid);
    }
}