//! Documented vendor HID protocol encoders and allowlisted drivers.
//!
//! Each encoder implements the open-source documented packet format for its
//! vendor family (ASUS Aura USB, MSI Mystic Light, Gigabyte RGB Fusion 2.0,
//! Corsair HID, Razer Chroma, Logitech G LIGHTSYNC).
//!
//! Device Safety:
//! Every driver requires BOTH a vendor-defined HID usage page (`0xFF00..=0xFFFF`)
//! AND an explicit `(vendor_id, product_id)` match before opening any device.

use rgb_core::RgbColor;
use rgb_hal::{
    DetectedHardware, DeviceCapabilities, DeviceFormFactor, DeviceId, DeviceInfo, HalError,
    RgbDevice, Transport,
};

use crate::hid_driver::{HidPacketEncoder, HidRgbDevice, ProtocolDriver};

#[derive(Clone, Copy)]
pub(crate) struct DeviceEntry {
    pub vid: u16,
    pub pid: u16,
    pub name: &'static str,
    pub led_count: usize,
    pub form_factor: DeviceFormFactor,
    pub capabilities: DeviceCapabilities,
    pub usage_page: Option<u16>,
}

pub(crate) fn open_allowlisted_hid<E: HidPacketEncoder + 'static>(
    vendor_name: &'static str,
    driver_prefix: &'static str,
    hw: &DetectedHardware,
    entry: DeviceEntry,
    encoder: E,
) -> Result<Box<dyn RgbDevice>, HalError> {
    let api = hidapi::HidApi::new().map_err(|e| HalError::Transport(e.to_string()))?;
    let target = api
        .device_list()
        .find(|info| {
            info.vendor_id() == hw.vendor_id
                && info.product_id() == hw.product_id
                && (0xFF00..=0xFFFF).contains(&info.usage_page())
                && entry
                    .usage_page
                    .is_none_or(|up| info.usage_page() == up)
        })
        .ok_or_else(|| {
            HalError::Transport(format!("vendor HID interface unavailable for {}", hw.vid_pid()))
        })?;

    let handle = target
        .open_device(&api)
        .map_err(|e| HalError::Transport(e.to_string()))?;

    let info = DeviceInfo {
        id: DeviceId(format!("{driver_prefix}:{}", hw.vid_pid())),
        name: entry.name.to_string(),
        vendor: vendor_name.to_string(),
        transport: Transport::Hid,
        led_count: entry.led_count,
        writable: true,
        form_factor: entry.form_factor,
        capabilities: entry.capabilities,
    };

    Ok(Box::new(HidRgbDevice::new(info, handle, encoder)))
}

pub(crate) fn match_allowlist(hw: &DetectedHardware, table: &[DeviceEntry]) -> Option<DeviceEntry> {
    if hw.transport != Transport::Hid || !hw.is_vendor_hid() {
        return None;
    }
    table
        .iter()
        .copied()
        .find(|e| {
            e.vid == hw.vendor_id
                && e.pid == hw.product_id
                && e.usage_page.is_none_or(|up| hw.usage_page == Some(up))
        })
}

// ---------------------------------------------------------------------------
// 1. ASUS Aura USB Direct HID (0x0B05)
// ---------------------------------------------------------------------------

pub struct AsusAuraEncoder;

impl AsusAuraEncoder {
    pub const REPORT_LEN: usize = 65;
    pub const REPORT_ID: u8 = 0xEC;
    pub const CMD_DIRECT: u8 = 0x40;
    pub const MAX_LEDS_PER_PACKET: usize = 20;
}

impl HidPacketEncoder for AsusAuraEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let total = colors.len();
        for (chunk_idx, chunk) in colors.chunks(Self::MAX_LEDS_PER_PACKET).enumerate() {
            let start = chunk_idx * Self::MAX_LEDS_PER_PACKET;
            let is_last = start + chunk.len() >= total;
            let mut pkt = vec![0u8; Self::REPORT_LEN];
            pkt[0] = Self::REPORT_ID;
            pkt[1] = Self::CMD_DIRECT;
            pkt[2] = if is_last { 0x80 } else { 0x00 }; // bit 7 = apply/commit
            pkt[3] = start as u8;
            pkt[4] = chunk.len() as u8;
            for (i, c) in chunk.iter().enumerate() {
                let off = 5 + i * 3;
                pkt[off] = c.r;
                pkt[off + 1] = c.g;
                pkt[off + 2] = c.b;
            }
            out_packets.push(pkt);
        }
    }
}

