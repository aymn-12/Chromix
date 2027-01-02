//! Unified RGB Controller - desktop GUI.
//!
//! Threading model:
//! - The Slint UI owns only presentation state and never runs hardware I/O.
//! - A dedicated real-time engine thread (`engine.rs`) runs the ~60 Hz phase
//!   clock, renders frames into reusable buffers, and writes to devices.
//! - Hardware/conflict/plugin scans run on a separate background thread so
//!   rescanning never drops engine or UI frames.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod storage;
mod updater;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rgb_core::{EffectKind, EffectSpec, Profile, RgbColor};
use rgb_drivers::{DriverRegistry, WledDevice};
use rgb_hal::{
    ConflictProcess, DetectedHardware, DeviceCapabilities, DeviceInfo, HardwareKind, MachineKind,
    RgbDevice, SystemProfile, adaptive_demo_devices, group_physical_devices, scan_hardware,
};
use rgb_plugins::PluginManifest;
use slint::{Color, ComponentHandle, Model, SharedString, Timer, TimerMode, VecModel};

use crate::engine::{EngineCommand, EngineHandle, EngineMailbox};
use crate::storage::{
    AppSettings, MAX_WLED_DEVICES, WledConfig, load_profiles, load_settings, load_trusted_plugins,
    persist_profiles, persist_settings, profiles_location, settings_location,
    validate_profile_name, validate_wled_input,
};

slint::include_modules!();

thread_local! {
    /// UI-thread-only handle to `AppState`, accessed exclusively from the Slint
    /// event loop (including callbacks dispatched via `invoke_from_event_loop`).
    static UI_STATE: RefCell<Option<Rc<RefCell<AppState>>>> = const { RefCell::new(None) };
}

// ---------------------------------------------------------------------------
// UI State
// ---------------------------------------------------------------------------

struct AppState {
    /// Active UI theme (`true` = Claude Dark, `false` = Claude Light).
    dark_theme: bool,
    /// Laptop eco frame rate mode (30 Hz when enabled, 60 Hz otherwise).
    eco_fps: bool,
    /// Whether all devices share one synchronized effect or use per-device effects.
    sync_all: bool,
    /// Whether the color studio is editing the secondary color (`true`) or primary (`false`).
    editing_secondary: bool,
    /// Per-device effects (mirrored to the engine thread).
    device_effects: Vec<EffectSpec>,
    /// Index of the device shown in the live preview and edited in individual mode.
    selected: usize,
    /// Static metadata of controlled devices.
    devices: Vec<DeviceInfo>,
    /// Host form factor (used when falling back to virtual preview devices).
    machine_kind: MachineKind,
    /// True while showing virtual preview devices rather than real hardware/WLED.
    using_preview_devices: bool,
    /// Persisted LAN WLED controllers.
    wled_devices: Vec<WledConfig>,
    /// Read-only HID/USB hardware interfaces found on the bus.
    hardware: Vec<DetectedHardware>,
    /// Active filter for the hardware inspector (0 = All, 1 = Peripherals, 2 = Vendor HID).
    hardware_filter: i32,
    /// Third-party RGB software currently running.
    conflicts: Vec<ConflictProcess>,
    /// Loaded descriptor-only plugin manifests.
    plugins: Vec<PluginManifest>,
    /// Saved profiles, mirrored in `profiles_model`.
    profiles: Vec<Profile>,
    profiles_dir: PathBuf,
    profiles_path: PathBuf,
    settings_dir: PathBuf,
    settings_path: PathBuf,
    settings_dirty: bool,
    save_timer: Timer,
    /// Self-updater runtime state.
    update_busy: Arc<AtomicBool>,
    available_update: Option<updater::ReleaseInfo>,
    update_ready: bool,
    restarting: bool,
    startup_update_timer: Timer,
    /// Channel to the dedicated real-time engine thread.
    engine: EngineHandle,
    last_fps_label: String,
    // Models shared with the Slint UI.
    devices_model: Rc<VecModel<DeviceItem>>,
    hardware_model: Rc<VecModel<HardwareItem>>,
    profiles_model: Rc<VecModel<ProfileItem>>,
    led_model: Rc<VecModel<Color>>,
}

impl AppState {
    fn active_effect(&self) -> &EffectSpec {
        self.device_effects
            .get(self.selected)
            .or_else(|| self.device_effects.first())
            .expect("at least one effect slot exists")
    }

    fn active_effect_mut(&mut self) -> &mut EffectSpec {
        let idx = if self.selected < self.device_effects.len() {
            self.selected
        } else {
            0
        };
        &mut self.device_effects[idx]
    }

    fn edited_color(&self) -> RgbColor {
        let eff = self.active_effect();
        if self.editing_secondary {
            eff.secondary_color
        } else {
            eff.color
        }
    }

    fn set_edited_color(&mut self, color: RgbColor) {
        let secondary = self.editing_secondary;
        let eff = self.active_effect_mut();
        if secondary {
            eff.secondary_color = color;
        } else {
            eff.color = color;
        }
    }

    fn selected_capabilities(&self) -> DeviceCapabilities {
        self.devices
            .get(self.selected)
            .map(|d| d.capabilities)
            .unwrap_or_default()
    }

    fn selected_led_count(&self) -> usize {
        self.devices
            .get(self.selected)
            .map(|d| d.led_count)
            .unwrap_or(24)
    }

    fn ensure_custom_leds_initialized(&mut self) {
        let count = self.selected_led_count();
        let eff = self.active_effect_mut();
        if eff.custom_leds.len() != count {
            eff.custom_leds.resize(count, eff.color);
        }
    }

    fn push_active_effect_to_engine(&mut self) {
        let effect = self.active_effect().clone().normalized();
        if self.sync_all {
            for slot in &mut self.device_effects {
                *slot = effect.clone();
            }
        }
        self.engine.send(EngineCommand::SetEffect {
            device_index: self.selected,
            effect,
        });
    }

