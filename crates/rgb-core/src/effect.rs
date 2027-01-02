use serde::{Deserialize, Serialize};

use crate::color::RgbColor;

/// Built-in lighting effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Solid,
    Gradient,
    Breathing,
    Rainbow,
    Wave,
    Comet,
    Spectrum,
    Custom,
}

impl EffectKind {
    pub const ALL: [EffectKind; 8] = [
        EffectKind::Solid,
        EffectKind::Gradient,
        EffectKind::Breathing,
        EffectKind::Rainbow,
        EffectKind::Wave,
        EffectKind::Comet,
        EffectKind::Spectrum,
        EffectKind::Custom,
    ];

    /// Stable identifier used between the UI, profiles, and the CLI.
    pub fn key(self) -> &'static str {
        match self {
            EffectKind::Solid => "solid",
            EffectKind::Gradient => "gradient",
            EffectKind::Breathing => "breathing",
            EffectKind::Rainbow => "rainbow",
            EffectKind::Wave => "wave",
            EffectKind::Comet => "comet",
            EffectKind::Spectrum => "spectrum",
            EffectKind::Custom => "custom",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "solid" => Some(EffectKind::Solid),
            "gradient" => Some(EffectKind::Gradient),
            "breathing" => Some(EffectKind::Breathing),
            "rainbow" => Some(EffectKind::Rainbow),
            "wave" => Some(EffectKind::Wave),
            "comet" => Some(EffectKind::Comet),
            "spectrum" => Some(EffectKind::Spectrum),
            "custom" => Some(EffectKind::Custom),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Solid => "Solid",
            EffectKind::Gradient => "Gradient",
            EffectKind::Breathing => "Breathing",
            EffectKind::Rainbow => "Rainbow",
            EffectKind::Wave => "Wave",
            EffectKind::Comet => "Comet",
            EffectKind::Spectrum => "Spectrum",
            EffectKind::Custom => "Custom LEDs",
        }
    }

    /// Returns `true` when the effect changes over time without user input.
    /// Static effects allow the real-time engine and UI preview to sleep at 0% CPU/GPU.
    pub const fn is_animated(self) -> bool {
        !matches!(self, EffectKind::Solid | EffectKind::Gradient | EffectKind::Custom)
    }

    /// Returns `true` when the effect blends or displays `secondary_color`.
    pub const fn uses_secondary_color(self) -> bool {
        matches!(self, EffectKind::Gradient | EffectKind::Wave | EffectKind::Comet)
    }

    /// Returns `true` when `EffectSpec::reverse` changes the rendered output.
    pub const fn uses_direction(self) -> bool {
        matches!(
            self,
            EffectKind::Gradient | EffectKind::Rainbow | EffectKind::Wave | EffectKind::Comet
        )
    }
}

fn default_secondary_color() -> RgbColor {
    RgbColor::new(156, 135, 245) // Claude chart-2 lavender
}

/// Parameters of the active effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectSpec {
    pub kind: EffectKind,
    pub color: RgbColor,
    /// Secondary color used by Gradient, Wave, Breathing, and Comet.
    #[serde(default = "default_secondary_color")]
    pub secondary_color: RgbColor,
    /// Reverse animation / gradient direction.
    #[serde(default)]
    pub reverse: bool,
    /// Speed multiplier, typical range `0.1..=3.0`.
    pub speed: f32,
    /// Global brightness `0.0..=1.0`.
    pub brightness: f32,
    /// Per-LED colors used when `kind == EffectKind::Custom`.
    #[serde(default)]
    pub custom_leds: Vec<RgbColor>,
}

impl Default for EffectSpec {
    fn default() -> Self {
        Self {
            kind: EffectKind::Rainbow,
            color: RgbColor::new(217, 119, 87),
            secondary_color: default_secondary_color(),
            reverse: false,
            speed: 1.0,
            brightness: 0.9,
            custom_leds: Vec::new(),
        }
    }
}

