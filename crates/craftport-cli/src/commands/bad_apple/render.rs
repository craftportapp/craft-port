// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub fn render_half_block(frame: &[u8], width: usize, height: usize, out: &mut String) {
    out.clear();
    let row_bytes = width / 8;

    for y in (0..height).step_by(2) {
        let top_row = y * row_bytes;
        let bot_row = (y + 1) * row_bytes;

        for x in 0..width {
            let byte_idx = x / 8;
            // Encoded from left to right
            let mask = 0x80_u8 >> (x % 8);
            let top = frame.get(top_row + byte_idx).is_some_and(|b| b & mask != 0);
            let bot = frame.get(bot_row + byte_idx).is_some_and(|b| b & mask != 0);

            out.push(match (top, bot) {
                (false, false) => ' ',
                (true, false) => '▀',
                (false, true) => '▄',
                (true, true) => '█',
            });
        }
        if y + 2 < height {
            out.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_half_block_all_combinations_bit_order_and_buffer_reuse() {
        // 8x4 pixels -> 2 terminal rows, 1 byte per pixel row, MSB-first left to right.
        let frame = [
            0b0101_1100, // row 0 (top of line 0)
            0b0011_1010, // row 1 (bottom of line 0)
            0b1111_0000, // row 2 (top of line 1)
            0b0000_1111, // row 3 (bottom of line 1)
        ];

        let mut out = String::from("stale previous frame");
        render_half_block(&frame, 8, 4, &mut out);

        assert_eq!(out, " ▀▄██▀▄ \n▀▀▀▀▄▄▄▄");
    }

    #[test]
    fn test_render_half_block_short_frame_does_not_panic() {
        let mut out = String::new();
        render_half_block(&[0x80], 8, 4, &mut out);
        assert_eq!(out, "▀       \n        ");
    }
}
