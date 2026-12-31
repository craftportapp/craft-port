// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! ```text
//!                 ██  ▄▄████▄
//!                ██ ▄███████▀
//!                ██ ▀████▀▀
//!      ▄▄██████▄▄▀▀▄▄██████▄▄
//!    ▄██▀▀████████████████████▄
//!   ███  ███████████████████████
//!   ███ ████████████████████████
//!   ███▄▀███████████████████████
//!   ▀██████████████████████████▀
//!    ▀████████████████████████▀
//!     ▀██████████████████████▀
//!       ▀████████▀▀████████▀
//!         ▀▀▀▀▀▀    ▀▀▀▀▀▀
//! ```

use std::io::{Read, Write};

use anyhow::Context;
use flate2::read::DeflateDecoder;

use crate::cli::bad_apple::{Compression, PixelFormat};

const MAGIC: &[u8; 4] = b"BA1B";
const HEADER_LEN: usize = 16;
const VERSION: u8 = 1;

/// Binary header of a `.ba1b` animation file (16 bytes, little-endian).
///
/// ```text
/// Offset  Size  Field         Description
/// 0..4     4    magic         b"BA1B"
/// 4        1    version       1
/// 5        1    pixel_format  0 = 1-bit, 1 = 4-bit gray, 2 = 8-bit gray
/// 6        1    compression   0 = raw deflate
/// 7        1    flags         0 (reserved bitflags)
/// 8..10    2    width         u16 LE (1..1024; multiple of 8 for gray1, even for gray4)
/// 10..12   2    height        u16 LE (even, < 1024)
/// 12       1    fps           u8 (> 0)
/// 13..16   3    reserved      [0; 3]
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoHeader {
    pixel_format: PixelFormat,

    width: u16,
    height: u16,
    fps: u8,
}

impl VideoHeader {
    pub fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn fps(&self) -> u8 {
        self.fps
    }

    pub fn new(
        pixel_format: PixelFormat,
        compression: Compression,
        width: u16,
        height: u16,
        fps: u8,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            compression == Compression::Deflate,
            "Unsupported compression type: {compression} (only deflate is currently supported)"
        );

        anyhow::ensure!(
            width > 0 && width.is_multiple_of(pixel_format.width_alignment()) && width < 1024,
            "Invalid video width: {width}"
        );
        anyhow::ensure!(
            height > 0 && height.is_multiple_of(2) && height < 1024,
            "Invalid video height: {height}"
        );
        anyhow::ensure!(fps > 0, "Invalid video FPS: {fps}");

        Ok(Self {
            pixel_format,
            width,
            height,
            fps,
        })
    }

    pub fn parse(bytes: &[u8]) -> anyhow::Result<Self> {
        let Some(hdr) = bytes.first_chunk::<HEADER_LEN>() else {
            anyhow::bail!("Bad Apple header is too short");
        };

        anyhow::ensure!(&hdr[0..4] == MAGIC, "Invalid Bad Apple magic header");
        anyhow::ensure!(
            hdr[4] == VERSION,
            "Unsupported Bad Apple version: {}",
            hdr[4]
        );

        let pixel_format = PixelFormat::try_from(hdr[5])?;
        let compression = Compression::try_from(hdr[6])?;

        anyhow::ensure!(hdr[7] == 0, "Unsupported Bad Apple flags: {}", hdr[7]);

        let width = u16::from_le_bytes([hdr[8], hdr[9]]);
        let height = u16::from_le_bytes([hdr[10], hdr[11]]);
        let fps = hdr[12];

        anyhow::ensure!(
            hdr[13..16] == [0, 0, 0],
            "Unsupported non-zero reserved bytes in Bad Apple header"
        );

        VideoHeader::new(pixel_format, compression, width, height, fps)
    }

    pub fn frame_bytes(&self) -> usize {
        self.pixel_format.row_bytes(self.width) * usize::from(self.height)
    }

    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let [w0, w1] = self.width.to_le_bytes();
        let [h0, h1] = self.height.to_le_bytes();
        [
            MAGIC[0],
            MAGIC[1],
            MAGIC[2],
            MAGIC[3],
            VERSION,
            self.pixel_format as u8,
            Compression::Deflate as u8,
            0,
            w0,
            w1,
            h0,
            h1,
            self.fps,
            0,
            0,
            0,
        ]
    }

    pub fn frame_buffer_capacity(&self) -> usize {
        let w = usize::from(self.width);
        let rows = usize::from(self.height) / 2;
        match self.pixel_format {
            // Worst case per cell: 3-byte UTF-8 block char, plus '\n' per row.
            PixelFormat::Gray1 => (w * 3 + 1) * rows,
            // Worst case per cell: two 19-byte truecolor escapes (fg + bg) + 3-byte '▀' (41 bytes),
            // plus 4-byte reset ("\x1b[0m") and '\n' (5 bytes) per row.
            PixelFormat::Gray4 | PixelFormat::Gray8 => (w * 41 + 5) * rows,
        }
    }
}

