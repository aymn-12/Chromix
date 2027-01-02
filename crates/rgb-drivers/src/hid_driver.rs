//! Documented HID protocol driver architecture and safe device registry.
//!
//! Device Safety guarantee:
//! A driver ONLY opens a real HID interface when:
//! 1. The device exposes a vendor-defined HID usage page (`0xFF00..=0xFFFF`).
//! 2. Its `(vendor_id, product_id)` matches an explicitly reviewed allowlist
//!    entry for a documented protocol.
//!
//! Standard mouse/keyboard endpoints (`UP 0x0001`) are never opened for writes.

use rgb_core::RgbColor;
use rgb_hal::{
    DetectedHardware, DeviceCapabilities, DeviceFormFactor, DeviceId, DeviceInfo, HalError,
    RgbDevice, Transport,
};

use crate::vendors::{
    AsusAuraDriver, CorsairHidDriver, GigabyteFusionDriver, LogitechLightsyncDriver,
    MsiMysticLightDriver, RazerChromaDriver,
};
use crate::vendors_ext::{
    AsrockPolychromeDriver, CoolerMasterDriver, HyperXDriver, LianLiUniHubDriver, NzxtHue2Driver,
    RoccatDriver, SinowealthDriver, SteelSeriesDriver, ThermaltakeDriver, WootingDriver,
};

/// Encodes an RGB frame into one or more documented HID output reports.
pub trait HidPacketEncoder: Send {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>);
}

/// Safe `RgbDevice` wrapper over a real `hidapi::HidDevice`.
pub struct HidRgbDevice<E: HidPacketEncoder> {
    info: DeviceInfo,
    device: hidapi::HidDevice,
    encoder: E,
    packet_buf: Vec<Vec<u8>>,
}

impl<E: HidPacketEncoder> HidRgbDevice<E> {
    pub fn new(info: DeviceInfo, device: hidapi::HidDevice, encoder: E) -> Self {
        Self {
            info,
            device,
            encoder,
            packet_buf: Vec::with_capacity(4),
        }
    }
}

impl<E: HidPacketEncoder> RgbDevice for HidRgbDevice<E> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn write_frame(&mut self, colors: &[RgbColor]) -> Result<(), HalError> {
        if colors.len() != self.info.led_count {
            return Err(HalError::FrameSizeMismatch {
                expected: self.info.led_count,
                got: colors.len(),
            });
        }
        self.packet_buf.clear();
        self.encoder.encode_frame(colors, &mut self.packet_buf);
        for packet in &self.packet_buf {
            self.device
                .write(packet)
                .map_err(|err| HalError::Transport(err.to_string()))?;
        }
        Ok(())
    }
}

/// Trait implemented by every documented vendor protocol driver.
pub trait ProtocolDriver: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn matches(&self, hw: &DetectedHardware) -> bool;
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError>;
}

/// Documented QMK / OpenRGB Raw HID protocol encoder (`UP 0xFF60, U 0x0061`).
///
/// Each 65-byte HID report starts with report ID `0x00`, command `0x04`
/// (direct RGB matrix chunk), starting LED index, LED count in chunk, followed
/// by packed `(R, G, B)` triples (up to 20 LEDs per packet).
pub struct QmkOpenRgbEncoder;

impl QmkOpenRgbEncoder {
    pub const USAGE_PAGE: u16 = 0xFF60;
    pub const USAGE: u16 = 0x0061;
    pub const REPORT_LEN: usize = 65;
    pub const MAX_LEDS_PER_PACKET: usize = 20;
    pub const CMD_DIRECT_SET_LEDS: u8 = 0x04;
}

impl HidPacketEncoder for QmkOpenRgbEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        for (chunk_idx, chunk) in colors.chunks(Self::MAX_LEDS_PER_PACKET).enumerate() {
            let mut report = vec![0u8; Self::REPORT_LEN];
            report[0] = 0x00; // HID report ID
            report[1] = Self::CMD_DIRECT_SET_LEDS;
            report[2] = (chunk_idx * Self::MAX_LEDS_PER_PACKET) as u8;
            report[3] = chunk.len() as u8;
            for (i, c) in chunk.iter().enumerate() {
                let offset = 4 + i * 3;
                report[offset] = c.r;
                report[offset + 1] = c.g;
                report[offset + 2] = c.b;
            }
            out_packets.push(report);
        }
    }
}

/// Reviewed QMK/OpenRGB-compatible devices (VID, PID, friendly name, LED count).
const QMK_OPENRGB_ALLOWLIST: &[(u16, u16, &str, usize)] = &[
    // Example documented QMK/OpenRGB community keyboards (only matched when
    // the exact VID, PID, and Raw HID usage page 0xFF60/0x0061 are present).
    (0x320F, 0x5044, "Glorious GMMK Pro (QMK OpenRGB)", 84),
    (0x3434, 0x0100, "Keychron Q1 (QMK OpenRGB)", 82),
];

pub struct QmkOpenRgbDriver;

