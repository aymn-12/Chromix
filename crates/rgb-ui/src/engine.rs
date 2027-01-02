//! Dedicated real-time lighting engine and non-blocking hardware scanner.
//!
//! Runs the ~60 Hz effect engine on its own OS thread so the Slint UI thread
//! never stalls on device writes, and runs HID/USB bus scans on a separate
//! background thread so rescanning never drops engine or UI frames.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rgb_core::{
    EffectKind, EffectSpec, PhaseClock, RgbColor, render_effect_into, render_effect_spatial_into,
};
use rgb_hal::{
    ConflictProcess, DetectedHardware, DeviceInfo, LedLayout, RgbDevice, detect_conflicts,
    scan_hardware,
};
use rgb_plugins::PluginManifest;

use crate::keyboard::keyboard_spatial_x;
use crate::storage::load_trusted_plugins;

/// Minimum interval between preview pushes to the GUI (~25 FPS cap).
/// Hardware devices still receive updates at the full engine target FPS.
const UI_PREVIEW_MIN_INTERVAL: Duration = Duration::from_millis(40);

/// Snapshot of the selected device's latest rendered LED frame and measured FPS.
#[derive(Clone, Debug)]
pub struct PreviewUpdate {
    pub colors: Vec<RgbColor>,
    pub fps: Option<f32>,
}

/// Completed read-only bus scan + software conflict + plugin manifest scan.
#[derive(Clone, Debug)]
pub struct ScanUpdate {
    pub hardware: Vec<DetectedHardware>,
    pub conflicts: Vec<ConflictProcess>,
    pub plugins: Vec<PluginManifest>,
}

/// Commands sent from the UI thread to the real-time engine thread.
pub enum EngineCommand {
    /// Switch between synchronized group mode (`true`) and per-device mode (`false`).
    SetSyncAll(bool),
    /// Update the active effect (shared when synced, or for `device_index` when individual).
    SetEffect {
        device_index: usize,
        effect: EffectSpec,
    },
    /// Choose which device's rendered frame is streamed to the live preview.
    SelectPreview(usize),
    /// Pause or resume UI preview pushes when switching away from/back to the Studio tab.
    SetPreviewVisible(bool),
    /// Adjust the real-time engine target frame rate (e.g., 30 FPS eco on laptop battery vs 60 FPS).
    SetTargetFps(u32),
    /// Trigger an asynchronous read-only hardware/conflict/plugin scan.
    RescanHardware,
    /// Hot-add a device (for example a WLED LAN controller) to the running engine.
    AddDevice {
        device: Box<dyn RgbDevice>,
        effect: EffectSpec,
    },
    /// Replace the engine's active device set atomically (e.g. when removing the
    /// last real device or transitioning out of virtual preview mode).
    ReplaceDevices {
        devices: Vec<Box<dyn RgbDevice>>,
        effects: Vec<EffectSpec>,
        selected: usize,
    },
    /// Stop the engine loop cleanly.
    Shutdown,
}

/// Coalescing mailbox shared between the engine thread and the UI event loop.
///
/// Storing only the most recent frame prevents unbounded backlog if the UI
/// momentarily pauses (for example during window resize or modal dialogs).
#[derive(Default)]
pub struct EngineMailbox {
    pub preview: Mutex<Option<PreviewUpdate>>,
    pub scan: Mutex<Option<ScanUpdate>>,
}

/// Handle owned by the UI to communicate with the background real-time engine.
pub struct EngineHandle {
    tx: Sender<EngineCommand>,
    device_infos: Vec<DeviceInfo>,
    worker: Option<JoinHandle<()>>,
}

impl EngineHandle {
    /// Spawn the real-time lighting engine on a dedicated OS thread.
    pub fn spawn<F>(
        devices: Vec<Box<dyn RgbDevice>>,
        initial_effect: EffectSpec,
        initial_fps: u32,
        mailbox: Arc<EngineMailbox>,
        notify_ui: F,
    ) -> anyhow::Result<Self>
    where
        F: Fn() + Send + Sync + 'static,
    {
        let device_infos: Vec<DeviceInfo> = devices.iter().map(|d| d.info().clone()).collect();
        let (tx, rx) = mpsc::channel();
        let notifier = Arc::new(notify_ui);

        let worker = thread::Builder::new()
            .name("rgb-realtime-engine".to_string())
            .spawn(move || {
                run_engine_loop(
                    devices,
                    initial_effect.normalized(),
                    initial_fps,
                    rx,
                    mailbox,
                    notifier,
                );
            })?;

        Ok(Self {
            tx,
            device_infos,
            worker: Some(worker),
        })
    }