pub struct FrameDecoder<R: Read> {
    pub header: VideoHeader,
    pub decoder: DeflateDecoder<R>,
    pub buf: Vec<u8>,
}

impl<R: Read> FrameDecoder<R> {
    pub fn new(mut reader: R) -> anyhow::Result<Self> {
        let mut header_buf = [0u8; HEADER_LEN];
        reader
            .read_exact(&mut header_buf)
            .context("Failed to read Bad Apple header")?;
        let header = VideoHeader::parse(&header_buf)?;
        let buf = vec![0u8; header.frame_bytes()];

        Ok(Self {
            header,
            decoder: DeflateDecoder::new(reader),
            buf,
        })
    }

    pub fn next_frame(&mut self) -> anyhow::Result<Option<&[u8]>> {
        let mut filled = 0;
        while let Some(dst) = self.buf.get_mut(filled..).filter(|s| !s.is_empty()) {
            match self.decoder.read(dst) {
                Ok(0) if filled == 0 => return Ok(None),
                Ok(0) => anyhow::bail!(
                    "Truncated Bad Apple frame: read {filled} of {} bytes",
                    self.buf.len()
                ),
                Ok(n) => filled += n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    return Err(err).context("Failed to decode Bad Apple frame");
                }
            }
        }

        Ok(Some(&self.buf))
    }
}

fn pack_gray4(gray: &[u8], packed: &mut [u8]) {
    let quantize = |px: u8| ((u16::from(px) * 15 + 127) / 255) as u8;
    let (pairs, _) = gray.as_chunks::<2>();
    for (dst, &[hi, lo]) in packed.iter_mut().zip(pairs) {
        *dst = (quantize(hi) << 4) | quantize(lo);
    }
}

fn pack_gray1(gray: &[u8], packed: &mut [u8], threshold: u8) {
    packed.fill(0);
    for (idx, &px) in gray.iter().enumerate() {
        // Treat as white if greater than or equal to the threshold
        if px >= threshold
            && let Some(byte) = packed.get_mut(idx / 8)
        {
            *byte |= 0x80_u8 >> (idx % 8);
        }
    }
}

