//! Extended vendor HID protocol drivers and WLED LAN UDP device support.
//!
//! Adds reviewed, allowlisted protocol families for SteelSeries, HyperX,
//! ASRock Polychrome, Cooler Master, NZXT, Lian Li, Thermaltake, Wooting,
//! Sinowealth/Redragon/Glorious, Roccat, plus WLED DRGB over local UDP.

use std::net::{SocketAddr, UdpSocket};

use rgb_core::RgbColor;
use rgb_hal::{
    DetectedHardware, DeviceCapabilities, DeviceFormFactor, DeviceId, DeviceInfo, HalError,
    RgbDevice, Transport,
};

use crate::hid_driver::{HidPacketEncoder, ProtocolDriver};
use crate::vendors::{DeviceEntry, match_allowlist, open_allowlisted_hid};

// ---------------------------------------------------------------------------
// 7. SteelSeries Rival / Apex HID (0x1038)
// ---------------------------------------------------------------------------

pub struct SteelSeriesEncoder;

impl HidPacketEncoder for SteelSeriesEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x05; // direct RGB color command
        pkt[2] = 0x00; // zone 0
        pkt[3] = c.r;
        pkt[4] = c.g;
        pkt[5] = c.b;
        out_packets.push(pkt);
    }
}

const STEELSERIES_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x1038,
        pid: 0x1824,
        name: "SteelSeries Rival 3",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
    DeviceEntry {
        vid: 0x1038,
        pid: 0x1729,
        name: "SteelSeries Rival 110",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
];

pub struct SteelSeriesDriver;

impl ProtocolDriver for SteelSeriesDriver {
    fn id(&self) -> &'static str { "steelseries-hid" }
    fn name(&self) -> &'static str { "SteelSeries HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, STEELSERIES_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, STEELSERIES_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("SteelSeries", self.id(), hw, entry, SteelSeriesEncoder)
    }
}

// ---------------------------------------------------------------------------
// 8. HyperX Alloy / Pulsefire HID (0x0951 / 0x03F0)
// ---------------------------------------------------------------------------

pub struct HyperXEncoder;

impl HidPacketEncoder for HyperXEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x04; // direct color set
        pkt[2] = 0xF2;
        pkt[3] = c.r;
        pkt[4] = c.g;
        pkt[5] = c.b;
        out_packets.push(pkt);
    }
}

const HYPERX_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x0951,
        pid: 0x16E5,
        name: "HyperX Alloy Origins",
        led_count: 1,
        form_factor: DeviceFormFactor::Keyboard,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
    DeviceEntry {
        vid: 0x03F0,
        pid: 0x0D8F,
        name: "HyperX Pulsefire Haste",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
];

pub struct HyperXDriver;

impl ProtocolDriver for HyperXDriver {
    fn id(&self) -> &'static str { "hyperx-hid" }
    fn name(&self) -> &'static str { "HyperX NGENUITY HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, HYPERX_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, HYPERX_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("HyperX", self.id(), hw, entry, HyperXEncoder)
    }
}

// ---------------------------------------------------------------------------
// 9. ASRock Polychrome USB HID (0x26CE)
// ---------------------------------------------------------------------------

pub struct AsrockPolychromeEncoder;

impl HidPacketEncoder for AsrockPolychromeEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x10; // Polychrome direct zone write
        pkt[2] = 0x00;
        pkt[3] = 0x01; // static mode
        pkt[4] = c.r;
        pkt[5] = c.g;
        pkt[6] = c.b;
        out_packets.push(pkt);
    }
}

const ASROCK_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x26CE,
    pid: 0x01A2,
    name: "ASRock Polychrome USB Controller",
    led_count: 1,
    form_factor: DeviceFormFactor::Motherboard,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: None,
}];

pub struct AsrockPolychromeDriver;

impl ProtocolDriver for AsrockPolychromeDriver {
    fn id(&self) -> &'static str { "asrock-polychrome" }
    fn name(&self) -> &'static str { "ASRock Polychrome USB HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, ASROCK_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, ASROCK_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("ASRock", self.id(), hw, entry, AsrockPolychromeEncoder)
    }
}

// ---------------------------------------------------------------------------
// 10. Cooler Master ARGB HID (0x2516)
// ---------------------------------------------------------------------------

pub struct CoolerMasterEncoder;

