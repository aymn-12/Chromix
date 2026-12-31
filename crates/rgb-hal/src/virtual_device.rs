use rgb_core::RgbColor;

use crate::device::{
    DeviceCapabilities, DeviceFormFactor, DeviceId, DeviceInfo, HalError, RgbDevice, Transport,
};
use crate::system::MachineKind;

/// In-memory RGB device used to exercise the lighting engine and the UI
/// without sending anything to real hardware.
pub struct VirtualDevice {
    info: DeviceInfo,
    last_frame: Vec<RgbColor>,
}

impl VirtualDevice {
    pub fn new(id: &str, name: &str, vendor: &str, led_count: usize) -> Self {
        let capabilities = if led_count <= 1 {
            DeviceCapabilities::single_zone()
        } else {
            DeviceCapabilities::addressable()
        };
        Self::with_profile(id, name, vendor, led_count, DeviceFormFactor::Strip, capabilities)
    }

    pub fn with_profile(
        id: &str,
        name: &str,
        vendor: &str,
        led_count: usize,
        form_factor: DeviceFormFactor,
        capabilities: DeviceCapabilities,
    ) -> Self {
        Self {
            info: DeviceInfo {
                id: DeviceId(id.to_string()),
                name: name.to_string(),
                vendor: vendor.to_string(),
                transport: Transport::Virtual,
                led_count,
                writable: true,
                form_factor,
                capabilities,
            },
            last_frame: vec![RgbColor::BLACK; led_count],
        }
    }

    /// Last frame accepted by the device (handy for tests).
    pub fn last_frame(&self) -> &[RgbColor] {
        &self.last_frame
    }
}

impl RgbDevice for VirtualDevice {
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
        self.last_frame.copy_from_slice(colors);
        Ok(())
    }
}

/// Built-in demo devices adapted to the host machine (Laptop vs Desktop PC).
pub fn adaptive_demo_devices(machine: MachineKind) -> Vec<Box<dyn RgbDevice>> {
    match machine {
        MachineKind::Laptop => vec![
            Box::new(VirtualDevice::with_profile(
                "virtual:laptop-kb-16",
                "Laptop Keyboard (Preview)",
                "Chromix (virtual)",
                16,
                DeviceFormFactor::LaptopKeyboard,
                DeviceCapabilities::addressable(),
            )),
            Box::new(VirtualDevice::with_profile(
                "virtual:mouse-1",
                "USB Mouse · 1-Zone (Preview)",
                "Chromix (virtual)",
                1,
                DeviceFormFactor::Mouse,
                DeviceCapabilities::single_zone(),
            )),
        ],
        MachineKind::Desktop => vec![
            Box::new(VirtualDevice::with_profile(
                "virtual:strip-24",
                "Motherboard ARGB Strip (Preview)",
                "Chromix (virtual)",
                24,
                DeviceFormFactor::Strip,
                DeviceCapabilities::addressable(),
            )),
            Box::new(VirtualDevice::with_profile(
                "virtual:fan-12",
                "Case Fan Ring (Preview)",
                "Chromix (virtual)",
                12,
                DeviceFormFactor::Fan,
                DeviceCapabilities::addressable(),
            )),
            Box::new(VirtualDevice::with_profile(
                "virtual:mouse-1",
                "RGB Mouse · 1-Zone (Preview)",
                "Chromix (virtual)",
                1,
                DeviceFormFactor::Mouse,
                DeviceCapabilities::single_zone(),
            )),
        ],
    }
}

/// Default demo devices (Desktop layout, kept for backward compatibility).
pub fn demo_devices() -> Vec<Box<dyn RgbDevice>> {
    adaptive_demo_devices(MachineKind::Desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_device_accepts_matching_frames() {
        let mut device = VirtualDevice::new("test", "Test Strip", "Test", 3);
        let frame = [RgbColor::new(1, 2, 3), RgbColor::new(4, 5, 6), RgbColor::new(7, 8, 9)];
        device.write_frame(&frame).expect("frame should be accepted");
        assert_eq!(device.last_frame(), &frame);
    }

    #[test]
    fn virtual_device_rejects_wrong_length() {
        let mut device = VirtualDevice::new("test", "Test Strip", "Test", 3);
        let err = device.write_frame(&[RgbColor::WHITE]).expect_err("frame is too short");
        assert!(matches!(err, HalError::FrameSizeMismatch { expected: 3, got: 1 }));
    }

    #[test]
    fn demo_devices_are_writable() {
        let devices = demo_devices();
        assert!(!devices.is_empty());
        assert!(devices.iter().all(|d| d.info().writable));
    }
}