pub fn encode_gray_frames<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    header: &VideoHeader,
    threshold: u8,
) -> anyhow::Result<u64> {
    writer
        .write_all(&header.to_bytes())
        .context("Failed to write Bad Apple header")?;

    let mut encoder = flate2::write::DeflateEncoder::new(writer, flate2::Compression::best());
    let frame_pixels = usize::from(header.width) * usize::from(header.height);
    let mut gray_buf = vec![0u8; frame_pixels];
    let mut packed_buf = match header.pixel_format() {
        PixelFormat::Gray1 | PixelFormat::Gray4 => vec![0u8; header.frame_bytes()],
        PixelFormat::Gray8 => Vec::new(),
    };
    let mut frame_count: u64 = 0;

    loop {
        let mut filled = 0;
        while let Some(dst) = gray_buf.get_mut(filled..).filter(|s| !s.is_empty()) {
            match reader.read(dst) {
                Ok(0) if filled == 0 => {
                    let mut writer = encoder
                        .finish()
                        .context("Failed to finalize deflate stream")?;
                    writer.flush().context("Failed to flush output stream")?;
                    return Ok(frame_count);
                }
                Ok(0) => anyhow::bail!(
                    "Truncated grayscale frame: read {filled} of {} bytes",
                    gray_buf.len()
                ),
                Ok(n) => filled += n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    return Err(err).context("Failed to read grayscale frame");
                }
            }
        }

        let frame_bytes: &[u8] = match header.pixel_format() {
            PixelFormat::Gray1 => {
                pack_gray1(&gray_buf, &mut packed_buf, threshold);
                &packed_buf
            }
            PixelFormat::Gray4 => {
                pack_gray4(&gray_buf, &mut packed_buf);
                &packed_buf
            }
            PixelFormat::Gray8 => &gray_buf,
        };

        encoder
            .write_all(frame_bytes)
            .context("Failed to write encoded Bad Apple frame")?;
        frame_count += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use flate2::{Compression as FlateCompression, write::DeflateEncoder};

    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn build_header_raw(
        magic: [u8; 4],
        version: u8,
        pixel_format: u8,
        compression: u8,
        flags: u8,
        width: u16,
        height: u16,
        fps: u8,
        reserved: [u8; 3],
    ) -> [u8; HEADER_LEN] {
        let [w0, w1] = width.to_le_bytes();
        let [h0, h1] = height.to_le_bytes();
        [
            magic[0],
            magic[1],
            magic[2],
            magic[3],
            version,
            pixel_format,
            compression,
            flags,
            w0,
            w1,
            h0,
            h1,
            fps,
            reserved[0],
            reserved[1],
            reserved[2],
        ]
    }

    fn build_header_for(
        pixel_format: PixelFormat,
        width: u16,
        height: u16,
        fps: u8,
    ) -> [u8; HEADER_LEN] {
        build_header_raw(
            *MAGIC,
            VERSION,
            pixel_format as u8,
            Compression::Deflate as u8,
            0,
            width,
            height,
            fps,
            [0, 0, 0],
        )
    }

    fn build_header(width: u16, height: u16, fps: u8) -> [u8; HEADER_LEN] {
        build_header_for(PixelFormat::Gray1, width, height, fps)
    }

    fn encode_stream_for(
        pixel_format: PixelFormat,
        width: u16,
        height: u16,
        fps: u8,
        raw_frames: &[u8],
    ) -> Vec<u8> {
        let mut out = build_header_for(pixel_format, width, height, fps).to_vec();
        let mut encoder = DeflateEncoder::new(Vec::new(), FlateCompression::fast());
        encoder
            .write_all(raw_frames)
            .expect("writing raw frames into deflate encoder should succeed");
        let compressed = encoder
            .finish()
            .expect("finishing deflate encoder should succeed");
        out.extend_from_slice(&compressed);
        out
    }

    fn encode_stream(width: u16, height: u16, fps: u8, raw_frames: &[u8]) -> Vec<u8> {
        encode_stream_for(PixelFormat::Gray1, width, height, fps, raw_frames)
    }

    struct InterruptedShortReader<'a> {
        data: &'a [u8],
        pos: usize,
        interrupt_next: bool,
    }

    impl<'a> InterruptedShortReader<'a> {
        fn new(data: &'a [u8]) -> Self {
            Self {
                data,
                pos: 0,
                interrupt_next: true,
            }
        }
    }

    impl Read for InterruptedShortReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.interrupt_next {
                self.interrupt_next = false;
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "simulated interrupt",
                ));
            }
            self.interrupt_next = true;

            if self.pos >= self.data.len() || buf.is_empty() {
                return Ok(0);
            }
            buf[0] = self.data[self.pos];
            self.pos += 1;
            Ok(1)
        }
    }

    struct FailingFlushWriter(Vec<u8>);

    impl Write for FailingFlushWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("simulated flush failure"))
        }
    }

    #[test]
    fn test_pixel_format_and_compression_try_from_and_display() {
        assert_eq!(PixelFormat::try_from(0).unwrap(), PixelFormat::Gray1);
        assert_eq!(PixelFormat::try_from(1).unwrap(), PixelFormat::Gray4);
        assert_eq!(PixelFormat::try_from(2).unwrap(), PixelFormat::Gray8);
        assert!(PixelFormat::try_from(3).is_err());

        assert_eq!(PixelFormat::Gray1.to_string(), "gray1");
        assert_eq!(PixelFormat::Gray4.to_string(), "gray4");
        assert_eq!(PixelFormat::Gray8.to_string(), "gray8");

        assert_eq!(PixelFormat::Gray1.width_alignment(), 8);
        assert_eq!(PixelFormat::Gray4.width_alignment(), 2);
        assert_eq!(PixelFormat::Gray8.width_alignment(), 1);

        assert_eq!(PixelFormat::Gray1.row_bytes(64), 8);
        assert_eq!(PixelFormat::Gray4.row_bytes(6), 3);
        assert_eq!(PixelFormat::Gray8.row_bytes(5), 5);

        assert_eq!(Compression::try_from(0).unwrap(), Compression::Deflate);
        assert!(Compression::try_from(1).is_err());
        assert_eq!(Compression::Deflate.to_string(), "deflate");
    }

    #[test]
    fn test_video_header_parse_valid_and_frame_bytes() {
        let bytes = build_header(64, 48, 30);
        let header = VideoHeader::parse(&bytes).expect("valid 64x48 header should parse");
        assert_eq!(
            header,
            VideoHeader {
                pixel_format: PixelFormat::Gray1,
                width: 64,
                height: 48,
                fps: 30,
            }
        );
        assert_eq!(header.frame_bytes(), 384);

        // Trailing bytes beyond HEADER_LEN should be ignored by parse.
        let mut with_trailing = build_header(8, 2, 15).to_vec();
        with_trailing.extend_from_slice(&[0xDE, 0xAD]);
        let small =
            VideoHeader::parse(&with_trailing).expect("header with trailing data should parse");
        assert_eq!(small.frame_bytes(), 2);

        // Largest valid dimensions below the 1024 upper bound for Gray1.
        let max_gray1 = build_header(1016, 1022, 255);
        let parsed_max_gray1 =
            VideoHeader::parse(&max_gray1).expect("max valid gray1 header should parse");
        assert_eq!(parsed_max_gray1.frame_bytes(), 127 * 1022);

        // Gray4 allows any even width below 1024.
        let gray4_bytes = build_header_for(PixelFormat::Gray4, 6, 4, 24);
        let gray4 = VideoHeader::parse(&gray4_bytes).expect("valid gray4 header should parse");
        assert_eq!(gray4.pixel_format(), PixelFormat::Gray4);
        assert_eq!(gray4.frame_bytes(), 12);

        let max_gray4 = build_header_for(PixelFormat::Gray4, 1022, 1022, 60);
        let parsed_max_gray4 =
            VideoHeader::parse(&max_gray4).expect("max valid gray4 header should parse");
        assert_eq!(parsed_max_gray4.frame_bytes(), 511 * 1022);

        // Gray8 allows any positive width below 1024, including odd widths.
        let gray8_bytes = build_header_for(PixelFormat::Gray8, 5, 4, 25);
        let gray8 = VideoHeader::parse(&gray8_bytes).expect("valid gray8 header should parse");
        assert_eq!(gray8.pixel_format(), PixelFormat::Gray8);
        assert_eq!(gray8.frame_bytes(), 20);

        let max_gray8 = build_header_for(PixelFormat::Gray8, 1023, 1022, 60);
        let parsed_max_gray8 =
            VideoHeader::parse(&max_gray8).expect("max valid gray8 header should parse");
        assert_eq!(parsed_max_gray8.frame_bytes(), 1023 * 1022);
    }

    #[test]
    fn test_video_header_parse_rejects_invalid_inputs() {
        assert!(VideoHeader::parse(&[]).is_err());
        assert!(VideoHeader::parse(&[0u8; HEADER_LEN - 1]).is_err());

        let invalid_cases = [
            (
                "wrong magic",
                build_header_raw(*b"BA2B", VERSION, 0, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "version 0",
                build_header_raw(*MAGIC, 0, 0, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unsupported version 2",
                build_header_raw(*MAGIC, 2, 0, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unknown pixel format 3",
                build_header_raw(*MAGIC, VERSION, 3, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unknown pixel format 99",
                build_header_raw(*MAGIC, VERSION, 99, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unknown compression",
                build_header_raw(*MAGIC, VERSION, 0, 1, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "non-zero flags",
                build_header_raw(*MAGIC, VERSION, 0, 0, 1, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "gray1 zero width",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 0, 48, 30, [0, 0, 0]),
            ),
            (
                "gray1 non-multiple-of-8 width",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 12, 48, 30, [0, 0, 0]),
            ),
            (
                "gray1 width at upper bound",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 1024, 48, 30, [0, 0, 0]),
            ),
            (
                "gray4 zero width",
                build_header_raw(*MAGIC, VERSION, 1, 0, 0, 0, 48, 30, [0, 0, 0]),
            ),
            (
                "gray4 odd width",
                build_header_raw(*MAGIC, VERSION, 1, 0, 0, 13, 48, 30, [0, 0, 0]),
            ),
            (
                "gray4 width at upper bound",
                build_header_raw(*MAGIC, VERSION, 1, 0, 0, 1024, 48, 30, [0, 0, 0]),
            ),
            (
                "gray8 zero width",
                build_header_raw(*MAGIC, VERSION, 2, 0, 0, 0, 48, 30, [0, 0, 0]),
            ),
            (
                "gray8 width at upper bound",
                build_header_raw(*MAGIC, VERSION, 2, 0, 0, 1024, 48, 30, [0, 0, 0]),
            ),
            (
                "zero height",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 0, 30, [0, 0, 0]),
            ),
            (
                "odd height",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 49, 30, [0, 0, 0]),
            ),
            (
                "height at upper bound",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 1024, 30, [0, 0, 0]),
            ),
            (
                "zero fps",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 48, 0, [0, 0, 0]),
            ),
            (
                "non-zero reserved[0]",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 48, 30, [1, 0, 0]),
            ),
            (
                "non-zero reserved[1]",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 48, 30, [0, 1, 0]),
            ),
            (
                "non-zero reserved[2]",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 64, 48, 30, [0, 0, 1]),
            ),
        ];

        for (label, header) in invalid_cases {
            assert!(
                VideoHeader::parse(&header).is_err(),
                "expected header validation to reject case: {label}"
            );
        }
    }

    #[test]
    fn test_video_header_new_and_to_bytes_roundtrip() {
        for (format, width, height, fps) in [
            (PixelFormat::Gray1, 64, 48, 30),
            (PixelFormat::Gray4, 10, 4, 24),
            (PixelFormat::Gray8, 7, 4, 60),
        ] {
            let header = VideoHeader::new(format, Compression::Deflate, width, height, fps)
                .expect("valid header parameters should succeed");
            assert_eq!(header.pixel_format(), format);
            assert_eq!(header.width(), width);
            assert_eq!(header.height(), height);
            assert_eq!(header.fps(), fps);

            let bytes = header.to_bytes();
            assert_eq!(&bytes[0..4], MAGIC);
            assert_eq!(bytes[4], VERSION);
            assert_eq!(bytes[5], format as u8);
            assert_eq!(bytes[6], Compression::Deflate as u8);
            assert_eq!(bytes[7], 0);
            assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), width);
            assert_eq!(u16::from_le_bytes([bytes[10], bytes[11]]), height);
            assert_eq!(bytes[12], fps);
            assert_eq!(&bytes[13..16], &[0, 0, 0]);

            let parsed = VideoHeader::parse(&bytes).expect("serialized header should parse back");
            assert_eq!(parsed, header);
        }

        for (format, w, h, fps) in [
            (PixelFormat::Gray1, 0, 48, 30),
            (PixelFormat::Gray1, 10, 48, 30),
            (PixelFormat::Gray1, 1024, 48, 30),
            (PixelFormat::Gray4, 0, 48, 30),
            (PixelFormat::Gray4, 9, 48, 30),
            (PixelFormat::Gray4, 1024, 48, 30),
            (PixelFormat::Gray8, 0, 48, 30),
            (PixelFormat::Gray8, 1024, 48, 30),
            (PixelFormat::Gray1, 64, 0, 30),
            (PixelFormat::Gray1, 64, 3, 30),
            (PixelFormat::Gray1, 64, 1024, 30),
            (PixelFormat::Gray1, 64, 48, 0),
        ] {
            assert!(
                VideoHeader::new(format, Compression::Deflate, w, h, fps).is_err(),
                "VideoHeader::new({format}, {w}, {h}, {fps}) should fail"
            );
        }
    }

    #[test]
    fn test_frame_decoder_reads_multiple_frames_and_stops_at_eof() {
        let frames: [[u8; 2]; 3] = [[0xAA, 0x55], [0x00, 0xFF], [0x12, 0x34]];
        let raw: Vec<u8> = frames.iter().flatten().copied().collect();
        let encoded = encode_stream(8, 2, 30, &raw);

        let mut decoder = FrameDecoder::new(encoded.as_slice())
            .expect("decoder should initialize on valid stream");
        assert_eq!(
            decoder.header,
            VideoHeader {
                pixel_format: PixelFormat::Gray1,
                width: 8,
                height: 2,
                fps: 30,
            }
        );

        for expected in frames {
            let decoded = decoder
                .next_frame()
                .expect("decoding valid frame should succeed")
                .expect("expected next frame");
            assert_eq!(decoded, expected);
        }

        assert!(
            decoder
                .next_frame()
                .expect("EOF after final frame should succeed")
                .is_none()
        );
        assert!(
            decoder
                .next_frame()
                .expect("repeated EOF call should stay None")
                .is_none()
        );

        // Gray4: 6x2 -> 3 bytes/row * 2 rows = 6 bytes per frame.
        let gray4_frames: [[u8; 6]; 2] = [
            [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB],
            [0xCD, 0xEF, 0x10, 0x32, 0x54, 0x76],
        ];
        let gray4_raw: Vec<u8> = gray4_frames.iter().flatten().copied().collect();
        let gray4_encoded = encode_stream_for(PixelFormat::Gray4, 6, 2, 24, &gray4_raw);
        let mut gray4_decoder = FrameDecoder::new(gray4_encoded.as_slice())
            .expect("decoder should initialize on valid gray4 stream");
        assert_eq!(gray4_decoder.header.pixel_format(), PixelFormat::Gray4);
        for expected in gray4_frames {
            assert_eq!(
                gray4_decoder
                    .next_frame()
                    .expect("gray4 frame should decode")
                    .expect("expected gray4 frame"),
                expected
            );
        }
        assert!(gray4_decoder.next_frame().unwrap().is_none());

        // Gray8: 5x2 -> 5 bytes/row * 2 rows = 10 bytes per frame.
        let gray8_frame = [0, 25, 50, 75, 100, 125, 150, 175, 200, 255];
        let gray8_encoded = encode_stream_for(PixelFormat::Gray8, 5, 2, 30, &gray8_frame);
        let mut gray8_decoder = FrameDecoder::new(gray8_encoded.as_slice())
            .expect("decoder should initialize on valid gray8 stream");
        assert_eq!(gray8_decoder.header.pixel_format(), PixelFormat::Gray8);
        assert_eq!(
            gray8_decoder
                .next_frame()
                .expect("gray8 frame should decode")
                .expect("expected gray8 frame"),
            gray8_frame
        );
        assert!(gray8_decoder.next_frame().unwrap().is_none());
    }

    #[test]
    fn test_frame_decoder_empty_payload_returns_none() {
        let encoded = encode_stream(8, 2, 30, &[]);
        let mut decoder =
            FrameDecoder::new(encoded.as_slice()).expect("empty deflate stream should initialize");
        assert!(
            decoder
                .next_frame()
                .expect("empty stream should yield Ok(None)")
                .is_none()
        );
    }

    #[test]
    fn test_frame_decoder_retries_interrupted_and_short_reads() {
        let expected = [0x81, 0x42, 0x24, 0x18];
        let encoded = encode_stream(8, 4, 30, &expected);
        let reader = InterruptedShortReader::new(&encoded);

        let mut decoder = FrameDecoder::new(reader)
            .expect("decoder should handle short/interrupted header reads");
        let frame = decoder
            .next_frame()
            .expect("decoder should retry Interrupted and short reads")
            .expect("expected decoded frame");
        assert_eq!(frame, expected);
        assert!(
            decoder
                .next_frame()
                .expect("EOF should return None")
                .is_none()
        );
    }

    #[test]
    fn test_frame_decoder_errors_on_short_header_truncated_frame_and_corrupt_deflate() {
        // Header shorter than HEADER_LEN bytes.
        assert!(FrameDecoder::new(&b"BA1B"[..]).is_err());

        // Truncated second frame: 4 bytes per frame, provide 7 bytes total.
        let truncated = encode_stream(8, 4, 30, &[1, 2, 3, 4, 5, 6, 7]);
        let mut decoder =
            FrameDecoder::new(truncated.as_slice()).expect("valid header should initialize");
        let first = decoder
            .next_frame()
            .expect("first complete frame should decode")
            .expect("expected first frame");
        assert_eq!(first, [1, 2, 3, 4]);

        let err = decoder
            .next_frame()
            .expect_err("truncated trailing frame should return an error");
        assert!(
            err.to_string().contains("Truncated"),
            "unexpected error message for truncated frame: {err}"
        );

        // Corrupt raw deflate bytes after a valid header.
        let mut corrupt = build_header(8, 2, 30).to_vec();
        corrupt.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        let mut corrupt_decoder =
            FrameDecoder::new(corrupt.as_slice()).expect("valid header should initialize");
        assert!(corrupt_decoder.next_frame().is_err());
    }

    #[test]
    fn test_encode_gray_frames_roundtrip_and_threshold() {
        let header = VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, 8, 2, 15)
            .expect("8x2 header should be valid");
        let threshold = 100u8;

        // Frame 0: row 0 = [100, 99, 255, 0, 100, 0, 200, 99] -> 0b1010_1010 = 0xAA
        //          row 1 = [99, 100, 255, 0, 0, 100, 200, 0]  -> 0b0110_0110 = 0x66
        // Frame 1: all below threshold (black) -> [0x00, 0x00]
        let mut gray = Vec::new();
        gray.extend_from_slice(&[100, 99, 255, 0, 100, 0, 200, 99]);
        gray.extend_from_slice(&[99, 100, 255, 0, 0, 100, 200, 0]);
        gray.extend_from_slice(&[99; 16]);

        let mut encoded = Vec::new();
        let count = encode_gray_frames(gray.as_slice(), &mut encoded, &header, threshold)
            .expect("encoding valid grayscale frames should succeed");
        assert_eq!(count, 2);

        let mut decoder =
            FrameDecoder::new(encoded.as_slice()).expect("encoded stream should decode");
        assert_eq!(decoder.header, header);

        let f0 = decoder
            .next_frame()
            .expect("first frame should decode")
            .expect("expected first frame");
        assert_eq!(f0, [0xAA, 0x66]);

        let f1 = decoder
            .next_frame()
            .expect("second frame should decode")
            .expect("expected second frame");
        assert_eq!(f1, [0x00, 0x00]);

        assert!(
            decoder
                .next_frame()
                .expect("EOF after final frame should succeed")
                .is_none()
        );
    }

    #[test]
    fn test_encode_gray_frames_empty_short_reads_truncated_and_flush_error() {
        let header = VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, 8, 2, 30)
            .expect("8x2 header should be valid");

        // Empty grayscale input -> 0 frames, valid header + empty deflate payload.
        let mut empty_out = Vec::new();
        let count = encode_gray_frames(&[][..], &mut empty_out, &header, 128)
            .expect("empty input should succeed with 0 frames");
        assert_eq!(count, 0);
        let mut decoder =
            FrameDecoder::new(empty_out.as_slice()).expect("empty encoded stream should parse");
        assert!(
            decoder
                .next_frame()
                .expect("empty encoded stream should hit EOF")
                .is_none()
        );

        // Short reads + ErrorKind::Interrupted should be retried cleanly.
        let one_frame = [255u8; 16];
        let mut short_out = Vec::new();
        let count = encode_gray_frames(
            InterruptedShortReader::new(&one_frame),
            &mut short_out,
            &header,
            128,
        )
        .expect("encoder should retry short and interrupted reads");
        assert_eq!(count, 1);
        let mut decoder =
            FrameDecoder::new(short_out.as_slice()).expect("encoded stream should decode");
        assert_eq!(
            decoder
                .next_frame()
                .expect("frame should decode")
                .expect("expected frame"),
            [0xFF, 0xFF]
        );

        // Truncated grayscale frame (10 of 16 bytes) should fail.
        let mut trunc_out = Vec::new();
        let err = encode_gray_frames(&[128u8; 10][..], &mut trunc_out, &header, 128)
            .expect_err("truncated grayscale frame should return an error");
        assert!(
            err.to_string().contains("Truncated"),
            "unexpected truncation error: {err}"
        );

        // Flush failure on the output writer must be propagated, not swallowed.
        let mut failing_writer = FailingFlushWriter(Vec::new());
        let err = encode_gray_frames(one_frame.as_slice(), &mut failing_writer, &header, 128)
            .expect_err("flush error should be propagated");
        assert!(
            err.to_string().contains("flush"),
            "unexpected flush error message: {err}"
        );
    }

    #[test]
    fn test_video_header_frame_buffer_capacity() {
        let gray1 = VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, 64, 48, 30)
            .expect("gray1 header should be valid");
        assert_eq!(gray1.frame_buffer_capacity(), (64 * 3 + 1) * 24);

        let gray4 = VideoHeader::new(PixelFormat::Gray4, Compression::Deflate, 10, 4, 24)
            .expect("gray4 header should be valid");
        assert_eq!(gray4.frame_buffer_capacity(), (10 * 41 + 5) * 2);

        // Odd width and non-square height must compute rows from height, not width.
        let gray8 = VideoHeader::new(PixelFormat::Gray8, Compression::Deflate, 1, 48, 30)
            .expect("gray8 1x48 header should be valid");
        assert_eq!(gray8.frame_buffer_capacity(), (41 + 5) * 24);
    }

    #[test]
    fn test_encode_gray4_frames_quantization_and_roundtrip() {
        let header = VideoHeader::new(PixelFormat::Gray4, Compression::Deflate, 6, 2, 24)
            .expect("6x2 gray4 header should be valid");

        // Exact nearest-neighbor rounding boundaries for (px * 15 + 127) / 255:
        // 0 -> 0, 8 -> 0, 9 -> 1, 25 -> 1, 26 -> 2, 128 -> 8  => [0x00, 0x11, 0x28]
        // 238 -> 14, 246 -> 14, 247 -> 15, 255 -> 15, 17 -> 1, 221 -> 13 => [0xEE, 0xFF, 0x1D]
        let gray = [0u8, 8, 9, 25, 26, 128, 238, 246, 247, 255, 17, 221];

        let mut encoded = Vec::new();
        // threshold is ignored for gray4.
        let count = encode_gray_frames(gray.as_slice(), &mut encoded, &header, 255)
            .expect("encoding gray4 frame should succeed");
        assert_eq!(count, 1);

        let mut decoder =
            FrameDecoder::new(encoded.as_slice()).expect("encoded gray4 stream should decode");
        assert_eq!(decoder.header, header);
        assert_eq!(
            decoder
                .next_frame()
                .expect("gray4 frame should decode")
                .expect("expected gray4 frame"),
            [0x00, 0x11, 0x28, 0xEE, 0xFF, 0x1D]
        );
        assert!(
            decoder
                .next_frame()
                .expect("EOF after gray4 frame should succeed")
                .is_none()
        );
    }

    #[test]
    fn test_encode_gray8_frames_lossless_roundtrip() {
        let header = VideoHeader::new(PixelFormat::Gray8, Compression::Deflate, 5, 2, 30)
            .expect("5x2 gray8 header should be valid");

        let frame0 = [0u8, 1, 127, 128, 255, 17, 64, 192, 254, 42];
        let frame1 = [255u8, 200, 150, 100, 50, 0, 10, 20, 30, 40];
        let mut raw = Vec::with_capacity(20);
        raw.extend_from_slice(&frame0);
        raw.extend_from_slice(&frame1);

        let mut encoded = Vec::new();
        let count = encode_gray_frames(raw.as_slice(), &mut encoded, &header, 0)
            .expect("encoding gray8 frames should succeed");
        assert_eq!(count, 2);

        let mut decoder =
            FrameDecoder::new(encoded.as_slice()).expect("encoded gray8 stream should decode");
        assert_eq!(decoder.header, header);
        assert_eq!(
            decoder
                .next_frame()
                .expect("first gray8 frame should decode")
                .expect("expected first gray8 frame"),
            frame0
        );
        assert_eq!(
            decoder
                .next_frame()
                .expect("second gray8 frame should decode")
                .expect("expected second gray8 frame"),
            frame1
        );
        assert!(
            decoder
                .next_frame()
                .expect("EOF after gray8 frames should succeed")
                .is_none()
        );
    }
}