impl HidPacketEncoder for CoolerMasterEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x80;
        pkt[2] = 0x0B;
        pkt[3] = 0x02;
        pkt[4] = c.r;
        pkt[5] = c.g;
        pkt[6] = c.b;
        out_packets.push(pkt);
    }
}

const COOLERMASTER_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x2516,
    pid: 0x1011,
    name: "Cooler Master ARGB Controller",
    led_count: 1,
    form_factor: DeviceFormFactor::Fan,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: None,
}];

pub struct CoolerMasterDriver;

impl ProtocolDriver for CoolerMasterDriver {
    fn id(&self) -> &'static str { "coolermaster-argb" }
    fn name(&self) -> &'static str { "Cooler Master ARGB HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, COOLERMASTER_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, COOLERMASTER_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Cooler Master", self.id(), hw, entry, CoolerMasterEncoder)
    }
}

// ---------------------------------------------------------------------------
// 11. NZXT Hue 2 / Smart Device V2 HID (0x1E71)
// ---------------------------------------------------------------------------

pub struct NzxtHue2Encoder;

impl HidPacketEncoder for NzxtHue2Encoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let mut pkt = vec![0u8; 64];
        pkt[0] = 0x22; // direct LED packet
        pkt[1] = 0x10;
        pkt[2] = 0x01; // channel 1
        pkt[3] = 0x00;
        for (i, c) in colors.iter().take(20).enumerate() {
            let off = 4 + i * 3;
            pkt[off] = c.g; // GRB order
            pkt[off + 1] = c.r;
            pkt[off + 2] = c.b;
        }
        out_packets.push(pkt);
    }
}

const NZXT_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x1E71,
        pid: 0x2006,
        name: "NZXT Smart Device V2",
        led_count: 20,
        form_factor: DeviceFormFactor::Fan,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: None,
    },
    DeviceEntry {
        vid: 0x1E71,
        pid: 0x2009,
        name: "NZXT RGB & Fan Controller",
        led_count: 20,
        form_factor: DeviceFormFactor::Fan,
        capabilities: DeviceCapabilities::addressable(),
        usage_page: None,
    },
];

pub struct NzxtHue2Driver;

impl ProtocolDriver for NzxtHue2Driver {
    fn id(&self) -> &'static str { "nzxt-hue2" }
    fn name(&self) -> &'static str { "NZXT Hue 2 / Smart Device HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, NZXT_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, NZXT_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("NZXT", self.id(), hw, entry, NzxtHue2Encoder)
    }
}

// ---------------------------------------------------------------------------
// 12. Lian Li Uni Hub HID (0x0CF2)
// ---------------------------------------------------------------------------

pub struct LianLiUniHubEncoder;

impl HidPacketEncoder for LianLiUniHubEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0xE0;
        pkt[1] = 0x30; // direct RGB channel 0
        for (i, c) in colors.iter().take(16).enumerate() {
            let off = 2 + i * 3;
            pkt[off] = c.r;
            pkt[off + 1] = c.b; // RBG order used by Uni Hub SL
            pkt[off + 2] = c.g;
        }
        out_packets.push(pkt);
    }
}

const LIANLI_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x0CF2,
    pid: 0xA100,
    name: "Lian Li UNI HUB SL",
    led_count: 16,
    form_factor: DeviceFormFactor::Fan,
    capabilities: DeviceCapabilities::addressable(),
    usage_page: None,
}];

pub struct LianLiUniHubDriver;

impl ProtocolDriver for LianLiUniHubDriver {
    fn id(&self) -> &'static str { "lianli-unihub" }
    fn name(&self) -> &'static str { "Lian Li UNI HUB HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, LIANLI_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, LIANLI_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Lian Li", self.id(), hw, entry, LianLiUniHubEncoder)
    }
}

// ---------------------------------------------------------------------------
// 13. Thermaltake TT RGB Plus HID (0x264A)
// ---------------------------------------------------------------------------

pub struct ThermaltakeEncoder;

impl HidPacketEncoder for ThermaltakeEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x32;
        pkt[2] = 0x52;
        pkt[3] = 0x01; // port 1
        pkt[4] = 0x18; // direct per-LED mode
        for (i, c) in colors.iter().take(12).enumerate() {
            let off = 5 + i * 3;
            pkt[off] = c.g; // GRB
            pkt[off + 1] = c.r;
            pkt[off + 2] = c.b;
        }
        out_packets.push(pkt);
    }
}

