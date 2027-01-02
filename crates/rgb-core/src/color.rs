use serde::{Deserialize, Serialize};

/// 8-bit-per-channel RGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const BLACK: Self = Self::new(0, 0, 0);
    pub const WHITE: Self = Self::new(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parse `#RRGGBB`, `RRGGBB`, `0xRRGGBB`, `#RGB`, or `RGB` (whitespace tolerated).
    pub fn from_hex(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        let s = trimmed
            .strip_prefix('#')
            .or_else(|| trimmed.strip_prefix("0x"))
            .or_else(|| trimmed.strip_prefix("0X"))
            .unwrap_or(trimmed);

        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }

        match s.len() {
            6 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                Some(Self::new(r, g, b))
            }
            3 => {
                let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
                Some(Self::new(r, g, b))
            }
            _ => None,
        }
    }

    /// Format as uppercase `#RRGGBB`.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Linear interpolation toward `other` (`t` is clamped to `0.0..=1.0`; non-finite becomes `0.0`).
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let mix = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self::new(mix(self.r, other.r), mix(self.g, other.g), mix(self.b, other.b))
    }

    /// Dim the color by `factor` (`0.0..=1.0`; non-finite becomes `0.0`).
    pub fn scale(self, factor: f32) -> Self {
        let f = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let scale = |c: u8| -> u8 { (c as f32 * f).round().clamp(0.0, 255.0) as u8 };
        Self::new(scale(self.r), scale(self.g), scale(self.b))
    }

    /// Convert HSV (`hue` in degrees, `saturation` and `value` in `0.0..=1.0`) to RGB.
    pub fn from_hsv(hue_deg: f32, saturation: f32, value: f32) -> Self {
        let hue = if hue_deg.is_finite() { hue_deg } else { 0.0 };
        let h = hue.rem_euclid(360.0) / 60.0;
        let s = if saturation.is_finite() {
            saturation.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let v = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        Self::new(to_u8(r + m), to_u8(g + m), to_u8(b + m))
    }
}

fn to_u8(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

impl Default for RgbColor {
    fn default() -> Self {
        Self::BLACK
    }
}

impl std::fmt::Display for RgbColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_with_and_without_hash() {
        assert_eq!(RgbColor::from_hex("#00A8FF"), Some(RgbColor::new(0, 168, 255)));
        assert_eq!(RgbColor::from_hex("00a8ff"), Some(RgbColor::new(0, 168, 255)));
        assert_eq!(RgbColor::from_hex("0x00A8FF"), Some(RgbColor::new(0, 168, 255)));
        assert_eq!(RgbColor::from_hex("  #ff0000 "), Some(RgbColor::new(255, 0, 0)));
        assert_eq!(RgbColor::from_hex("#FFF"), Some(RgbColor::WHITE));
        assert_eq!(RgbColor::from_hex("f0a"), Some(RgbColor::new(255, 0, 170)));
    }

    #[test]
    fn rejects_invalid_hex() {
        assert_eq!(RgbColor::from_hex("#FF"), None);
        assert_eq!(RgbColor::from_hex("#FFFF"), None);
        assert_eq!(RgbColor::from_hex("#GGGGGG"), None);
        assert_eq!(RgbColor::from_hex(""), None);
    }

    #[test]
    fn formats_hex() {
        assert_eq!(RgbColor::new(0, 168, 255).to_hex(), "#00A8FF");
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(RgbColor::from_hsv(0.0, 1.0, 1.0), RgbColor::new(255, 0, 0));
        assert_eq!(RgbColor::from_hsv(120.0, 1.0, 1.0), RgbColor::new(0, 255, 0));
        assert_eq!(RgbColor::from_hsv(240.0, 1.0, 1.0), RgbColor::new(0, 0, 255));
        assert_eq!(RgbColor::from_hsv(360.0, 1.0, 1.0), RgbColor::new(255, 0, 0));
        assert_eq!(RgbColor::from_hsv(200.0, 0.0, 1.0), RgbColor::WHITE);
    }

    #[test]
    fn lerp_and_scale() {
        let a = RgbColor::new(0, 0, 0);
        let b = RgbColor::new(200, 100, 50);
        assert_eq!(a.lerp(b, 0.0), a);
        assert_eq!(a.lerp(b, 1.0), b);
        assert_eq!(a.lerp(b, 0.5), RgbColor::new(100, 50, 25));
        assert_eq!(b.scale(0.0), RgbColor::BLACK);
        assert_eq!(b.scale(1.0), b);
    }

    #[test]
    fn non_finite_inputs_do_not_corrupt_colors() {
        let base = RgbColor::new(120, 80, 40);
        assert_eq!(base.scale(f32::NAN), RgbColor::BLACK);
        assert_eq!(base.scale(f32::INFINITY), RgbColor::BLACK);
        assert_eq!(base.lerp(RgbColor::WHITE, f32::NAN), base);
        assert_eq!(RgbColor::from_hsv(f32::NAN, f32::NAN, f32::NAN), RgbColor::BLACK);
    }
}