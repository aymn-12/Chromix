//! Runtime host machine detection (Laptop vs Desktop, AC vs Battery power).
//!
//! Allows the UI and lighting engine to adapt device layouts, default presets,
//! and power-saving options automatically to the computer it runs on.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    Laptop,
    Desktop,
}

impl MachineKind {
    pub fn label(self) -> &'static str {
        match self {
            MachineKind::Laptop => "Laptop",
            MachineKind::Desktop => "Desktop PC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemProfile {
    pub machine_kind: MachineKind,
    pub on_battery: bool,
}

impl SystemProfile {
    /// Detect whether this host is a Laptop or Desktop PC and whether it is
    /// currently running on battery power.
    pub fn detect() -> Self {
        detect_impl()
    }

    pub fn summary_label(self) -> &'static str {
        match (self.machine_kind, self.on_battery) {
            (MachineKind::Laptop, true) => "Laptop · Battery",
            (MachineKind::Laptop, false) => "Laptop · Plugged in",
            (MachineKind::Desktop, _) => "Desktop PC",
        }
    }

    /// Recommended initial frame rate for this machine's power state.
    pub fn recommended_fps(self) -> u32 {
        if self.machine_kind == MachineKind::Laptop && self.on_battery {
            30
        } else {
            60
        }
    }
}

#[cfg(windows)]
fn detect_impl() -> SystemProfile {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, stack-allocated `SYSTEM_POWER_STATUS` struct.
    let ok = unsafe { GetSystemPowerStatus(&mut status).is_ok() };
    if !ok {
        return SystemProfile {
            machine_kind: MachineKind::Desktop,
            on_battery: false,
        };
    }

    // Per Win32 docs: BatteryFlag == 128 means "No system battery" (Desktop);
    // 255 means unknown status.
    let has_battery = status.BatteryFlag != 128 && status.BatteryFlag != 255;
    let on_battery = has_battery && status.ACLineStatus == 0;

    SystemProfile {
        machine_kind: if has_battery {
            MachineKind::Laptop
        } else {
            MachineKind::Desktop
        },
        on_battery,
    }
}

#[cfg(not(windows))]
fn detect_impl() -> SystemProfile {
    let has_battery = std::fs::read_dir("/sys/class/power_supply")
        .ok()
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("BAT"))
        })
        .unwrap_or(false);

    SystemProfile {
        machine_kind: if has_battery {
            MachineKind::Laptop
        } else {
            MachineKind::Desktop
        },
        on_battery: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_fps_adapts_to_laptop_battery() {
        let laptop_batt = SystemProfile {
            machine_kind: MachineKind::Laptop,
            on_battery: true,
        };
        let desktop = SystemProfile {
            machine_kind: MachineKind::Desktop,
            on_battery: false,
        };
        assert_eq!(laptop_batt.recommended_fps(), 30);
        assert_eq!(desktop.recommended_fps(), 60);
    }
}