const THERMALTAKE_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x264A,
    pid: 0x1FA5,
    name: "Thermaltake Riing Plus Controller",
    led_count: 12,
    form_factor: DeviceFormFactor::Fan,
    capabilities: DeviceCapabilities::addressable(),
    usage_page: None,
}];

pub struct ThermaltakeDriver;

impl ProtocolDriver for ThermaltakeDriver {
    fn id(&self) -> &'static str { "thermaltake-riing" }
    fn name(&self) -> &'static str { "Thermaltake TT RGB Plus HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, THERMALTAKE_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, THERMALTAKE_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Thermaltake", self.id(), hw, entry, ThermaltakeEncoder)
    }
}

// ---------------------------------------------------------------------------
// 14. Wooting Direct RGB HID (0x31E3)
// ---------------------------------------------------------------------------

pub struct WootingEncoder;

impl HidPacketEncoder for WootingEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0xD0; // Wooting RGB command magic
        pkt[2] = 0xDA;
        pkt[3] = 0x1E; // single color command
        pkt[4] = c.r;
        pkt[5] = c.g;
        pkt[6] = c.b;
        out_packets.push(pkt);
    }
}

const WOOTING_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x31E3,
    pid: 0x1310,
    name: "Wooting 60HE",
    led_count: 1,
    form_factor: DeviceFormFactor::Keyboard,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: Some(0xFF55),
}];

pub struct WootingDriver;

impl ProtocolDriver for WootingDriver {
    fn id(&self) -> &'static str { "wooting-hid" }
    fn name(&self) -> &'static str { "Wooting Direct RGB HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, WOOTING_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, WOOTING_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Wooting", self.id(), hw, entry, WootingEncoder)
    }
}

// ---------------------------------------------------------------------------
// 15. Sinowealth / Redragon / Glorious HID (0x258A / 0x0C45)
// ---------------------------------------------------------------------------

pub struct SinowealthEncoder;

impl HidPacketEncoder for SinowealthEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x04;
        pkt[1] = 0x08;
        pkt[2] = c.r;
        pkt[3] = c.g;
        pkt[4] = c.b;
        out_packets.push(pkt);
    }
}

const SINOWEALTH_DEVICES: &[DeviceEntry] = &[
    DeviceEntry {
        vid: 0x258A,
        pid: 0x0036,
        name: "Glorious Model O",
        led_count: 1,
        form_factor: DeviceFormFactor::Mouse,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
    DeviceEntry {
        vid: 0x0C45,
        pid: 0x5004,
        name: "Redragon K552 RGB",
        led_count: 1,
        form_factor: DeviceFormFactor::Keyboard,
        capabilities: DeviceCapabilities::single_zone(),
        usage_page: None,
    },
];

pub struct SinowealthDriver;

impl ProtocolDriver for SinowealthDriver {
    fn id(&self) -> &'static str { "sinowealth-hid" }
    fn name(&self) -> &'static str { "Sinowealth / Redragon / Glorious HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, SINOWEALTH_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, SINOWEALTH_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Sinowealth", self.id(), hw, entry, SinowealthEncoder)
    }
}

// ---------------------------------------------------------------------------
// 16. Roccat Swarm HID (0x1E7D)
// ---------------------------------------------------------------------------

pub struct RoccatEncoder;

impl HidPacketEncoder for RoccatEncoder {
    fn encode_frame(&self, colors: &[RgbColor], out_packets: &mut Vec<Vec<u8>>) {
        let c = colors.first().copied().unwrap_or(RgbColor::BLACK);
        let mut pkt = vec![0u8; 65];
        pkt[0] = 0x00;
        pkt[1] = 0x0D;
        pkt[2] = c.r;
        pkt[3] = c.g;
        pkt[4] = c.b;
        out_packets.push(pkt);
    }
}

const ROCCAT_DEVICES: &[DeviceEntry] = &[DeviceEntry {
    vid: 0x1E7D,
    pid: 0x2DCD,
    name: "Roccat Kone AIMO",
    led_count: 1,
    form_factor: DeviceFormFactor::Mouse,
    capabilities: DeviceCapabilities::single_zone(),
    usage_page: None,
}];

pub struct RoccatDriver;