impl ProtocolDriver for QmkOpenRgbDriver {
    fn id(&self) -> &'static str {
        "qmk-openrgb-hid"
    }

    fn name(&self) -> &'static str {
        "QMK OpenRGB Raw HID"
    }

    fn matches(&self, hw: &DetectedHardware) -> bool {
        hw.transport == Transport::Hid
            && hw.usage_page == Some(QmkOpenRgbEncoder::USAGE_PAGE)
            && hw.usage == Some(QmkOpenRgbEncoder::USAGE)
            && QMK_OPENRGB_ALLOWLIST
                .iter()
                .any(|(vid, pid, _, _)| *vid == hw.vendor_id && *pid == hw.product_id)
    }

    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let Some(&(_, _, label, led_count)) = QMK_OPENRGB_ALLOWLIST
            .iter()
            .find(|(vid, pid, _, _)| *vid == hw.vendor_id && *pid == hw.product_id)
        else {
            return Err(HalError::NotWritable(hw.vid_pid()));
        };

        let api = hidapi::HidApi::new().map_err(|e| HalError::Transport(e.to_string()))?;
        let target = api
            .device_list()
            .find(|info| {
                info.vendor_id() == hw.vendor_id
                    && info.product_id() == hw.product_id
                    && info.usage_page() == QmkOpenRgbEncoder::USAGE_PAGE
                    && info.usage() == QmkOpenRgbEncoder::USAGE
            })
            .ok_or_else(|| HalError::Transport(format!("HID interface disappeared for {}", hw.vid_pid())))?;

        let handle = target
            .open_device(&api)
            .map_err(|e| HalError::Transport(e.to_string()))?;

        let info = DeviceInfo {
            id: DeviceId(format!("hid:{}:{:04X}", hw.vid_pid(), QmkOpenRgbEncoder::USAGE_PAGE)),
            name: label.to_string(),
            vendor: "QMK OpenRGB".to_string(),
            transport: Transport::Hid,
            led_count,
            writable: true,
            form_factor: DeviceFormFactor::Keyboard,
            capabilities: DeviceCapabilities::addressable(),
        };

        Ok(Box::new(HidRgbDevice::new(info, handle, QmkOpenRgbEncoder)))
    }
}

/// Central registry of reviewed protocol drivers.
pub struct DriverRegistry {
    drivers: Vec<Box<dyn ProtocolDriver>>,
}

impl Default for DriverRegistry {
    fn default() -> Self {
        Self {
            drivers: vec![
                Box::new(QmkOpenRgbDriver),
                Box::new(AsusAuraDriver),
                Box::new(MsiMysticLightDriver),
                Box::new(GigabyteFusionDriver),
                Box::new(CorsairHidDriver),
                Box::new(RazerChromaDriver),
                Box::new(LogitechLightsyncDriver),
                Box::new(SteelSeriesDriver),
                Box::new(HyperXDriver),
                Box::new(AsrockPolychromeDriver),
                Box::new(CoolerMasterDriver),
                Box::new(NzxtHue2Driver),
                Box::new(LianLiUniHubDriver),
                Box::new(ThermaltakeDriver),
                Box::new(WootingDriver),
                Box::new(SinowealthDriver),
                Box::new(RoccatDriver),
            ],
        }
    }
}

impl DriverRegistry {
    /// Names of all registered reviewed protocol drivers.
    pub fn driver_names(&self) -> Vec<&'static str> {
        self.drivers.iter().map(|d| d.name()).collect()
    }
    /// Open every connected hardware interface that matches a reviewed driver.
    /// Never opens or writes to unmatched or non-vendor HID endpoints.
    pub fn probe_writable_devices(&self, hardware: &[DetectedHardware]) -> Vec<Box<dyn RgbDevice>> {
        let mut opened = Vec::new();
        for hw in hardware {
            if !hw.is_vendor_hid() {
                continue;
            }
            for driver in &self.drivers {
                if !driver.matches(hw) {
                    continue;
                }
                match driver.open(hw) {
                    Ok(dev) => {
                        tracing::info!(
                            "Opened real RGB device via {}: {} ({})",
                            driver.id(),
                            dev.info().name,
                            hw.vid_pid()
                        );
                        opened.push(dev);
                    }
                    Err(err) => {
                        tracing::warn!(
                            "Driver {} matched {} but could not open it: {err}",
                            driver.id(),
                            hw.vid_pid()
                        );
                    }
                }
            }
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qmk_encoder_packs_rgb_chunks_into_65_byte_reports() {
        let encoder = QmkOpenRgbEncoder;
        let colors = vec![
            RgbColor::new(255, 10, 20),
            RgbColor::new(30, 40, 50),
        ];
        let mut packets = Vec::new();
        encoder.encode_frame(&colors, &mut packets);

        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].len(), QmkOpenRgbEncoder::REPORT_LEN);
        assert_eq!(packets[0][0], 0x00);
        assert_eq!(packets[0][1], QmkOpenRgbEncoder::CMD_DIRECT_SET_LEDS);
        assert_eq!(packets[0][2], 0);
        assert_eq!(packets[0][3], 2);
        assert_eq!(&packets[0][4..10], &[255, 10, 20, 30, 40, 50]);
    }

    #[test]
    fn generic_mouse_is_never_matched_by_any_writable_driver() {
        let mouse = DetectedHardware {
            transport: Transport::Hid,
            vendor_id: 0x0000,
            product_id: 0x3825,
            product: "USB OPTICAL MOUSE".into(),
            manufacturer: String::new(),
            interface_number: Some(0),
            usage_page: Some(0x0001),
            usage: Some(0x0002),
        };
        let registry = DriverRegistry::default();
        assert!(registry.probe_writable_devices(&[mouse]).is_empty());
    }
}
