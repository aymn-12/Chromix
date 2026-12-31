use serde::{Deserialize, Serialize};

/// Third-party RGB control software that may fight over the same devices.
/// Matching is done on the executable name, case-insensitively.
const KNOWN_CONFLICTS: &[(&str, &str)] = &[
    ("iCUE.exe", "Corsair iCUE"),
    ("ArmouryCrate.exe", "ASUS Armoury Crate"),
    ("ArmouryCrate.Service.exe", "ASUS Armoury Crate Service"),
    ("LightingService.exe", "ASUS Aura Lighting Service"),
    ("AuraService.exe", "ASUS Aura Service"),
    ("RGBFusion.exe", "Gigabyte RGB Fusion"),
    ("RGBFusion2.0.exe", "Gigabyte RGB Fusion 2.0"),
    ("MSI Center.exe", "MSI Center / Mystic Light"),
    ("MysticLight.exe", "MSI Mystic Light"),
    ("RazerSynapse.exe", "Razer Synapse"),
    ("Synapse3.exe", "Razer Synapse 3"),
    ("SignalRgb.exe", "SignalRGB"),
    ("OpenRGB.exe", "OpenRGB"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictProcess {
    pub product: String,
    pub exe_name: String,
}

/// Report known RGB control software that is currently running.
///
/// Detection is advisory: the user is warned that another program may also be
/// writing to the same lighting controllers.
pub fn detect_conflicts() -> Vec<ConflictProcess> {
    let mut conflicts: Vec<ConflictProcess> = Vec::new();
    for name in running_process_names() {
        let Some((_, product)) = KNOWN_CONFLICTS
            .iter()
            .find(|(exe, _)| exe.eq_ignore_ascii_case(&name))
        else {
            continue;
        };
        if conflicts.iter().any(|c| c.product == *product) {
            continue;
        }
        conflicts.push(ConflictProcess {
            product: (*product).to_string(),
            exe_name: name,
        });
    }
    conflicts.sort_by(|a, b| a.product.cmp(&b.product));
    conflicts
}

#[cfg(windows)]
fn running_process_names() -> Vec<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };

    let mut names = Vec::new();

    // SAFETY: standard ToolHelp snapshot sequence. The snapshot handle is
    // always closed, and `entry` is a valid zero-initialized PROCESSENTRY32W
    // with `dwSize` set as required by the API.
    unsafe {
        let snapshot = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(handle) => handle,
            Err(err) => {
                tracing::warn!("Could not enumerate processes: {err}");
                return names;
            }
        };

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if !name.is_empty() {
                    names.push(name);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }

        let _ = CloseHandle(snapshot);
    }

    names
}

#[cfg(not(windows))]
fn running_process_names() -> Vec<String> {
    Vec::new()
}