const ASUS_AURA_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x0B05,
        pid: 0x18F3,
        name: "ASUS Aura Motherboard Controller",
        led_count: 16,
        form_factor: DeviceFormFactor::Motherboard,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: Some(0xFF72),
    },
    DeviceEntry {
        vid: 0x0B05,
        pid: 0x1939,
        name: "ASUS Aura LED Controller",
        led_count: 24,
        form_factor: DeviceFormFactor::Motherboard,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: Some(0xFF72),
    },
];

pub struct AsusAuraDriver;

impl ProtocolDriver for AsusAuraDriver {
    fn id(&self) -> &'static str {
        "asus-aura-usb"
    }
    fn name(&self) -> &'static str {
        "ASUS Aura USB HID"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, ASUS_AURA_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, ASUS_AURA_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("ASUS", self.id(), hw, entry, AsusAuraEncoder)
    }
}

// ---------------------------------------------------------------------------
// 2. MSI Mystic Light USB HID (0x1462)
// ---------------------------------------------------------------------------

pub struct MsiMysticLightEncoder;

impl MsiMysticLightEncoder {
    pub const REPORT_LEN: usize = 64;
    pub const REPORT_ID: u8 = 0x52;
}

impl HidPacketEncoder for MsiMysticLightEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; Self::REPORT_LEN];
        pkt[0] = Self::REPORT_ID;
        pkt[1] = 0x01; // static/direct mode
        pkt[2] = c.r;
        pkt[3] = c.g;
        pkt[4] = c.b;
        pkt[5] = 0x28; // full brightness step
        out_packets.push(pkt);
    }
}

const MSI_MYSTIC_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x1462,
    pid: 0x7C37,
    name: "MSI Mystic Light Controller",
    led_count: 1,
    form_factor: DeviceFormFactor::Motherboard,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: None,
}];

pub struct MsiMysticLightDriver;

impl ProtocolDriver for MsiMysticLightDriver {
    fn id(&self) -> &'static str {
        "msi-mystic-light"
    }
    fn name(&self) -> &'static str {
        "MSI Mystic Light HID"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, MSI_MYSTIC_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, MSI_MYSTIC_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("MSI", self.id(), hw, entry, MsiMysticLightEncoder)
    }
}

// ---------------------------------------------------------------------------
// 3. Gigabyte RGB Fusion 2.0 USB HID (IT8297 - 0x048D)
// ---------------------------------------------------------------------------

pub struct GigabyteFusionEncoder;

impl GigabyteFusionEncoder {
    pub const REPORT_LEN: usize = 64;
    pub const REPORT_ID: u8 = 0xCC;
    pub const CMD_ZONE_STATIC: u8 = 0x20;
}

impl HidPacketEncoder for GigabyteFusionEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; Self::REPORT_LEN];
        pkt[0] = Self::REPORT_ID;
        pkt[1] = Self::CMD_ZONE_STATIC;
        pkt[2] = 0x01; // zone bitmask
        pkt[11] = 0x01; // static mode
        pkt[12] = 100; // max brightness
        pkt[14] = c.b; // IT8297 BGR order
        pkt[15] = c.g;
        pkt[16] = c.r;
        out_packets.push(pkt);
    }
}

const GIGABYTE_FUSION_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x048D,
    pid: 0x8297,
    name: "Gigabyte RGB Fusion 2.0 (IT8297)",
    led_count: 1,
    form_factor: DeviceFormFactor::Motherboard,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: Some(0xFF89),
}];

pub struct GigabyteFusionDriver;

impl ProtocolDriver for GigabyteFusionDriver {
    fn id(&self) -> &'static str {
        "gigabyte-rgb-fusion2"
    }
    fn name(&self) -> &'static str {
        "Gigabyte RGB Fusion 2.0 HID"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, GIGABYTE_FUSION_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, GIGABYTE_FUSION_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Gigabyte", self.id(), hw, entry, GigabyteFusionEncoder)
    }
}

