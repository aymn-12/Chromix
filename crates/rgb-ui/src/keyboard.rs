//! Exact 60% ANSI mechanical keyboard matrix (61 keys + 12 underglow LEDs = 73 LEDs).
//!
//! Each row sums to exactly `15.0` keycap units so the sculpted 2.5D keyboard stage
//! aligns flush inside its anodized deck housing without hardcoded Slint repetition.

pub const BOARD_UNITS_WIDE: f32 = 15.0;
pub const KEY_COUNT: usize = 61;
pub const UNDERGLOW_COUNT: usize = 12;
pub const TOTAL_KEYBOARD_LEDS: usize = KEY_COUNT + UNDERGLOW_COUNT;

/// Key indices for W, A, S, D on the 60% ANSI matrix.
pub const WASD_INDICES: [usize; 4] = [16, 29, 30, 31];

#[derive(Clone, Copy, Debug)]
pub struct KeycapSpec {
    pub index: usize,
    pub label: &'static str,
    pub row: u8,
    pub x_units: f32,
    pub w_units: f32,
    pub is_underglow: bool,
}

const ROWS: [&[(&str, f32)]; 5] = [
    // Row 0: Esc..Bksp (14 keys = 15.0u)
    &[
        ("Esc", 1.0),
        ("1", 1.0),
        ("2", 1.0),
        ("3", 1.0),
        ("4", 1.0),
        ("5", 1.0),
        ("6", 1.0),
        ("7", 1.0),
        ("8", 1.0),
        ("9", 1.0),
        ("0", 1.0),
        ("-", 1.0),
        ("=", 1.0),
        ("Bksp", 2.0),
    ],
    // Row 1: Tab..\ (14 keys = 15.0u)
    &[
        ("Tab", 1.5),
        ("Q", 1.0),
        ("W", 1.0),
        ("E", 1.0),
        ("R", 1.0),
        ("T", 1.0),
        ("Y", 1.0),
        ("U", 1.0),
        ("I", 1.0),
        ("O", 1.0),
        ("P", 1.0),
        ("[", 1.0),
        ("]", 1.0),
        ("\\", 1.5),
    ],
    // Row 2: Caps..Enter (13 keys = 15.0u)
    &[
        ("Caps", 1.75),
        ("A", 1.0),
        ("S", 1.0),
        ("D", 1.0),
        ("F", 1.0),
        ("G", 1.0),
        ("H", 1.0),
        ("J", 1.0),
        ("K", 1.0),
        ("L", 1.0),
        (";", 1.0),
        ("'", 1.0),
        ("Enter", 2.25),
    ],
    // Row 3: Shift..RShift (12 keys = 15.0u)
    &[
        ("Shift", 2.25),
        ("Z", 1.0),
        ("X", 1.0),
        ("C", 1.0),
        ("V", 1.0),
        ("B", 1.0),
        ("N", 1.0),
        ("M", 1.0),
        (",", 1.0),
        (".", 1.0),
        ("/", 1.0),
        ("Shift", 2.75),
    ],
    // Row 4: Modifiers + 6.25u Spacebar (8 keys = 15.0u)
    &[
        ("Ctrl", 1.25),
        ("Win", 1.25),
        ("Alt", 1.25),
        ("Space", 6.25),
        ("Alt", 1.25),
        ("Fn", 1.25),
        ("Menu", 1.25),
        ("Ctrl", 1.25),
    ],
];

/// Build the full 61-key + 12-underglow descriptor list.
pub fn build_60_ansi_layout() -> Vec<KeycapSpec> {
    let mut keys = Vec::with_capacity(TOTAL_KEYBOARD_LEDS);
    let mut index = 0usize;

    for (row_idx, row) in ROWS.iter().enumerate() {
        let mut x = 0.0f32;
        for &(label, width) in *row {
            keys.push(KeycapSpec {
                index,
                label,
                row: row_idx as u8,
                x_units: x,
                w_units: width,
                is_underglow: false,
            });
            x += width;
            index += 1;
        }
    }

    let ug_w = BOARD_UNITS_WIDE / UNDERGLOW_COUNT as f32;
    for i in 0..UNDERGLOW_COUNT {
        keys.push(KeycapSpec {
            index,
            label: "",
            row: 5,
            x_units: i as f32 * ug_w,
            w_units: ug_w,
            is_underglow: true,
        });
        index += 1;
    }

    keys
}

/// Normalized horizontal `[0.0, 1.0]` center coordinates for `led_count` LEDs
/// on the 60% ANSI matrix (extra LEDs beyond 73 distribute linearly).
pub fn keyboard_spatial_x(led_count: usize) -> Vec<f32> {
    let layout = build_60_ansi_layout();
    (0..led_count)
        .map(|i| {
            if let Some(k) = layout.get(i) {
                ((k.x_units + k.w_units * 0.5) / BOARD_UNITS_WIDE).clamp(0.0, 1.0)
            } else if led_count > 1 {
                i as f32 / (led_count - 1) as f32
            } else {
                0.5
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_60_rows_sum_to_exact_15_units_and_wasd_indices_match() {
        let layout = build_60_ansi_layout();
        assert_eq!(layout.len(), TOTAL_KEYBOARD_LEDS);
        assert_eq!(layout.iter().filter(|k| !k.is_underglow).count(), KEY_COUNT);
        assert_eq!(
            layout.iter().filter(|k| k.is_underglow).count(),
            UNDERGLOW_COUNT
        );

        for row in 0..5u8 {
            let sum: f32 = layout
                .iter()
                .filter(|k| k.row == row)
                .map(|k| k.w_units)
                .sum();
            assert!((sum - BOARD_UNITS_WIDE).abs() < 1e-4, "row {row} width = {sum}");
        }

        assert_eq!(layout[WASD_INDICES[0]].label, "W");
        assert_eq!(layout[WASD_INDICES[1]].label, "A");
        assert_eq!(layout[WASD_INDICES[2]].label, "S");
        assert_eq!(layout[WASD_INDICES[3]].label, "D");
    }
}