    fn snapshot_settings(&self) -> AppSettings {
        let mut device_effects = BTreeMap::new();
        for (i, info) in self.devices.iter().enumerate() {
            if let Some(eff) = self.device_effects.get(i) {
                device_effects.insert(info.id.0.clone(), eff.clone().normalized());
            }
        }
        AppSettings {
            dark_theme: self.dark_theme,
            sync_all: self.sync_all,
            eco_fps: Some(self.eco_fps),
            selected_device_id: self.devices.get(self.selected).map(|d| d.id.0.clone()),
            device_effects,
            wled_devices: self.wled_devices.clone(),
        }
    }

    fn flush_settings_now(&mut self) {
        if !self.settings_dirty {
            return;
        }
        let snapshot = self.snapshot_settings();
        match persist_settings(&self.settings_dir, &self.settings_path, &snapshot) {
            Ok(()) => {
                self.settings_dirty = false;
            }
            Err(err) => {
                tracing::warn!("Could not persist settings: {err}");
            }
        }
    }

    fn mark_dirty_and_schedule_save(&mut self) {
        self.settings_dirty = true;
        self.save_timer
            .start(TimerMode::SingleShot, Duration::from_millis(250), move || {
                UI_STATE.with(|cell| {
                    if let Some(rc) = cell.borrow().clone()
                        && let Ok(mut st) = rc.try_borrow_mut()
                    {
                        st.flush_settings_now();
                    }
                });
            });
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn to_slint_color(color: RgbColor) -> Color {
    Color::from_rgb_u8(color.r, color.g, color.b)
}

fn rgb_to_hue(c: RgbColor) -> f32 {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta < 1e-5 {
        return 0.0;
    }
    let raw = if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-5 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    raw.rem_euclid(360.0)
}

fn effect_description(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Solid => "Steady primary color across every LED",
        EffectKind::Gradient => "Smooth blend from Primary to Secondary color",
        EffectKind::Breathing => "Primary color gently pulses in and out",
        EffectKind::Rainbow => "Full-spectrum rotating rainbow across the strip",
        EffectKind::Wave => "Dual-color wave flowing between Primary and Secondary",
        EffectKind::Comet => "Glowing shooting comet with a smooth fading tail",
        EffectKind::Spectrum => "All LEDs cycle smoothly through the full spectrum",
        EffectKind::Custom => "Click any LED in the preview above to paint it individually",
    }
}

fn profile_summary(st: &AppState) -> String {
    let eff = st.active_effect();
    format!(
        "Current setup: {} · {} / {} · {}% · {:.2}x",
        eff.kind.label(),
        eff.color.to_hex(),
        eff.secondary_color.to_hex(),
        (eff.brightness * 100.0).round() as u32,
        eff.speed,
    )
}

fn led_count_label(count: usize) -> String {
    if count == 1 {
        "1 LED".to_string()
    } else {
        format!("{count} LEDs")
    }
}

fn preview_subtitle(st: &AppState) -> String {
    let eff = st.active_effect();
    match st.devices.get(st.selected) {
        Some(info) => format!(
            "{} · {} · {}",
            info.name,
            led_count_label(info.led_count),
            eff.kind.label()
        ),
        None => format!("No device · {}", eff.kind.label()),
    }
}

// ---------------------------------------------------------------------------
// Model builders
// ---------------------------------------------------------------------------

fn device_items(st: &AppState) -> Vec<DeviceItem> {
    st.devices
        .iter()
        .enumerate()
        .map(|(index, info)| {
            let eff = st.device_effects.get(index).unwrap_or_else(|| st.active_effect());
            let state = if index == st.selected {
                "Editing now"
            } else if st.sync_all {
                "Synced"
            } else {
                "Independent"
            };
            DeviceItem {
                name: info.name.clone().into(),
                detail: format!("{} · {} · {state}", led_count_label(info.led_count), info.transport.label())
                    .into(),
                effect_label: eff.kind.label().into(),
                accent_color: to_slint_color(eff.color),
                selected: index == st.selected,
                removable: info.id.0.starts_with("wled:"),
            }
        })
        .collect()
}

fn hardware_items(
    hardware: &[DetectedHardware],
    plugins: &[PluginManifest],
    filter: i32,
) -> Vec<HardwareItem> {
    let grouped = group_physical_devices(hardware);
    grouped
        .into_iter()
        .filter(|dev| match filter {
            1 => dev.category == HardwareKind::Mouse,
            2 => dev.category == HardwareKind::Keyboard,
            3 => !matches!(dev.category, HardwareKind::Mouse | HardwareKind::Keyboard),
            _ => true,
        })
        .map(|dev| {
            let known_vendor = rgb_drivers::vendor_name(dev.vendor_id);
            let plugin_match = plugins.iter().find_map(|manifest| {
                manifest.devices.iter().find(|d| {
                    rgb_plugins::parse_hex_u16(&d.vendor_id) == Some(dev.vendor_id)
                        && rgb_plugins::parse_hex_u16(&d.product_id) == Some(dev.product_id)
                })
            });

            let name = if let Some(desc) = plugin_match {
                desc.name.clone()
            } else if let Some(vendor) = known_vendor {
                if dev
                    .display_name
                    .to_ascii_lowercase()
                    .contains(&vendor.to_ascii_lowercase())
                {
                    dev.display_name.clone()
                } else {
                    format!("{vendor} {}", dev.display_name)
                }
            } else {
                dev.display_name.clone()
            };

            let category = match dev.category {
                HardwareKind::Mouse => "Mouse",
                HardwareKind::Keyboard => "Keyboard",
                HardwareKind::Controller => "Controller",
                HardwareKind::VendorControl => "RGB Device",
                HardwareKind::Other => {
                    if dev.status_label == "Internal Touchpad" {
                        "Touchpad"
                    } else {
                        "System"
                    }
                }
            };

            let status = if dev.has_vendor_hid {
                "RGB Ready"
            } else {
                "View only"
            };

            HardwareItem {
                name: name.into(),
                category: category.into(),
                status: status.into(),
                controllable: dev.has_vendor_hid,
            }
        })
        .collect()
}

fn profile_items(profiles: &[Profile]) -> Vec<ProfileItem> {
    profiles
        .iter()
        .enumerate()
        .map(|(index, profile)| {
            let e = &profile.effect;
            ProfileItem {
                index: index as i32,
                name: profile.name.clone().into(),
                detail: format!(
                    "{} · {} / {} · {}% · {:.2}x",
                    e.kind.label(),
                    e.color.to_hex(),
                    e.secondary_color.to_hex(),
                    (e.brightness * 100.0).round() as u32,
                    e.speed
                )
                .into(),
                primary_color: to_slint_color(e.color),
                secondary_color: to_slint_color(e.secondary_color),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// UI synchronisation
// ---------------------------------------------------------------------------

fn set_status(ui: &AppWindow, message: impl Into<SharedString>) {
    ui.set_status_text(message.into());
}

fn refresh_summary(ui: &AppWindow, st: &AppState) {
    ui.set_profile_summary(profile_summary(st).into());
    ui.set_preview_subtitle(preview_subtitle(st).into());
}

fn sync_devices(ui: &AppWindow, st: &AppState) {
    st.devices_model.set_vec(device_items(st));
    ui.set_preview_subtitle(preview_subtitle(st).into());
}

fn sync_hardware(ui: &AppWindow, st: &AppState) {
    let total = group_physical_devices(&st.hardware).len();
    let items = hardware_items(&st.hardware, &st.plugins, st.hardware_filter);
    let shown = items.len();
    st.hardware_model.set_vec(items);
    ui.set_hardware_empty(shown == 0);
    ui.set_hardware_note(format!("{shown} of {total} devices").into());
    ui.set_plugins_note(format!("{} plugin(s) loaded", st.plugins.len()).into());

    if st.conflicts.is_empty() {
        ui.set_conflicts_ok(true);
        ui.set_conflict_text("No conflicting RGB control software detected.".into());
    } else {
        let names = st
            .conflicts
            .iter()
            .map(|c| format!("{} ({})", c.product, c.exe_name))
            .collect::<Vec<_>>()
            .join(", ");
        ui.set_conflicts_ok(false);
        ui.set_conflict_text(
            format!(
                "{} conflicting program(s) detected: {names}. Close them before controlling shared devices.",
                st.conflicts.len()
            )
            .into(),
        );
    }
}

fn sync_profiles(ui: &AppWindow, st: &AppState) {
    st.profiles_model.set_vec(profile_items(&st.profiles));
    let count = st.profiles.len();
    ui.set_profiles_empty(count == 0);
    ui.set_profiles_note(
        if count == 0 {
            "saved in profiles.json".to_string()
        } else {
            format!("{count} saved · profiles.json")
        }
        .into(),
    );
}

fn sync_color_controls(ui: &AppWindow, st: &AppState) {
    let eff = st.active_effect();
    ui.set_primary_swatch(to_slint_color(eff.color));
    ui.set_secondary_swatch(to_slint_color(eff.secondary_color));
    let edited = st.edited_color();
    ui.set_hex_text(edited.to_hex().into());
    ui.set_r_channel(edited.r as f32);
    ui.set_g_channel(edited.g as f32);
    ui.set_b_channel(edited.b as f32);
    ui.set_hue_deg(rgb_to_hue(edited));
}

/// Only show the Secondary color selector when both the device capabilities
/// and the active effect actually use `secondary_color`.
fn sync_secondary_visibility(ui: &AppWindow, st: &mut AppState) {
    let show_secondary =
        st.selected_capabilities().supports_secondary_color && st.active_effect().kind.uses_secondary_color();
    ui.set_device_supports_secondary(show_secondary);
    if !show_secondary && st.editing_secondary {
        st.editing_secondary = false;
        ui.set_editing_secondary(false);
        sync_color_controls(ui, st);
    }
}

/// Auto-switch out of spectrum-only modes (`Rainbow` / `Spectrum`) when the user
/// picks a color so the change is immediately visible on the LED stage.
fn ensure_color_visible_mode(ui: &AppWindow, st: &mut AppState) -> bool {
    if matches!(
        st.active_effect().kind,
        EffectKind::Rainbow | EffectKind::Spectrum
    ) {
        st.active_effect_mut().kind = EffectKind::Solid;
        ui.set_selected_effect(EffectKind::Solid.key().into());
        ui.set_effect_description(effect_description(EffectKind::Solid).into());
        sync_secondary_visibility(ui, st);
        set_status(ui, "Switched to Solid to show selected color");
        true
    } else {
        false
    }
}

fn sync_controls_from_active(ui: &AppWindow, st: &mut AppState) {
    let caps = st.selected_capabilities();
    ui.set_device_per_led(caps.per_led);
    ui.set_device_supports_direction(caps.supports_direction);

    // If a single-zone device is selected while an addressable-only mode is set,
    // gracefully switch it to Solid so controls always match hardware reality.
    let current_kind = st.active_effect().kind;
    if !caps.per_led
        && matches!(
            current_kind,
            EffectKind::Gradient | EffectKind::Rainbow | EffectKind::Wave | EffectKind::Comet | EffectKind::Custom
        )
    {
        st.active_effect_mut().kind = EffectKind::Solid;
        st.push_active_effect_to_engine();
    }

    sync_secondary_visibility(ui, st);

    let eff = st.active_effect();
    ui.set_selected_effect(eff.kind.key().into());
    ui.set_effect_description(effect_description(eff.kind).into());
    ui.set_brightness_percent(eff.brightness * 100.0);
    ui.set_speed(eff.speed);
    ui.set_reverse_direction(eff.reverse);
    sync_color_controls(ui, st);
    refresh_summary(ui, st);
}

fn apply_edited_color(ui: &AppWindow, st: &mut AppState, color: RgbColor) {
    st.set_edited_color(color);
    st.push_active_effect_to_engine();
    sync_color_controls(ui, st);
    sync_devices(ui, st);
    refresh_summary(ui, st);
}

fn apply_effect(ui: &AppWindow, st: &mut AppState, effect: EffectSpec) {
    *st.active_effect_mut() = effect.normalized();
    st.push_active_effect_to_engine();
    sync_controls_from_active(ui, st);
    sync_devices(ui, st);
}

fn update_led_model(model: &VecModel<Color>, colors: &[RgbColor]) {
    if model.row_count() == colors.len() {
        for (i, c) in colors.iter().enumerate() {
            let next = to_slint_color(*c);
            if model.row_data(i) != Some(next) {
                model.set_row_data(i, next);
            }
        }
    } else {
        model.set_vec(colors.iter().copied().map(to_slint_color).collect::<Vec<_>>());
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn connect_wled_configs(configs: &[WledConfig]) -> Vec<Box<dyn RgbDevice>> {
    let mut out: Vec<Box<dyn RgbDevice>> = Vec::new();
    for cfg in configs {
        let Some(addr) = cfg.socket_addr() else {
            tracing::warn!("Skipping invalid WLED address {}:{}", cfg.host, cfg.port);
            continue;
        };
        match WledDevice::connect(cfg.name.clone(), addr, cfg.led_count) {
            Ok(dev) => {
                tracing::info!("Configured WLED device: {} ({addr})", cfg.name);
                out.push(Box::new(dev));
            }
            Err(err) => {
                tracing::warn!("Could not initialize WLED {} ({addr}): {err}", cfg.name);
            }
        }
    }
    out
}

fn preview_notice_for_hardware(hardware: &[DetectedHardware]) -> String {
    let grouped = group_physical_devices(hardware);
    let first_peripheral = grouped
        .iter()
        .find(|d| d.category.is_peripheral())
        .map(|d| d.display_name.as_str());
    match first_peripheral {
        Some(name) => format!(
            "No software-controllable RGB hardware found. \"{name}\" uses built-in hardware lighting only — showing virtual preview."
        ),
        None => "No software-controllable RGB hardware detected — showing virtual preview devices.".to_string(),
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let system_profile = SystemProfile::detect();
    let (settings_dir, settings_path) = settings_location();
    let saved_settings = load_settings(&settings_path);
    let eco_fps = if system_profile.machine_kind == MachineKind::Laptop {
        saved_settings
            .eco_fps
            .unwrap_or(system_profile.recommended_fps() <= 30)
    } else {
        false
    };
    let initial_fps = if eco_fps { 30 } else { 60 };
    let initial_hw = scan_hardware();
    let mut real_devices = DriverRegistry::default().probe_writable_devices(&initial_hw);
    let saved_wled = saved_settings.wled_devices.clone();
    real_devices.extend(connect_wled_configs(&saved_wled));
    let using_preview = real_devices.is_empty();
    let devices = if !using_preview {
        real_devices
    } else {
        adaptive_demo_devices(system_profile.machine_kind)
    };
    let initial_effect = EffectSpec::default().normalized();
    let (profiles_dir, profiles_path) = profiles_location();
    let profiles = load_profiles(&profiles_path);
    let plugins = load_trusted_plugins();

    let ui = AppWindow::new().map_err(|err| anyhow::anyhow!("failed to create window: {err}"))?;
    ui.set_app_version(format!("v{}", updater::CURRENT_VERSION).into());
    ui.invoke_apply_theme(saved_settings.dark_theme);
    ui.set_is_laptop(system_profile.machine_kind == MachineKind::Laptop);
    ui.set_machine_label(system_profile.summary_label().into());
    ui.set_eco_fps(eco_fps);
    ui.set_using_preview_devices(using_preview);
    if using_preview {
        ui.set_preview_notice(preview_notice_for_hardware(&initial_hw).into());
    }

    let mailbox = Arc::new(EngineMailbox::default());

    let first_led_count = devices.first().map(|d| d.info().led_count).unwrap_or(16);
    let led_model: Rc<VecModel<Color>> = Rc::new(VecModel::from(vec![
        Color::from_rgb_u8(0, 0, 0);
        first_led_count
    ]));

    let ui_weak_for_engine = Mutex::new(ui.as_weak());
    let mailbox_for_ui = Arc::clone(&mailbox);
    let ui_scheduled = Arc::new(AtomicBool::new(false));
    let ui_scheduled_for_engine = Arc::clone(&ui_scheduled);

    let engine = EngineHandle::spawn(
        devices,
        initial_effect.clone(),
        initial_fps,
        Arc::clone(&mailbox),
        move || {
            if ui_scheduled_for_engine.swap(true, Ordering::AcqRel) {
                return;
            }
            let Ok(weak) = ui_weak_for_engine.lock().map(|g| g.clone()) else {
                ui_scheduled_for_engine.store(false, Ordering::Release);
                return;
            };
            let mb = Arc::clone(&mailbox_for_ui);
            let scheduled = Arc::clone(&ui_scheduled_for_engine);

            if slint::invoke_from_event_loop(move || {
                scheduled.store(false, Ordering::Release);
                let Some(ui) = weak.upgrade() else { return };
                let Some(state_rc) = UI_STATE.with(|cell| cell.borrow().clone()) else {
                    return;
                };

                if let Ok(mut slot) = mb.preview.lock()
                    && let Some(update) = slot.take()
                {
                    let mut st = state_rc.borrow_mut();
                    if !update.colors.is_empty() {
                        update_led_model(&st.led_model, &update.colors);
                    }
                    if let Some(fps) = update.fps {
                        let label = if fps <= 0.0 {
                            "Idle".to_string()
                        } else {
                            format!("{fps:.0} FPS")
                        };
                        if st.last_fps_label != label {
                            ui.set_fps_text(label.clone().into());
                            st.last_fps_label = label;
                        }
                    }
                }

                if let Ok(mut slot) = mb.scan.lock()
                    && let Some(scan) = slot.take()
                {
                    let mut st = state_rc.borrow_mut();
                    st.hardware = scan.hardware;
                    st.conflicts = scan.conflicts;
                    st.plugins = scan.plugins;
                    sync_hardware(&ui, &st);
                    let hw_count = st.hardware.len();
                    let conflict_count = st.conflicts.len();
                    set_status(
                        &ui,
                        format!(
                            "Scan complete · {hw_count} bus interface(s) · {conflict_count} conflict(s)"
                        ),
                    );
                }
            })
            .is_err()
            {
                ui_scheduled_for_engine.store(false, Ordering::Release);
            }
        },
    )?;

    let device_infos = engine.device_infos().to_vec();
    let restored_selected = saved_settings
        .selected_device_id
        .as_deref()
        .and_then(|id| device_infos.iter().position(|d| d.id.0 == id))
        .unwrap_or(0);
    let restored_effects: Vec<EffectSpec> = if device_infos.is_empty() {
        vec![initial_effect]
    } else {
        device_infos
            .iter()
            .map(|info| {
                saved_settings
                    .device_effects
                    .get(&info.id.0)
                    .cloned()
                    .unwrap_or_else(|| initial_effect.clone())
                    .normalized()
            })
            .collect()
    };

    let state = Rc::new(RefCell::new(AppState {
        dark_theme: saved_settings.dark_theme,
        eco_fps,
        sync_all: saved_settings.sync_all,
        editing_secondary: false,
        device_effects: restored_effects,
        selected: restored_selected,
        devices: device_infos,
        machine_kind: system_profile.machine_kind,
        using_preview_devices: using_preview,
        wled_devices: saved_wled,
        hardware: Vec::new(),
        hardware_filter: 0,
        conflicts: Vec::new(),
        plugins,
        profiles,
        profiles_dir,
        profiles_path,
        settings_dir,
        settings_path,
        settings_dirty: false,
        save_timer: Timer::default(),
        update_busy: Arc::new(AtomicBool::new(false)),
        available_update: None,
        update_ready: false,
        restarting: false,
        startup_update_timer: Timer::default(),
        engine,
        last_fps_label: String::new(),
        devices_model: Rc::new(VecModel::default()),
        hardware_model: Rc::new(VecModel::default()),
        profiles_model: Rc::new(VecModel::default()),
        led_model,
    }));
    UI_STATE.with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&state));
    });

    // --- Bind models, replay restored state to engine & trigger initial bus scan ---
    {
        let mut st = state.borrow_mut();
        st.hardware = initial_hw;
        ui.set_led_colors(st.led_model.clone().into());
        ui.set_devices(st.devices_model.clone().into());
        ui.set_hardware(st.hardware_model.clone().into());
        ui.set_profiles(st.profiles_model.clone().into());
        ui.set_sync_all(st.sync_all);
        ui.set_active_device_index(st.selected as i32);

        // Push every device's restored effect first while sync_all is off on engine
        // so individual device effects survive startup when sync_all is false.
        st.engine.send(EngineCommand::SetSyncAll(false));
        for (i, eff) in st.device_effects.iter().enumerate() {
            st.engine.send(EngineCommand::SetEffect {
                device_index: i,
                effect: eff.clone().normalized(),
            });
        }
        st.engine.send(EngineCommand::SelectPreview(st.selected));
        if st.sync_all {
            st.engine.send(EngineCommand::SetSyncAll(true));
        }

        sync_controls_from_active(&ui, &mut st);
        st.devices_model.set_vec(device_items(&st));
        sync_hardware(&ui, &st);
        sync_profiles(&ui, &st);
        set_status(
            &ui,
            format!("Adapted for {} · real-time studio ready", system_profile.summary_label()),
        );
        st.engine.send(EngineCommand::RescanHardware);
    }

    // --- Theme toggle ---
    {
        let state = Rc::clone(&state);
        ui.on_theme_toggled(move |dark| {
            let mut st = state.borrow_mut();
            st.dark_theme = dark;
            st.mark_dirty_and_schedule_save();
        });
    }

    // --- Device selection, sync & hardware filter ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_select_device(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if index < 0 || index as usize >= st.devices.len() {
                return;
            }
            let index = index as usize;
            st.selected = index;
            st.engine.send(EngineCommand::SelectPreview(index));
            sync_controls_from_active(&ui, &mut st);
            sync_devices(&ui, &st);
            st.mark_dirty_and_schedule_save();
            let name = st.devices[index].name.clone();
            set_status(&ui, format!("Editing {name}"));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_toggle_eco_fps(move |eco| {
            let Some(ui) = weak.upgrade() else { return };
            let fps = if eco { 30 } else { 60 };
            let mut st = state.borrow_mut();
            st.eco_fps = eco;
            st.engine.send(EngineCommand::SetTargetFps(fps));
            st.mark_dirty_and_schedule_save();
            set_status(
                &ui,
                if eco {
                    "Laptop Eco mode: 30 FPS to save battery"
                } else {
                    "Smooth mode: 60 FPS"
                },
            );
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_toggle_sync(move |enabled| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.sync_all = enabled;
            if enabled {
                let active = st.active_effect().clone();
                for slot in &mut st.device_effects {
                    *slot = active.clone();
                }
            }
            st.engine.send(EngineCommand::SetSyncAll(enabled));
            sync_devices(&ui, &st);
            st.mark_dirty_and_schedule_save();
            set_status(
                &ui,
                if enabled {
                    "All devices synchronized to one shared clock"
                } else {
                    "Per-device mode: customize each device independently"
                },
            );
        });
    }

    {
        let state = Rc::clone(&state);
        ui.on_tab_changed(move |tab| {
            state
                .borrow()
                .engine
                .send(EngineCommand::SetPreviewVisible(tab == 0));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_hardware_filter_changed(move |filter| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.hardware_filter = filter;
            sync_hardware(&ui, &st);
        });
    }

    // --- Effects & direction ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_effect_clicked(move |name| {
            let Some(kind) = EffectKind::from_key(name.as_str()) else {
                return;
            };
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.active_effect_mut().kind = kind;
            if kind == EffectKind::Custom {
                st.ensure_custom_leds_initialized();
            }
            st.push_active_effect_to_engine();
            ui.set_selected_effect(kind.key().into());
            ui.set_effect_description(effect_description(kind).into());
            sync_secondary_visibility(&ui, &mut st);
            refresh_summary(&ui, &st);
            sync_devices(&ui, &st);
            st.mark_dirty_and_schedule_save();
            set_status(&ui, format!("Mode: {}", kind.label()));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_direction_toggled(move |reverse| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.active_effect_mut().reverse = reverse;
            st.push_active_effect_to_engine();
            st.mark_dirty_and_schedule_save();
            set_status(
                &ui,
                if reverse { "Direction: Reverse" } else { "Direction: Forward" },
            );
        });
    }

    // --- Color studio (Primary/Secondary, Swap, Hue, RGB, Presets, HEX) ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_select_color_slot(move |secondary| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.editing_secondary = secondary;
            sync_color_controls(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_swap_colors(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let eff = st.active_effect_mut();
            std::mem::swap(&mut eff.color, &mut eff.secondary_color);
            st.push_active_effect_to_engine();
            sync_color_controls(&ui, &st);
            sync_devices(&ui, &st);
            refresh_summary(&ui, &st);
            st.mark_dirty_and_schedule_save();
            set_status(&ui, "Swapped Primary and Secondary colors");
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_hue_changed(move |hue| {
            let Some(ui) = weak.upgrade() else { return };
            let color = RgbColor::from_hsv(hue, 1.0, 1.0);
            let mut st = state.borrow_mut();
            ensure_color_visible_mode(&ui, &mut st);
            st.set_edited_color(color);
            st.push_active_effect_to_engine();
            let eff = st.active_effect();
            ui.set_primary_swatch(to_slint_color(eff.color));
            ui.set_secondary_swatch(to_slint_color(eff.secondary_color));
            ui.set_hex_text(color.to_hex().into());
            ui.set_r_channel(color.r as f32);
            ui.set_g_channel(color.g as f32);
            ui.set_b_channel(color.b as f32);
            sync_devices(&ui, &st);
            refresh_summary(&ui, &st);
            st.mark_dirty_and_schedule_save();
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_color_changed(move |r, g, b| {
            let Some(ui) = weak.upgrade() else { return };
            let color = RgbColor::new(
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
            );
            let mut st = state.borrow_mut();
            ensure_color_visible_mode(&ui, &mut st);
            st.set_edited_color(color);
            st.push_active_effect_to_engine();
            let eff = st.active_effect();
            ui.set_primary_swatch(to_slint_color(eff.color));
            ui.set_secondary_swatch(to_slint_color(eff.secondary_color));
            ui.set_hex_text(color.to_hex().into());
            ui.set_hue_deg(rgb_to_hue(color));
            sync_devices(&ui, &st);
            refresh_summary(&ui, &st);
            st.mark_dirty_and_schedule_save();
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_preset_clicked(move |hex| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(color) = RgbColor::from_hex(hex.as_str()) else {
                return;
            };
            let mut st = state.borrow_mut();
            let switched = ensure_color_visible_mode(&ui, &mut st);
            apply_edited_color(&ui, &mut st, color);
            st.mark_dirty_and_schedule_save();
            if !switched {
                set_status(&ui, format!("Color set to {}", color.to_hex()));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_hex_submitted(move |text| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            match RgbColor::from_hex(text.as_str()) {
                Some(color) => {
                    let switched = ensure_color_visible_mode(&ui, &mut st);
                    apply_edited_color(&ui, &mut st, color);
                    st.mark_dirty_and_schedule_save();
                    if !switched {
                        set_status(&ui, format!("Color set to {}", color.to_hex()));
                    }
                }
                None => {
                    let current_hex = st.edited_color().to_hex();
                    ui.set_hex_text(current_hex.into());
                    set_status(&ui, "Invalid hex color. Use #RRGGBB, for example #D97757.");
                }
            }
        });
    }

    // --- Per-LED interactive painting ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_paint_led(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            if index < 0 {
                return;
            }
            let idx = index as usize;
            let mut st = state.borrow_mut();
            st.ensure_custom_leds_initialized();
            let brush = st.edited_color();
            if let Some(slot) = st.active_effect_mut().custom_leds.get_mut(idx) {
                *slot = brush;
            }
            st.push_active_effect_to_engine();
            st.mark_dirty_and_schedule_save();
            set_status(&ui, format!("Painted LED #{} with {}", idx + 1, brush.to_hex()));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_fill_custom_leds(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let count = st.selected_led_count();
            let brush = st.edited_color();
            st.active_effect_mut().custom_leds = vec![brush; count];
            st.push_active_effect_to_engine();
            st.mark_dirty_and_schedule_save();
            set_status(&ui, format!("Filled all {count} LEDs with {}", brush.to_hex()));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_clear_custom_leds(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let count = st.selected_led_count();
            st.active_effect_mut().custom_leds = vec![RgbColor::BLACK; count];
            st.push_active_effect_to_engine();
            st.mark_dirty_and_schedule_save();
            set_status(&ui, "Cleared all custom LEDs");
        });
    }

    // --- Brightness & speed ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_brightness_changed(move |value| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.active_effect_mut().brightness = value.clamp(0.0, 1.0);
            st.push_active_effect_to_engine();
            refresh_summary(&ui, &st);
            st.mark_dirty_and_schedule_save();
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_speed_changed(move |value| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.active_effect_mut().speed = value.clamp(0.05, 5.0);
            st.push_active_effect_to_engine();
            refresh_summary(&ui, &st);
            st.mark_dirty_and_schedule_save();
        });
    }

    // --- WLED LAN (UDP DRGB) add / remove ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_add_wled(move |name, host, leds| {
            let Some(ui) = weak.upgrade() else { return };
            let cfg = match validate_wled_input(name.as_str(), host.as_str(), leds.as_str()) {
                Ok(c) => c,
                Err(msg) => {
                    set_status(&ui, msg);
                    return;
                }
            };
            let mut st = state.borrow_mut();
            if st.wled_devices.len() >= MAX_WLED_DEVICES {
                set_status(&ui, format!("Maximum of {MAX_WLED_DEVICES} WLED devices reached."));
                return;
            }
            let dev_id = cfg.device_id();
            if st.wled_devices.iter().any(|w| w.device_id() == dev_id) {
                set_status(&ui, format!("WLED controller {dev_id} is already added."));
                return;
            }
            let Some(addr) = cfg.socket_addr() else {
                set_status(&ui, "Invalid WLED socket address.");
                return;
            };
            let wled = match WledDevice::connect(cfg.name.clone(), addr, cfg.led_count) {
                Ok(d) => d,
                Err(err) => {
                    set_status(&ui, format!("Could not add WLED controller: {err}"));
                    return;
                }
            };
            let info = wled.info().clone();
            let effect = st.active_effect().clone().normalized();

            st.wled_devices.push(cfg.clone());
            if st.using_preview_devices {
                st.using_preview_devices = false;
                ui.set_using_preview_devices(false);
                st.devices = vec![info];
                st.device_effects = vec![effect.clone()];
                st.selected = 0;
                st.engine.send(EngineCommand::ReplaceDevices {
                    devices: vec![Box::new(wled)],
                    effects: vec![effect],
                    selected: 0,
                });
            } else {
                st.devices.push(info);
                st.device_effects.push(effect.clone());
                st.selected = st.devices.len() - 1;
                st.engine.send(EngineCommand::AddDevice {
                    device: Box::new(wled),
                    effect,
                });
            }

            ui.set_wled_name("".into());
            ui.set_wled_host("".into());
            ui.set_wled_leds("60".into());
            ui.set_active_device_index(st.selected as i32);
            sync_controls_from_active(&ui, &mut st);
            sync_devices(&ui, &st);
            st.mark_dirty_and_schedule_save();
            set_status(&ui, format!("Added WLED \"{}\" ({addr} · {} LEDs)", cfg.name, cfg.led_count));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_remove_device(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if index < 0 || index as usize >= st.devices.len() {
                return;
            }
            let target_id = st.devices[index as usize].id.0.clone();
            if !target_id.starts_with("wled:") {
                return;
            }
            let removed_name = st.devices[index as usize].name.clone();
            let mut prior_effects: BTreeMap<String, EffectSpec> = BTreeMap::new();
            for (i, info) in st.devices.iter().enumerate() {
                if let Some(eff) = st.device_effects.get(i) {
                    prior_effects.insert(info.id.0.clone(), eff.clone());
                }
            }

            st.wled_devices.retain(|w| w.device_id() != target_id);
            let mut next_devices = DriverRegistry::default().probe_writable_devices(&st.hardware);
            next_devices.extend(connect_wled_configs(&st.wled_devices));
            let using_preview = next_devices.is_empty();
            if using_preview {
                next_devices = adaptive_demo_devices(st.machine_kind);
            }

            let next_infos: Vec<DeviceInfo> = next_devices.iter().map(|d| d.info().clone()).collect();
            let next_effects: Vec<EffectSpec> = next_infos
                .iter()
                .map(|info| {
                    prior_effects
                        .get(&info.id.0)
                        .cloned()
                        .unwrap_or_default()
                        .normalized()
                })
                .collect();

            st.using_preview_devices = using_preview;
            st.devices = next_infos;
            st.device_effects = next_effects.clone();
            st.selected = 0;

            ui.set_using_preview_devices(using_preview);
            if using_preview {
                ui.set_preview_notice(preview_notice_for_hardware(&st.hardware).into());
            }
            ui.set_active_device_index(0);

            st.engine.send(EngineCommand::ReplaceDevices {
                devices: next_devices,
                effects: next_effects,
                selected: 0,
            });
            sync_controls_from_active(&ui, &mut st);
            sync_devices(&ui, &st);
            st.mark_dirty_and_schedule_save();
            set_status(&ui, format!("Removed WLED \"{removed_name}\""));
        });
    }

    // --- Non-blocking hardware rescan ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_rescan(move || {
            let Some(ui) = weak.upgrade() else { return };
            set_status(&ui, "Scanning HID/USB buses and running processes in background…");
            state.borrow().engine.send(EngineCommand::RescanHardware);
        });
    }

    // --- Profiles ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_save_profile(move |name| {
            let Some(ui) = weak.upgrade() else { return };
            let validated = match validate_profile_name(name.as_str()) {
                Ok(v) => v,
                Err(msg) => {
                    set_status(&ui, msg);
                    return;
                }
            };
            let mut st = state.borrow_mut();
            let mut updated = st.profiles.clone();
            let profile = Profile::new(validated.clone(), st.active_effect().clone());
            let replaced = match updated
                .iter_mut()
                .find(|p| p.name.eq_ignore_ascii_case(&validated))
            {
                Some(existing) => {
                    *existing = profile;
                    true
                }
                None => {
                    updated.push(profile);
                    false
                }
            };
            match persist_profiles(&st.profiles_dir, &st.profiles_path, &updated) {
                Ok(()) => {
                    st.profiles = updated;
                    sync_profiles(&ui, &st);
                    ui.set_profile_name("".into());
                    set_status(
                        &ui,
                        format!(
                            "{} profile \"{validated}\"",
                            if replaced { "Updated" } else { "Saved" }
                        ),
                    );
                }
                Err(err) => {
                    set_status(&ui, format!("Could not save profile: {err}"));
                }
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_load_profile(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if index < 0 || index as usize >= st.profiles.len() {
                return;
            }
            let profile = st.profiles[index as usize].clone();
            apply_effect(&ui, &mut st, profile.effect.clone());
            st.mark_dirty_and_schedule_save();
            ui.set_profile_name(profile.name.clone().into());
            set_status(&ui, format!("Loaded profile \"{}\"", profile.name));
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_delete_profile(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if index < 0 || index as usize >= st.profiles.len() {
                return;
            }
            let mut updated = st.profiles.clone();
            let removed = updated.remove(index as usize);
            match persist_profiles(&st.profiles_dir, &st.profiles_path, &updated) {
                Ok(()) => {
                    st.profiles = updated;
                    sync_profiles(&ui, &st);
                    set_status(&ui, format!("Deleted profile \"{}\"", removed.name));
                }
                Err(err) => {
                    set_status(&ui, format!("Could not delete profile: {err}"));
                }
            }
        });
    }

    // --- Software updates (verified GitHub Releases + user-consented restart) ---
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_check_updates(move || {
            let Some(ui) = weak.upgrade() else { return };
            trigger_update_check(&ui, &state, false);
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_install_update(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (info, busy) = {
                let st = state.borrow();
                if st.update_ready {
                    return;
                }
                let Some(info) = st.available_update.clone() else {
                    return;
                };
                if st.update_busy.swap(true, Ordering::AcqRel) {
                    return;
                }
                (info, Arc::clone(&st.update_busy))
            };

            ui.set_update_state(4);
            ui.set_update_progress(0.0);
            ui.set_update_detail(format!("Downloading v{}…", info.version).into());
            set_status(&ui, format!("Downloading Chromix v{}…", info.version));

            let thread_weak = ui.as_weak();
            let thread_busy = Arc::clone(&busy);
            let version_label = info.version.clone();
            let spawn_res = std::thread::Builder::new()
                .name("chromix-update-install".into())
                .spawn(move || {
                    let progress_weak = thread_weak.clone();
                    let result = updater::download_and_install_update(&info, move |stage| {
                        let w = progress_weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = w.upgrade() else { return };
                            match stage {
                                updater::DownloadStage::Downloading { downloaded, total } => {
                                    let frac = if total > 0 {
                                        (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
                                    let total_mb = total as f64 / (1024.0 * 1024.0);
                                    ui.set_update_state(4);
                                    ui.set_update_progress(frac);
                                    ui.set_update_detail(
                                        if total > 0 {
                                            format!("Downloading {dl_mb:.1} / {total_mb:.1} MB")
                                        } else {
                                            format!("Downloading {dl_mb:.1} MB")
                                        }
                                        .into(),
                                    );
                                }
                                updater::DownloadStage::Verifying => {
                                    ui.set_update_state(5);
                                    ui.set_update_progress(1.0);
                                    ui.set_update_detail("Verifying SHA-256 checksum…".into());
                                }
                                updater::DownloadStage::Replacing => {
                                    ui.set_update_state(5);
                                    ui.set_update_progress(1.0);
                                    ui.set_update_detail("Installing chromix.exe…".into());
                                }
                            }
                        });
                    });

                    thread_busy.store(false, Ordering::Release);
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = thread_weak.upgrade() else { return };
                        let Some(state_rc) = UI_STATE.with(|cell| cell.borrow().clone()) else {
                            return;
                        };
                        match result {
                            Ok(()) => {
                                state_rc.borrow_mut().update_ready = true;
                                ui.set_update_state(6);
                                ui.set_update_progress(1.0);
                                ui.set_update_detail(
                                    format!("v{version_label} verified and installed").into(),
                                );
                                ui.set_update_modal_open(true);
                                set_status(
                                    &ui,
                                    format!(
                                        "Update v{version_label} ready — restart when convenient"
                                    ),
                                );
                            }
                            Err(err) => {
                                ui.set_update_state(7);
                                ui.set_update_detail(err.to_string().into());
                                set_status(&ui, "Update failed");
                            }
                        }
                    });
                });

            if let Err(err) = spawn_res {
                busy.store(false, Ordering::Release);
                ui.set_update_state(7);
                ui.set_update_detail(format!("Could not start update thread: {err}").into());
            }
        });
    }

    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
        ui.on_restart_for_update(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut st = state.borrow_mut();
                if !st.update_ready || st.restarting {
                    return;
                }
                st.restarting = true;
                st.flush_settings_now();
            }

            match updater::spawn_restarted_app() {
                Ok(()) => {
                    let _ = slint::quit_event_loop();
                }
                Err(err) => {
                    state.borrow_mut().restarting = false;
                    ui.set_update_state(7);
                    ui.set_update_detail(
                        format!(
                            "Could not relaunch Chromix automatically: {err}. Please close and open Chromix manually."
                        )
                        .into(),
                    );
                }
            }
        });
    }

    // One-shot silent background update check 2 seconds after startup.
    {
        let weak = ui.as_weak();
        let state_for_timer = Rc::clone(&state);
        state.borrow().startup_update_timer.start(
            TimerMode::SingleShot,
            Duration::from_secs(2),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                trigger_update_check(&ui, &state_for_timer, true);
            },
        );
    }

    ui.run()
        .map_err(|err| anyhow::anyhow!("UI event loop error: {err}"))?;

    // Flush any pending debounced settings save synchronously before shutdown.
    state.borrow_mut().flush_settings_now();

    UI_STATE.with(|cell| {
        cell.borrow_mut().take();
    });
    Ok(())
}