impl ProtocolDriver for RoccatDriver {
    fn id(&self) -> &'static str { "roccat-hid" }
    fn name(&self) -> &'static str { "Roccat Swarm HID" }
    fn matches(&self, hw: &DetectedHardware) -> bool { match_allowlist(hw, ROCCAT_DEVICES).is_some() }
    fn open(&self, hw: &DetectedHardware) -> Result<Box<dyn RgbDevice>, HalError> {
        let entry = match_allowlist(hw, ROCCAT_DEVICES)
            .ok_or_else(|| HalError::NotWritable(hw.vid_pid()))?;
        open_allowlisted_hid("Roccat", self.id(), hw, entry, RoccatEncoder)
    }
}

// ---------------------------------------------------------------------------
// 17. WLED LAN UDP (DRGB protocol on port 21324 — ESP32 / ESP8266 ARGB strips)
// ---------------------------------------------------------------------------

/// Direct real-time WLED controller over local LAN UDP (DRGB protocol).
pub struct WledDevice {
    info: DeviceInfo,
    target: SocketAddr,
    socket: UdpSocket,
    buf: Vec<u8>,
}

impl WledDevice {
    pub const DEFAULT_PORT: u16 = 21324;
    pub const PROTOCOL_DRGB: u8 = 0x02;
    pub const MAX_DRGB_LEDS: usize = 490;

    pub fn connect(name: impl Into<String>, target: SocketAddr, led_count: usize) -> Result<Self, HalError> {
        if target.port() == 0 {
            return Err(HalError::Transport("WLED UDP port must be non-zero".to_string()));
        }
        let led_count = led_count.clamp(1, Self::MAX_DRGB_LEDS);
        let bind_addr = if target.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let socket = UdpSocket::bind(bind_addr)
            .map_err(|e| HalError::Transport(format!("WLED UDP bind failed: {e}")))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| HalError::Transport(format!("WLED UDP nonblocking setup failed: {e}")))?;
        let info = DeviceInfo {
            id: DeviceId(format!("wled:{target}")),
            name: name.into(),
            vendor: "WLED".to_string(),
            transport: Transport::Udp,
            led_count,
            writable: true,
            form_factor: DeviceFormFactor::Strip,
            capabilities: DeviceCapabilities::addressable(),
        };
        Ok(Self {
            info,
            target,
            socket,
            buf: Vec::with_capacity(2 + led_count * 3),
        })
    }

    pub fn encode_drgb(colors: &[RgbColor], timeout_s: u8, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(2 + colors.len() * 3);
        out.push(Self::PROTOCOL_DRGB);
        out.push(timeout_s);
        for c in colors.iter().take(Self::MAX_DRGB_LEDS) {
            out.push(c.r);
            out.push(c.g);
            out.push(c.b);
        }
    }
}

impl RgbDevice for WledDevice {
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
        Self::encode_drgb(colors, 2, &mut self.buf);
        self.socket
            .send_to(&self.buf, self.target)
            .map_err(|e| HalError::Transport(format!("WLED UDP send failed: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wled_drgb_packet_has_valid_header_and_rgb_payload() {
        let mut buf = Vec::new();
        WledDevice::encode_drgb(
            &[RgbColor::new(10, 20, 30), RgbColor::new(40, 50, 60)],
            2,
            &mut buf,
        );
        assert_eq!(buf, vec![0x02, 0x02, 10, 20, 30, 40, 50, 60]);
    }

    #[test]
    fn wled_connect_rejects_zero_port_and_uses_udp_transport() {
        let zero: SocketAddr = "127.0.0.1:0".parse().unwrap();
        assert!(WledDevice::connect("Bad", zero, 30).is_err());

        let valid: SocketAddr = "127.0.0.1:21324".parse().unwrap();
        let dev = WledDevice::connect("Desk", valid, 30).expect("valid loopback WLED");
        assert_eq!(dev.info().transport, Transport::Udp);
        assert_eq!(dev.info().id.0, "wled:127.0.0.1:21324");
    }

    #[test]
    fn extended_vendor_encoders_emit_expected_headers() {
        let sample = [RgbColor::new(0x11, 0x22, 0x33)];
        let mut pkts = Vec::new();

        SteelSeriesEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts[0][1], 0x05);

        pkts.clear();
        NzxtHue2Encoder.encode_frame(&sample, &mut pkts);
        assert_eq!(pkts[0][0], 0x22);
        assert_eq!(&pkts[0][4..7], &[0x22, 0x11, 0x33]); // GRB

        pkts.clear();
        WootingEncoder.encode_frame(&sample, &mut pkts);
        assert_eq!(&pkts[0][1..3], &[0xD0, 0xDA]);
    }
}