impl EffectSpec {
    /// Clamp user-controlled values into safe finite ranges.
    pub fn normalized(mut self) -> Self {
        self.speed = sanitize_f32(self.speed, 1.0, 0.05, 5.0);
        self.brightness = sanitize_f32(self.brightness, 0.9, 0.0, 1.0);
        self
    }
}

fn sanitize_f32(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

/// Monotonic `f64` phase accumulator for long-running real-time loops.
///
/// Integrating `dt * speed` avoids phase jumps when the user adjusts speed and
/// preserves sub-millisecond precision across days of continuous uptime.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhaseClock {
    phase_s: f64,
}

impl PhaseClock {
    pub const fn new() -> Self {
        Self { phase_s: 0.0 }
    }

    /// Advance the phase by `dt_s * speed`, ignoring non-finite or negative steps.
    pub fn advance(&mut self, dt_s: f64, speed: f32) -> f64 {
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(1.0)
        } else {
            0.0
        };
        let spd = sanitize_f32(speed, 1.0, 0.05, 5.0) as f64;
        self.phase_s += dt * spd;
        self.phase_s
    }

    pub const fn phase(&self) -> f64 {
        self.phase_s
    }
}

/// Render one frame of `spec` directly into `out`, reusing its allocation.
///
/// `phase_s` is the speed-integrated phase (for example from [`PhaseClock`]).
pub fn render_effect_into(
    spec: &EffectSpec,
    led_count: usize,
    phase_s: f64,
    phase_offset_s: f64,
    out: &mut Vec<RgbColor>,
) {
    out.clear();
    if led_count == 0 {
        return;
    }
    out.reserve(led_count);

    let brightness = sanitize_f32(spec.brightness, 0.9, 0.0, 1.0);
    let base_phase = if phase_s.is_finite() { phase_s } else { 0.0 };
    let offset = if phase_offset_s.is_finite() {
        phase_offset_s
    } else {
        0.0
    };
    let p = base_phase + offset;
    let dir = if spec.reverse { -1.0 } else { 1.0 };

    match spec.kind {
        EffectKind::Solid => {
            out.resize(led_count, spec.color.scale(brightness));
        }

        EffectKind::Gradient => {
            let denom = (led_count.saturating_sub(1)).max(1) as f32;
            for i in 0..led_count {
                let raw_t = i as f32 / denom;
                let t = if spec.reverse { 1.0 - raw_t } else { raw_t };
                out.push(spec.color.lerp(spec.secondary_color, t).scale(brightness));
            }
        }

        EffectKind::Breathing => {
            // About one breath every 4 phase-seconds.
            let wave = ((p * std::f64::consts::TAU * 0.25).sin() * 0.5 + 0.5) as f32;
            let level = 0.12 + 0.88 * wave;
            out.resize(led_count, spec.color.scale(brightness * level));
        }

        EffectKind::Rainbow => {
            // Full hue rotation every 4 phase-seconds, spread across the strip.
            let base = (p * dir * 90.0).rem_euclid(360.0) as f32;
            let inv_len = 360.0 / led_count as f32;
            for i in 0..led_count {
                let hue = base + i as f32 * inv_len;
                out.push(RgbColor::from_hsv(hue, 1.0, brightness));
            }
        }

        EffectKind::Wave => {
            let phase_rad = (p * dir * 3.2).rem_euclid(std::f64::consts::TAU);
            for i in 0..led_count {
                let x = i as f64 * 0.45;
                let wave = (((x - phase_rad).sin() * 0.5 + 0.5).powf(1.6)) as f32;
                let blended = spec.secondary_color.lerp(spec.color, wave);
                out.push(blended.scale(brightness));
            }
        }

        EffectKind::Comet => {
            let pos = (p * dir * (led_count as f64 * 0.45)).rem_euclid(led_count as f64);
            let tail_len = (led_count as f64 * 0.42).max(2.0);
            for i in 0..led_count {
                let dist = if spec.reverse {
                    (i as f64 - pos).rem_euclid(led_count as f64)
                } else {
                    (pos - i as f64).rem_euclid(led_count as f64)
                };
                let intensity = if dist < tail_len {
                    (1.0 - dist / tail_len).powf(2.2) as f32
                } else {
                    0.0
                };
                let c = spec.secondary_color.scale(0.18).lerp(spec.color, intensity);
                out.push(c.scale(brightness));
            }
        }

        EffectKind::Spectrum => {
            let hue = (p * 60.0).rem_euclid(360.0) as f32;
            out.resize(led_count, RgbColor::from_hsv(hue, 1.0, brightness));
        }

        EffectKind::Custom => {
            for i in 0..led_count {
                let c = spec.custom_leds.get(i).copied().unwrap_or(spec.color);
                out.push(c.scale(brightness));
            }
        }
    }
}