fn trigger_update_check(ui: &AppWindow, state: &Rc<RefCell<AppState>>, silent_errors: bool) {
    let busy = {
        let st = state.borrow();
        if st.update_ready || st.update_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        Arc::clone(&st.update_busy)
    };

    if !silent_errors {
        ui.set_update_state(1);
        ui.set_update_detail("Checking GitHub Releases…".into());
    }

    let thread_weak = ui.as_weak();
    let thread_busy = Arc::clone(&busy);
    let spawn_res = std::thread::Builder::new()
        .name("chromix-update-check".into())
        .spawn(move || {
            let result = updater::check_latest_release();
            thread_busy.store(false, Ordering::Release);

            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = thread_weak.upgrade() else { return };
                let Some(state_rc) = UI_STATE.with(|cell| cell.borrow().clone()) else {
                    return;
                };
                match result {
                    Ok(updater::CheckOutcome::UpToDate) => {
                        if !silent_errors {
                            ui.set_update_state(2);
                            ui.set_update_detail("Up to date".into());
                        }
                    }
                    Ok(updater::CheckOutcome::Available(info)) => {
                        let size_mb = info.binary_size as f64 / (1024.0 * 1024.0);
                        let version_label = format!("v{}", info.version);
                        state_rc.borrow_mut().available_update = Some(info.clone());
                        ui.set_update_latest_version(version_label.clone().into());
                        ui.set_update_notes(info.notes.into());
                        ui.set_update_size_text(format!("{size_mb:.2} MB").into());
                        ui.set_update_state(3);
                        set_status(&ui, format!("Update {version_label} available"));
                    }
                    Err(err) => {
                        if silent_errors {
                            tracing::debug!(error = %err, "Background update check skipped");
                        } else {
                            ui.set_update_state(7);
                            ui.set_update_detail(err.to_string().into());
                        }
                    }
                }
            });
        });

    if let Err(err) = spawn_res {
        busy.store(false, Ordering::Release);
        if !silent_errors {
            ui.set_update_state(7);
            ui.set_update_detail(format!("Could not start update check: {err}").into());
        }
    }
}