    pub fn device_infos(&self) -> &[DeviceInfo] {
        &self.device_infos
    }

    pub fn send(&self, cmd: EngineCommand) {
        if let Err(err) = self.tx.send(cmd) {
            tracing::warn!("Engine command dropped (worker stopped): {err}");
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(EngineCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn build_spatial_coords(devices: &[Box<dyn RgbDevice>]) -> Vec<Option<Vec<f32>>> {
    devices
        .iter()
        .map(|d| {
            let info = d.info();
            if info.capabilities.layout == LedLayout::KeyboardMatrix {
                Some(keyboard_spatial_x(info.led_count))
            } else {
                None
            }
        })
        .collect()
}

fn render_device_frame(
    device: &dyn RgbDevice,
    spatial_x: Option<&[f32]>,
    spec: &EffectSpec,
    phase: f64,
    out: &mut Vec<RgbColor>,
) {
    let info = device.info();
    if info.capabilities.monochrome {
        let mono_spec = EffectSpec {
            kind: if spec.kind == EffectKind::Breathing {
                EffectKind::Breathing
            } else {
                EffectKind::Solid
            },
            color: RgbColor::new(250, 249, 245),
            brightness: spec.brightness,
            speed: spec.speed,
            ..EffectSpec::default()
        };
        render_effect_into(&mono_spec, info.led_count, phase, 0.0, out);
    } else if let Some(coords) = spatial_x {
        render_effect_spatial_into(spec, coords, phase, 0.0, out);
    } else {
        render_effect_into(spec, info.led_count, phase, 0.0, out);
    }
}

fn run_engine_loop(
    devices: Vec<Box<dyn RgbDevice>>,
    initial_effect: EffectSpec,
    initial_fps: u32,
    rx: Receiver<EngineCommand>,
    mailbox: Arc<EngineMailbox>,
    notify_ui: Arc<dyn Fn() + Send + Sync>,
) {
    let mut sync_all = false;
    let mut shared_effect = initial_effect.clone();
    let mut device_effects: Vec<EffectSpec> = vec![initial_effect; devices.len()];
    let mut device_clocks: Vec<PhaseClock> = vec![PhaseClock::new(); devices.len()];
    let mut device_spatial: Vec<Option<Vec<f32>>> = build_spatial_coords(&devices);
    let mut shared_clock = PhaseClock::new();
    let mut selected_preview: usize = 0;
    let mut preview_visible = true;
    let mut dirty = true;
    let mut idle_reported = false;

    let mut frame_interval = fps_to_interval(initial_fps);
    let scan_in_flight = Arc::new(AtomicBool::new(false));
    let mut frame_buf: Vec<RgbColor> = Vec::with_capacity(96);
    let mut preview_buf: Vec<RgbColor> = Vec::with_capacity(96);
    let mut last_device_frames: Vec<Vec<RgbColor>> = vec![Vec::new(); devices.len()];
    let mut last_sent_preview: Vec<RgbColor> = Vec::new();
    let mut last_ui_push = Instant::now() - UI_PREVIEW_MIN_INTERVAL;
    let mut last_reported_fps: Option<u32> = None;

    let mut last_tick = Instant::now();
    let mut next_tick = Instant::now() + frame_interval;
    let mut fps_window_start = Instant::now();
    let mut fps_frames: u32 = 0;

    let mut devices = devices;
    let apply_cmd = |cmd: EngineCommand,
                     devices: &mut Vec<Box<dyn RgbDevice>>,
                     sync_all: &mut bool,
                     shared_effect: &mut EffectSpec,
                     device_effects: &mut Vec<EffectSpec>,
                     device_clocks: &mut Vec<PhaseClock>,
                     device_spatial: &mut Vec<Option<Vec<f32>>>,
                     last_device_frames: &mut Vec<Vec<RgbColor>>,
                     last_sent_preview: &mut Vec<RgbColor>,
                     shared_clock: &PhaseClock,
                     selected_preview: &mut usize,
                     preview_visible: &mut bool,
                     frame_interval: &mut Duration,
                     next_tick: &mut Instant,
                     dirty: &mut bool,
                     idle_reported: &mut bool|
     -> bool {
        match cmd {
            EngineCommand::SetSyncAll(enabled) => {
                *sync_all = enabled;
                if *sync_all {
                    if let Some(eff) = device_effects.get(*selected_preview).cloned() {
                        *shared_effect = eff.normalized();
                    }
                } else {
                    for eff in device_effects.iter_mut() {
                        *eff = shared_effect.clone();
                    }
                    let current_phase = *shared_clock;
                    for clk in device_clocks.iter_mut() {
                        *clk = current_phase;
                    }
                }
                *dirty = true;
                *idle_reported = false;
            }
            EngineCommand::SetEffect {
                device_index,
                effect,
            } => {
                let normalized = effect.normalized();
                if *sync_all {
                    *shared_effect = normalized.clone();
                    for eff in device_effects.iter_mut() {
                        *eff = normalized.clone();
                    }
                } else if let Some(slot) = device_effects.get_mut(device_index) {
                    *slot = normalized;
                }
                *dirty = true;
                *idle_reported = false;
            }
            EngineCommand::SelectPreview(index) => {
                if index < device_effects.len() {
                    *selected_preview = index;
                    *dirty = true;
                }
            }
            EngineCommand::SetPreviewVisible(visible) => {
                *preview_visible = visible;
                if visible {
                    *dirty = true;
                }
            }
            EngineCommand::SetTargetFps(fps) => {
                *frame_interval = fps_to_interval(fps);
                *next_tick = Instant::now() + *frame_interval;
                *dirty = true;
            }
            EngineCommand::RescanHardware => {
                spawn_background_scan(&scan_in_flight, &mailbox, &notify_ui);
            }
            EngineCommand::AddDevice { device, effect } => {
                let spatial = if device.info().capabilities.layout == LedLayout::KeyboardMatrix {
                    Some(keyboard_spatial_x(device.info().led_count))
                } else {
                    None
                };
                devices.push(device);
                device_effects.push(effect.normalized());
                device_clocks.push(*shared_clock);
                device_spatial.push(spatial);
                last_device_frames.push(Vec::new());
                *selected_preview = devices.len().saturating_sub(1);
                last_sent_preview.clear();
                *dirty = true;
                *idle_reported = false;
            }
            EngineCommand::ReplaceDevices {
                devices: next_devices,
                effects: next_effects,
                selected,
            } => {
                let count = next_devices.len();
                *device_spatial = build_spatial_coords(&next_devices);
                *devices = next_devices;
                device_effects.clear();
                for i in 0..count {
                    let eff = next_effects
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| shared_effect.clone())
                        .normalized();
                    device_effects.push(eff);
                }
                if let Some(first) = device_effects.get(selected.min(count.saturating_sub(1))) {
                    *shared_effect = first.clone();
                }
                device_clocks.clear();
                device_clocks.resize(count, *shared_clock);
                last_device_frames.clear();
                last_device_frames.resize(count, Vec::new());
                *selected_preview = if count == 0 {
                    0
                } else {
                    selected.min(count - 1)
                };
                last_sent_preview.clear();
                *dirty = true;
                *idle_reported = false;
            }
            EngineCommand::Shutdown => return false,
        }
        true
    };

    loop {
        // Drain all pending UI commands without blocking.
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    if !apply_cmd(
                        cmd,
                        &mut devices,
                        &mut sync_all,
                        &mut shared_effect,
                        &mut device_effects,
                        &mut device_clocks,
                        &mut device_spatial,
                        &mut last_device_frames,
                        &mut last_sent_preview,
                        &shared_clock,
                        &mut selected_preview,
                        &mut preview_visible,
                        &mut frame_interval,
                        &mut next_tick,
                        &mut dirty,
                        &mut idle_reported,
                    ) {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }

        let any_animated = if devices.is_empty() {
            false
        } else if sync_all {
            shared_effect.kind.is_animated()
        } else {
            device_effects.iter().any(|e| e.kind.is_animated())
        };

        // Zero-CPU/GPU sleep when no devices exist or every device is static and clean.
        if !any_animated && !dirty {
            if !idle_reported {
                if let Ok(mut slot) = mailbox.preview.lock() {
                    *slot = Some(PreviewUpdate {
                        colors: last_sent_preview.clone(),
                        fps: Some(0.0),
                    });
                }
                last_reported_fps = Some(0);
                idle_reported = true;
                notify_ui();
            }
            match rx.recv() {
                Ok(cmd) => {
                    if !apply_cmd(
                        cmd,
                        &mut devices,
                        &mut sync_all,
                        &mut shared_effect,
                        &mut device_effects,
                        &mut device_clocks,
                        &mut device_spatial,
                        &mut last_device_frames,
                        &mut last_sent_preview,
                        &shared_clock,
                        &mut selected_preview,
                        &mut preview_visible,
                        &mut frame_interval,
                        &mut next_tick,
                        &mut dirty,
                        &mut idle_reported,
                    ) {
                        return;
                    }
                    last_tick = Instant::now();
                    next_tick = last_tick + frame_interval;
                    fps_window_start = last_tick;
                    fps_frames = 0;
                    continue;
                }
                Err(_) => return,
            }
        }

        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f64();
        last_tick = now;

        let shared_phase = shared_clock.advance(dt, shared_effect.speed);
        preview_buf.clear();

        for (index, device) in devices.iter_mut().enumerate() {
            let (spec, phase) = if sync_all {
                (&shared_effect, shared_phase)
            } else {
                let spec = &device_effects[index];
                let phase = device_clocks[index].advance(dt, spec.speed);
                (spec, phase)
            };

            let spatial_x = device_spatial
                .get(index)
                .and_then(|opt| opt.as_deref());
            render_device_frame(device.as_ref(), spatial_x, spec, phase, &mut frame_buf);
            if last_device_frames.get(index).map(Vec::as_slice) != Some(frame_buf.as_slice()) {
                if let Err(err) = device.write_frame(&frame_buf) {
                    tracing::warn!("Frame rejected by {}: {err}", device.info().name);
                }
                if let Some(prev) = last_device_frames.get_mut(index) {
                    prev.clear();
                    prev.extend_from_slice(&frame_buf);
                }
            }
            if index == selected_preview {
                preview_buf.clear();
                preview_buf.extend_from_slice(&frame_buf);
            }
        }

        if devices.is_empty() {
            last_sent_preview.clear();
            if let Ok(mut slot) = mailbox.preview.lock() {
                *slot = Some(PreviewUpdate {
                    colors: Vec::new(),
                    fps: Some(0.0),
                });
            }
            last_reported_fps = Some(0);
            idle_reported = true;
            dirty = false;
            notify_ui();
            continue;
        }

        fps_frames += 1;
        let fps_elapsed = fps_window_start.elapsed();
        let fps = if any_animated && fps_elapsed >= Duration::from_millis(500) {
            let measured = fps_frames as f32 / fps_elapsed.as_secs_f32();
            fps_frames = 0;
            fps_window_start = Instant::now();
            let rounded = measured.round() as u32;
            if last_reported_fps != Some(rounded) {
                last_reported_fps = Some(rounded);
                Some(measured)
            } else {
                None
            }
        } else {
            None
        };

        let preview_changed = preview_buf != last_sent_preview;
        let should_push_preview = preview_visible
            && preview_changed
            && (dirty || now.duration_since(last_ui_push) >= UI_PREVIEW_MIN_INTERVAL);

        if should_push_preview || fps.is_some() {
            let colors_to_send = if should_push_preview {
                last_sent_preview.clear();
                last_sent_preview.extend_from_slice(&preview_buf);
                last_ui_push = now;
                last_sent_preview.clone()
            } else {
                last_sent_preview.clone()
            };

            if let Ok(mut slot) = mailbox.preview.lock() {
                *slot = Some(PreviewUpdate {
                    colors: colors_to_send,
                    fps,
                });
            }
            notify_ui();
        }

        dirty = false;

        let sleep_now = Instant::now();
        if next_tick > sleep_now {
            thread::sleep(next_tick - sleep_now);
            next_tick += frame_interval;
        } else {
            // Fell behind (e.g. system sleep): reset schedule instead of bursting.
            next_tick = sleep_now + frame_interval;
        }
    }
}

fn fps_to_interval(fps: u32) -> Duration {
    let clamped = fps.clamp(10, 120);
    Duration::from_secs_f64(1.0 / clamped as f64)
}

fn spawn_background_scan(
    in_flight: &Arc<AtomicBool>,
    mailbox: &Arc<EngineMailbox>,
    notify_ui: &Arc<dyn Fn() + Send + Sync>,
) {
    if in_flight.swap(true, Ordering::AcqRel) {
        return;
    }
    let flag = Arc::clone(in_flight);
    let mailbox = Arc::clone(mailbox);
    let notify = Arc::clone(notify_ui);

    let spawn_res = thread::Builder::new()
        .name("rgb-bus-scanner".to_string())
        .spawn(move || {
            let hardware = scan_hardware();
            let conflicts = detect_conflicts();
            let plugins = load_trusted_plugins();
            if let Ok(mut slot) = mailbox.scan.lock() {
                *slot = Some(ScanUpdate {
                    hardware,
                    conflicts,
                    plugins,
                });
            }
            flag.store(false, Ordering::Release);
            notify();
        });

    if let Err(err) = spawn_res {
        tracing::warn!("Could not spawn hardware scanner thread: {err}");
        in_flight.store(false, Ordering::Release);
    }
}
