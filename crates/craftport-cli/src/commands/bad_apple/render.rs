// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{cli::bad_apple::PixelFormat, commands::bad_apple::codec::VideoHeader};
use std::fmt::Write as _;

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

pub fn render_truecolor_gray(frame: &[u8], header: &VideoHeader, out: &mut String) {
    out.clear();
    let format = header.pixel_format();
    let width = usize::from(header.width());
    let height = usize::from(header.height());
    let row_bytes = format.row_bytes(header.width());

    let sample = |row: usize, x: usize| -> u8 {
        match format {
            PixelFormat::Gray4 => {
                let byte = frame.get(row + x / 2).copied().unwrap_or(0);
                let nibble = if x.is_multiple_of(2) {
                    byte >> 4
                } else {
                    byte & 0x0F
                };
                nibble * 17
            }
            PixelFormat::Gray8 => frame.get(row + x).copied().unwrap_or(0),
            PixelFormat::Gray1 => 0,
        }
    };

    for y in (0..height).step_by(2) {
        let top_row = y * row_bytes;
        let bot_row = (y + 1) * row_bytes;

        let mut prev_fg = None;
        let mut prev_bg = None;

        for x in 0..width {
            let top = sample(top_row, x);
            let bot = sample(bot_row, x);

            if top == bot {
                if prev_bg == Some(top) {
                    out.push(' ');
                } else if prev_fg == Some(top) {
                    out.push('█');
                } else {
                    // 48 == background
                    let _ = write!(out, "\x1b[48;2;{top};{top};{top}m ");
                    prev_bg = Some(top);
                }
            } else {
                if prev_fg != Some(top) {
                    // 38 == foreground
                    let _ = write!(out, "\x1b[38;2;{top};{top};{top}m");
                    prev_fg = Some(top);
                }
                if prev_bg != Some(bot) {
                    let _ = write!(out, "\x1b[48;2;{bot};{bot};{bot}m");
                    prev_bg = Some(bot);
                }
                out.push('▀');
            }
        }
        out.push_str("\x1b[0m");
        if y + 2 < height {
            out.push('\n');
        }
    }
}

pub fn render_frame(frame: &[u8], header: &VideoHeader, out: &mut String) {
    match header.pixel_format() {
        PixelFormat::Gray1 => render_half_block(
            frame,
            header.width() as usize,
            header.height() as usize,
            out,
        ),
        PixelFormat::Gray4 | PixelFormat::Gray8 => render_truecolor_gray(frame, header, out),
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