/// Render one frame of `spec` using per-LED normalized horizontal coordinates
/// (`positions_x[i]` in `0.0..=1.0`) so 2D layouts like mechanical keyboards
/// sweep gradients, rainbows, waves, and comets smoothly across columns.
pub fn render_effect_spatial_into(
    spec: &EffectSpec,
    positions_x: &[f32],
    phase_s: f64,
    phase_offset_s: f64,
    out: &mut Vec<RgbColor>,
) {
    let led_count = positions_x.len();
    out.clear();
    if led_count == 0 {
        return;
    }
    out.reserve(led_count);

    let brightness = sanitize_f32(spec.brightness, 0.9, 0.0, 1.0);
    let base_phase = if phase_s.is_finite() { phase_s } else { 0.0 };
    let offset = if phase_offset_s.is_finite() {
        phase_offset_s
    } else {
        0.0
    };
    let p = base_phase + offset;
    let dir = if spec.reverse { -1.0 } else { 1.0 };

    match spec.kind {
        EffectKind::Solid | EffectKind::Breathing | EffectKind::Spectrum | EffectKind::Custom => {
            render_effect_into(spec, led_count, phase_s, phase_offset_s, out);
        }

        EffectKind::Gradient => {
            for &raw_x in positions_x {
                let x = sanitize_f32(raw_x, 0.0, 0.0, 1.0);
                let t = if spec.reverse { 1.0 - x } else { x };
                out.push(spec.color.lerp(spec.secondary_color, t).scale(brightness));
            }
        }

        EffectKind::Rainbow => {
            let base = (p * dir * 90.0).rem_euclid(360.0) as f32;
            for &raw_x in positions_x {
                let x = sanitize_f32(raw_x, 0.0, 0.0, 1.0);
                let hue = base + x * 360.0;
                out.push(RgbColor::from_hsv(hue, 1.0, brightness));
            }
        }

        EffectKind::Wave => {
            let phase_rad = (p * dir * 3.2).rem_euclid(std::f64::consts::TAU);
            for &raw_x in positions_x {
                let x = sanitize_f32(raw_x, 0.0, 0.0, 1.0) as f64 * std::f64::consts::TAU;
                let wave = (((x - phase_rad).sin() * 0.5 + 0.5).powf(1.6)) as f32;
                let blended = spec.secondary_color.lerp(spec.color, wave);
                out.push(blended.scale(brightness));
            }
        }

        EffectKind::Comet => {
            let head = (p * dir * 0.55).rem_euclid(1.0);
            let tail_len = 0.34f64;
            for &raw_x in positions_x {
                let x = sanitize_f32(raw_x, 0.0, 0.0, 1.0) as f64;
                let dist = if spec.reverse {
                    (x - head).rem_euclid(1.0)
                } else {
                    (head - x).rem_euclid(1.0)
                };
                let intensity = if dist < tail_len {
                    (1.0 - dist / tail_len).powf(2.2) as f32
                } else {
                    0.0
                };
                let c = spec.secondary_color.scale(0.18).lerp(spec.color, intensity);
                out.push(c.scale(brightness));
            }
        }
    }
}