// ---------------------------------------------------------------------------
// 4. Corsair Direct HID (0x1B1C)
// ---------------------------------------------------------------------------

pub struct CorsairHidEncoder;

impl CorsairHidEncoder {
    pub const REPORT_LEN: usize = 65;
    pub const CMD_WRITE_CHANNEL: u8 = 0x32;
    pub const CMD_COMMIT: u8 = 0x33;
}

impl HidPacketEncoder for CorsairHidEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let count = colors.len().min(50);
        // Planar R, G, B channel packets followed by commit.
        for (channel_idx, extract) in [
            (0u8, (|c: RgbColor| c.r) as fn(RgbColor) -> u8),
            (1u8, (|c: RgbColor| c.g) as fn(RgbColor) -> u8),
            (2u8, (|c: RgbColor| c.b) as fn(RgbColor) -> u8),
        ] {
            let mut pkt = vec![0u8; Self::REPORT_LEN];
            pkt[0] = 0x00;
            pkt[1] = Self::CMD_WRITE_CHANNEL;
            pkt[2] = 0x00; // LED channel 0
            pkt[3] = 0x00; // start offset
            pkt[4] = count as u8;
            pkt[5] = channel_idx;
            for (i, &c) in colors.iter().take(count).enumerate() {
                pkt[6 + i] = extract(c);
            }
            out_packets.push(pkt);
        }

        let mut commit = vec![0u8; Self::REPORT_LEN];
        commit[0] = 0x00;
        commit[1] = Self::CMD_COMMIT;
        commit[2] = 0xFF;
        out_packets.push(commit);
    }
}

const CORSAIR_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x1B1C,
        pid: 0x0C0B,
        name: "Corsair Lighting Node PRO",
        led_count: 24,
        form_factor: DeviceFormFactor::Strip,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x1B1C,
        pid: 0x0C1A,
        name: "Corsair Lighting Node CORE",
        led_count: 24,
        form_factor: DeviceFormFactor::Fan,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x1B1C,
        pid: 0x0C10,
        name: "Corsair Commander PRO",
        led_count: 24,
        form_factor: DeviceFormFactor::Fan,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: Some(0xFF00),
    },
];

pub struct CorsairHidDriver;

impl ProtocolDriver for CorsairHidDriver {
    fn id(&self) -> &'static str {
        "corsair-hid"
    }
    fn name(&self) -> &'static str {
        "Corsair Lighting Node HID"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, CORSAIR_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, CORSAIR_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Corsair", self.id(), hw, entry, CorsairHidEncoder)
    }
}

// ---------------------------------------------------------------------------
// 5. Razer Chroma HID (0x1532) — 90-byte report with XOR checksum
// ---------------------------------------------------------------------------

pub struct RazerChromaEncoder;

impl RazerChromaEncoder {
    pub const REPORT_LEN: usize = 91; // 1 report ID + 90 Razer payload bytes

    pub fn compute_crc(payload: &[u8]) -> u8 {
        payload[2..88].iter().fold(0u8, |acc, &b| acc ^ b)
    }
}

impl HidPacketEncoder for RazerChromaEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; Self::REPORT_LEN];
        let payload = &mut pkt[1..91];
        payload[0] = 0x00; // status: new command
        payload[1] = 0x1F; // transaction id
        payload[5] = 0x09; // data size
        payload[6] = 0x0F; // command class: extended matrix
        payload[7] = 0x02; // command id: set effect
        payload[8] = 0x01; // varstore: active
        payload[9] = 0x00; // LED id: zero/all
        payload[10] = 0x01; // effect: static
        payload[13] = 0x01; // 1 color
        payload[14] = c.r;
        payload[15] = c.g;
        payload[16] = c.b;
        payload[88] = Self::compute_crc(payload);
        out_packets.push(pkt);
    }
}

const RAZER_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x1532,
        pid: 0x0084,
        name: "Razer DeathAdder V2",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x1532,
        pid: 0x0078,
        name: "Razer Viper",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x1532,
        pid: 0x008A,
        name: "Razer Viper Mini",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
];

pub struct RazerChromaDriver;