/// Render one frame of `spec` for `led_count` LEDs.
///
/// `time_s` is a shared clock in seconds, so every device that uses the same
/// clock stays synchronized. `phase_offset` lets a caller intentionally shift
/// one device's phase (use `0.0` for full synchronization).
pub fn render_effect(spec: &EffectSpec, led_count: usize, time_s: f32, phase_offset: f32) -> Vec<RgbColor> {
    let speed = sanitize_f32(spec.speed, 1.0, 0.05, 5.0) as f64;
    let t = if time_s.is_finite() { time_s as f64 } else { 0.0 };
    let off = if phase_offset.is_finite() {
        phase_offset as f64
    } else {
        0.0
    };
    let mut frame = Vec::with_capacity(led_count);
    render_effect_into(spec, led_count, t * speed, off * speed, &mut frame);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid() -> EffectSpec {
        EffectSpec {
            kind: EffectKind::Solid,
            color: RgbColor::new(255, 0, 0),
            speed: 1.0,
            brightness: 1.0,
            ..EffectSpec::default()
        }
    }

    #[test]
    fn solid_fills_every_led() {
        let frame = render_effect(&solid(), 8, 12.3, 0.0);
        assert_eq!(frame.len(), 8);
        assert!(frame.iter().all(|c| *c == RgbColor::new(255, 0, 0)));
    }

    #[test]
    fn zero_brightness_is_black() {
        let mut spec = solid();
        spec.brightness = 0.0;
        let frame = render_effect(&spec, 4, 1.0, 0.0);
        assert!(frame.iter().all(|c| *c == RgbColor::BLACK));
    }

    #[test]
    fn empty_strip_and_zero_leds() {
        assert!(render_effect(&solid(), 0, 0.0, 0.0).is_empty());
    }

    #[test]
    fn rainbow_is_deterministic_for_same_clock() {
        let spec = EffectSpec::default();
        let a = render_effect(&spec, 16, 2.5, 0.0);
        let b = render_effect(&spec, 16, 2.5, 0.0);
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn phase_offset_shifts_the_clock() {
        let spec = EffectSpec::default();
        let a = render_effect(&spec, 12, 5.0, 0.0);
        let b = render_effect(&spec, 12, 3.0, 2.0);
        assert_eq!(a, b);
    }

    #[test]
    fn all_effects_handle_extreme_speeds() {
        for kind in EffectKind::ALL {
            let spec = EffectSpec { kind, speed: 100.0, brightness: 2.0, ..EffectSpec::default() }.normalized();
            let frame = render_effect(&spec, 10, 1234.5, 0.0);
            assert_eq!(frame.len(), 10);
        }
    }

    #[test]
    fn normalized_replaces_nan_and_infinity() {
        let spec = EffectSpec {
            kind: EffectKind::Breathing,
            color: RgbColor::WHITE,
            speed: f32::NAN,
            brightness: f32::INFINITY,
            ..EffectSpec::default()
        }
        .normalized();
        assert!(spec.speed.is_finite());
        assert!(spec.brightness.is_finite());
        assert_eq!(spec.speed, 1.0);
        assert_eq!(spec.brightness, 0.9);
    }

    #[test]
    fn phase_clock_is_continuous_when_speed_changes() {
        let mut clock = PhaseClock::new();
        let p1 = clock.advance(0.5, 1.0);
        let p2 = clock.advance(0.5, 3.0);
        assert!((p1 - 0.5).abs() < 1e-9);
        assert!((p2 - 2.0).abs() < 1e-9);
    }

    #[test]
    fn render_effect_into_reuses_buffer_capacity() {
        let spec = EffectSpec::default();
        let mut buf = Vec::with_capacity(32);
        render_effect_into(&spec, 24, 1.5, 0.0, &mut buf);
        let cap = buf.capacity();
        render_effect_into(&spec, 24, 1.6, 0.0, &mut buf);
        assert_eq!(buf.len(), 24);
        assert_eq!(buf.capacity(), cap);
    }

    #[test]
    fn gradient_and_custom_effects_respect_endpoints_and_per_led_colors() {
        let grad = EffectSpec {
            kind: EffectKind::Gradient,
            color: RgbColor::new(255, 0, 0),
            secondary_color: RgbColor::new(0, 0, 255),
            brightness: 1.0,
            ..EffectSpec::default()
        };
        let frame = render_effect(&grad, 5, 0.0, 0.0);
        assert_eq!(frame[0], RgbColor::new(255, 0, 0));
        assert_eq!(frame[4], RgbColor::new(0, 0, 255));

        let custom = EffectSpec {
            kind: EffectKind::Custom,
            color: RgbColor::BLACK,
            brightness: 1.0,
            custom_leds: vec![RgbColor::new(10, 20, 30), RgbColor::new(40, 50, 60)],
            ..EffectSpec::default()
        };
        let cframe = render_effect(&custom, 3, 0.0, 0.0);
        assert_eq!(cframe[0], RgbColor::new(10, 20, 30));
        assert_eq!(cframe[1], RgbColor::new(40, 50, 60));
        assert_eq!(cframe[2], RgbColor::BLACK);
    }

    #[test]
    fn old_json_profiles_without_new_fields_still_deserialize() {
        let legacy = r#"{"kind":"wave","color":{"r":10,"g":20,"b":30},"speed":1.5,"brightness":0.8}"#;
        let decoded: EffectSpec = serde_json::from_str(legacy).expect("legacy JSON must parse");
        assert_eq!(decoded.kind, EffectKind::Wave);
        assert!(!decoded.reverse);
        assert!(decoded.custom_leds.is_empty());
    }

    #[test]
    fn static_vs_animated_effect_classification() {
        assert!(!EffectKind::Solid.is_animated());
        assert!(!EffectKind::Gradient.is_animated());
        assert!(!EffectKind::Custom.is_animated());
        assert!(EffectKind::Breathing.is_animated());
        assert!(EffectKind::Rainbow.is_animated());
        assert!(EffectKind::Wave.is_animated());
        assert!(EffectKind::Comet.is_animated());
        assert!(EffectKind::Spectrum.is_animated());

        assert!(EffectKind::Gradient.uses_secondary_color());
        assert!(EffectKind::Wave.uses_secondary_color());
        assert!(EffectKind::Comet.uses_secondary_color());
        assert!(!EffectKind::Solid.uses_secondary_color());
        assert!(!EffectKind::Breathing.uses_secondary_color());
        assert!(!EffectKind::Rainbow.uses_secondary_color());
        assert!(!EffectKind::Spectrum.uses_secondary_color());
        assert!(!EffectKind::Custom.uses_secondary_color());

        assert!(EffectKind::Gradient.uses_direction());
        assert!(EffectKind::Rainbow.uses_direction());
        assert!(EffectKind::Wave.uses_direction());
        assert!(EffectKind::Comet.uses_direction());
        assert!(!EffectKind::Solid.uses_direction());
        assert!(!EffectKind::Breathing.uses_direction());
        assert!(!EffectKind::Spectrum.uses_direction());
        assert!(!EffectKind::Custom.uses_direction());
    }

    #[test]
    fn spatial_effect_aligns_columns_across_rows() {
        let positions = [0.0f32, 1.0, 0.0, 1.0];
        let spec = EffectSpec {
            kind: EffectKind::Rainbow,
            brightness: 1.0,
            ..EffectSpec::default()
        };
        let mut out = Vec::new();
        render_effect_spatial_into(&spec, &positions, 0.5, 0.0, &mut out);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], out[2]);
        assert_eq!(out[1], out[3]);
    }
}