impl ProtocolDriver for RazerChromaDriver {
    fn id(&self) -> &'static str {
        "razer-chroma-hid"
    }
    fn name(&self) -> &'static str {
        "Razer Chroma HID"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, RAZER_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, RAZER_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Razer", self.id(), hw, entry, RazerChromaEncoder)
    }
}

// ---------------------------------------------------------------------------
// 6. Logitech G LIGHTSYNC HID++ 2.0 (0x046D)
// ---------------------------------------------------------------------------

pub struct LogitechLightsyncEncoder;

impl LogitechLightsyncEncoder {
    pub const REPORT_LEN: usize = 20;
    pub const REPORT_ID_LONG: u8 = 0x11;
}

impl HidPacketEncoder for LogitechLightsyncEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; Self::REPORT_LEN];
        pkt[0] = Self::REPORT_ID_LONG;
        pkt[1] = 0xFF; // device index (wired)
        pkt[2] = 0x0E; // RGB effects feature index
        pkt[3] = 0x3B; // setLedEffect function
        pkt[4] = 0x00; // zone 0
        pkt[5] = 0x01; // fixed color mode
        pkt[6] = c.r;
        pkt[7] = c.g;
        pkt[8] = c.b;
        out_packets.push(pkt);
    }
}

const LOGITECH_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x046D,
        pid: 0xC08B,
        name: "Logitech G502 HERO LIGHTSYNC",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x046D,
        pid: 0xC092,
        name: "Logitech G203 LIGHTSYNC",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
    DeviceEntry {
        vid: 0x046D,
        pid: 0xC084,
        name: "Logitech G203 Prodigy",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: Some(0xFF00),
    },
];

pub struct LogitechLightsyncDriver;

impl ProtocolDriver for LogitechLightsyncDriver {
    fn id(&self) -> &'static str {
        "logitech-lightsync"
    }
    fn name(&self) -> &'static str {
        "Logitech G LIGHTSYNC HID++"
    }
    fn matches(&self, hw: &DetectedHardware) -> bool {
        match_allowlist(hw, LOGITECH_DEVICES).is_some()
    }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, LOGITECH_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Logitech", self.id(), hw, entry, LogitechLightsyncEncoder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asus_aura_encoder_sets_commit_flag_on_final_chunk() {
        let colors = vec![RgbColor::new(10, 20, 30); 25];
        let mut packets = Vec::new();
        AsusAuraEncoder.encode_frame(&colors, &mut packets);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0][0], AsusAuraEncoder::REPORT_ID);
        assert_eq!(packets[0][2], 0x00);
        assert_eq!(packets[1][2], 0x80);
        assert_eq!(packets[1][4], 5);
    }

    #[test]
    fn razer_chroma_encoder_computes_valid_xor_checksum() {
        let mut packets = Vec::new();
        RazerChromaEncoder.encode_frame(&[RgbColor::new(0xAA, 0x55, 0x11)], &mut packets);
        assert_eq!(packets.len(), 1);
        let payload = &packets[0][1..91];
        assert_eq!(payload[14..17], [0xAA, 0x55, 0x11]);
        assert_eq!(payload[88], RazerChromaEncoder::compute_crc(payload));
    }

    #[test]
    fn gigabyte_msi_corsair_logitech_encoders_emit_expected_headers() {
        let sample = [RgbColor::new(0x12, 0x34, 0x56)];
        let mut pkts = Vec::new();

        GigabyteFusionEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts[0][0], 0xCC);
        assert_eq!(&pkts[0][14..17], &[0x56, 0x34, 0x12]); // BGR

        pkts.clear();
        MsiMysticLightEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts[0][0], 0x52);
        assert_eq!(&pkts[0][2..5], &[0x12, 0x34, 0x56]);

        pkts.clear();
        CorsairHidEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts.len(), 4); // R, G, B + commit
        assert_eq!(pkts[3][1], CorsairHidEncoder::CMD_COMMIT);

        pkts.clear();
        LogitechLightsyncEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts[0][0], LogitechLightsyncEncoder::REPORT_ID_LONG);
        assert_eq!(&pkts[0][6..9], &[0x12, 0x34, 0x56]);
    }
}
