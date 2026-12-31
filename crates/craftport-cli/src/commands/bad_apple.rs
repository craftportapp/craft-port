// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{BufReader, BufWriter, IsTerminal, Read, Write};

use anyhow::{Context, bail};
use flate2::read::DeflateDecoder;

use crate::{
    cli::bad_apple::{
        BadAppleArgs, BadAppleCommand, Compression, EncodeArgs, PixelFormat, PlayArgs,
    },
    commands::CliContext,
};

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
/// 8..10    2    width         u16 LE (multiple of 8, < 1024)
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
    pub fn new(
        pixel_format: PixelFormat,
        compression: Compression,
        width: u16,
        height: u16,
        fps: u8,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            pixel_format == PixelFormat::Gray1,
            "Unsupported pixel format: {pixel_format} (only gray1 is currently supported)"
        );

        anyhow::ensure!(
            compression == Compression::Deflate,
            "Unsupported compression type: {compression} (only deflate is currently supported)"
        );

        anyhow::ensure!(
            width > 0 && width.is_multiple_of(8) && width < 1024,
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
        usize::from(self.width / 8) * usize::from(self.height)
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
}

pub struct FrameDecoder<R: Read> {
    header: VideoHeader,
    decoder: DeflateDecoder<R>,
    buf: Vec<u8>,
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
    let mut packed_buf = vec![0u8; header.frame_bytes()];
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

        packed_buf.fill(0);
        for (idx, &px) in gray_buf.iter().enumerate() {
            // Treat as white if greater than or equal to the threshold
            if px >= threshold
                && let Some(byte) = packed_buf.get_mut(idx / 8)
            {
                *byte |= 0x80_u8 >> (idx % 8);
            }
        }
        encoder
            .write_all(&packed_buf)
            .context("Failed to write encoded Bad Apple frame")?;
        frame_count += 1;
    }
}

fn run_encode(ctx: &CliContext, args: &EncodeArgs) -> anyhow::Result<()> {
    anyhow::ensure!(
        args.input.is_file(),
        "Input video file does not exist: {}",
        args.input.display()
    );

    let header = VideoHeader::new(
        args.format,
        args.compression,
        args.width,
        args.height,
        args.fps,
    )?;
    let filter = format!(
        "fps={},scale={}:{}:flags=area,format=gray",
        header.fps, header.width, header.height
    );

    let mut child = match std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&args.input)
        .args(["-vf", &filter, "-f", "rawvideo", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            bail!("ffmpeg was not found in PATH");
        }
        Err(err) => return Err(err).context("Failed to spawn ffmpeg"),
    };

    let stdout = child
        .stdout
        .take()
        .context("Failed to capture ffmpeg stdout")?;

    let out_file = match std::fs::File::create(&args.output) {
        Ok(file) => file,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err).with_context(|| {
                format!("Failed to create output file: {}", args.output.display())
            });
        }
    };

    let frames = match encode_gray_frames(
        BufReader::new(stdout),
        BufWriter::new(out_file),
        &header,
        args.threshold,
    ) {
        Ok(frames) => frames,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&args.output);
            return Err(err);
        }
    };

    let status = child.wait().context("Failed to wait for ffmpeg")?;
    if !status.success() {
        let _ = std::fs::remove_file(&args.output);
        bail!("ffmpeg exited with status {status}");
    }

    ctx.print_ok(&format!(
        "Encoded {frames} frames to {}",
        args.output.display()
    ));
    Ok(())
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> std::io::Result<Self> {
        let mut stderr = std::io::stderr().lock();
        // Alternate screen buffer, hide cursor, clear screen
        stderr.write_all(b"\x1b[?1049h\x1b[?25l\x1b[2J")?;
        stderr.flush()?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(b"\x1b[?25h\x1b[?1049l");
        let _ = stderr.flush();
    }
}

async fn run_play(ctx: &CliContext, args: &PlayArgs) -> anyhow::Result<()> {
    if ctx.json || !std::io::stderr().is_terminal() {
        bail!("Bad Apple requires an interactive terminal");
    }

    let file = std::fs::File::open(&args.path)
        .with_context(|| format!("Failed to open Bad Apple file: {}", args.path.display()))?;
    let mut decoder = FrameDecoder::new(std::io::BufReader::new(file))?;
    let width = usize::from(decoder.header.width);
    let height = usize::from(decoder.header.height);
    let fps = u64::from(decoder.header.fps);

    let _guard = TerminalGuard::enter()?;
    let mut rendered = String::with_capacity((width * 3 + 1) * (height / 2));
    let mut output = String::with_capacity(rendered.capacity() + 32);

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    let start = tokio::time::Instant::now();
    let mut frame_idx: u64 = 0;

    while let Some(frame) = decoder.next_frame()? {
        render_half_block(frame, width, height, &mut rendered);

        output.clear();
        // Start synchronized update, move cursor to home (1,1)
        output.push_str("\x1b[?2026h\x1b[H");
        output.push_str(&rendered);
        output.push_str("\x1b[?2026l");

        {
            let mut stderr = std::io::stderr().lock();
            stderr.write_all(output.as_bytes())?;
            stderr.flush()?;
        }

        frame_idx += 1;
        let deadline = start + std::time::Duration::from_nanos(frame_idx * 1_000_000_000 / fps);
        tokio::select! {
            biased;
            _ = &mut ctrl_c => break,
            _ = tokio::time::sleep_until(deadline) => {}
        }
    }

    Ok(())
}

pub async fn run(ctx: &CliContext, args: &BadAppleArgs) -> anyhow::Result<()> {
    match &args.command {
        BadAppleCommand::Encode(args) => run_encode(ctx, args),
        BadAppleCommand::Play(args) => run_play(ctx, args).await,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs::File, io, path::PathBuf};

    use craftport_common::fs::TempDirGuard;
    use flate2::{Compression as FlateCompression, write::DeflateEncoder};

    use super::*;
    use crate::test_util::non_interactive_ctx;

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

    fn build_header(width: u16, height: u16, fps: u8) -> [u8; HEADER_LEN] {
        build_header_raw(
            *MAGIC,
            VERSION,
            PixelFormat::Gray1 as u8,
            Compression::Deflate as u8,
            0,
            width,
            height,
            fps,
            [0, 0, 0],
        )
    }

    fn encode_stream(width: u16, height: u16, fps: u8, raw_frames: &[u8]) -> Vec<u8> {
        let mut out = build_header(width, height, fps).to_vec();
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

    #[test]
    fn test_pixel_format_and_compression_try_from_and_display() {
        assert_eq!(PixelFormat::try_from(0).unwrap(), PixelFormat::Gray1);
        assert_eq!(PixelFormat::try_from(1).unwrap(), PixelFormat::Gray4);
        assert_eq!(PixelFormat::try_from(2).unwrap(), PixelFormat::Gray8);
        assert!(PixelFormat::try_from(3).is_err());

        assert_eq!(PixelFormat::Gray1.to_string(), "gray1");
        assert_eq!(PixelFormat::Gray4.to_string(), "gray4");
        assert_eq!(PixelFormat::Gray8.to_string(), "gray8");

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

        // Largest valid dimensions below the 1024 upper bound.
        let max_valid = build_header(1016, 1022, 255);
        let parsed_max = VideoHeader::parse(&max_valid).expect("max valid header should parse");
        assert_eq!(parsed_max.frame_bytes(), 127 * 1022);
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
                "unimplemented gray4 pixel format",
                build_header_raw(*MAGIC, VERSION, 1, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unimplemented gray8 pixel format",
                build_header_raw(*MAGIC, VERSION, 2, 0, 0, 64, 48, 30, [0, 0, 0]),
            ),
            (
                "unknown pixel format",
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
                "zero width",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 0, 48, 30, [0, 0, 0]),
            ),
            (
                "non-multiple-of-8 width",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 12, 48, 30, [0, 0, 0]),
            ),
            (
                "width at upper bound",
                build_header_raw(*MAGIC, VERSION, 0, 0, 0, 1024, 48, 30, [0, 0, 0]),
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

    #[test]
    fn test_frame_decoder_from_buffered_file_and_render() {
        let temp = TempDirGuard::create_in_temp("cli_bad_apple_file")
            .expect("failed to create temp test dir");
        let file_path = temp.path().join("sample.ba1b");

        let frame0 = [0xFFu8; 384];
        let mut frame1 = [0x00u8; 384];
        frame1[0] = 0x80;
        let mut raw = Vec::with_capacity(384 * 2);
        raw.extend_from_slice(&frame0);
        raw.extend_from_slice(&frame1);

        let encoded = encode_stream(64, 48, 30, &raw);
        std::fs::write(&file_path, &encoded).expect("writing temp .ba1b file should succeed");

        let file = File::open(&file_path).expect("opening temp .ba1b file should succeed");
        let mut decoder =
            FrameDecoder::new(io::BufReader::new(file)).expect("header from file should parse");
        assert_eq!(
            decoder.header,
            VideoHeader {
                pixel_format: PixelFormat::Gray1,
                width: 64,
                height: 48,
                fps: 30,
            }
        );

        let mut rendered = String::new();
        let first = decoder
            .next_frame()
            .expect("decoding first frame from file should succeed")
            .expect("expected first frame");
        assert_eq!(first, &frame0);
        render_half_block(first, 64, 48, &mut rendered);
        assert_eq!(rendered.lines().count(), 24);
        assert!(rendered.lines().all(|line| line.chars().all(|c| c == '█')));

        let second = decoder
            .next_frame()
            .expect("decoding second frame from file should succeed")
            .expect("expected second frame");
        assert_eq!(second, &frame1);
        render_half_block(second, 64, 48, &mut rendered);
        assert!(rendered.starts_with("▀ "));

        assert!(
            decoder
                .next_frame()
                .expect("EOF after second frame should succeed")
                .is_none()
        );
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
    fn test_video_header_new_and_to_bytes_roundtrip() {
        let header = VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, 64, 48, 30)
            .expect("valid header parameters should succeed");
        let bytes = header.to_bytes();
        assert_eq!(&bytes[0..4], MAGIC);
        assert_eq!(bytes[4], VERSION);
        assert_eq!(bytes[5], PixelFormat::Gray1 as u8);
        assert_eq!(bytes[6], Compression::Deflate as u8);
        assert_eq!(bytes[7], 0);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 64);
        assert_eq!(u16::from_le_bytes([bytes[10], bytes[11]]), 48);
        assert_eq!(bytes[12], 30);
        assert_eq!(&bytes[13..16], &[0, 0, 0]);

        let parsed = VideoHeader::parse(&bytes).expect("serialized header should parse back");
        assert_eq!(parsed, header);

        for format in [PixelFormat::Gray4, PixelFormat::Gray8] {
            assert!(
                VideoHeader::new(format, Compression::Deflate, 64, 48, 30).is_err(),
                "unimplemented pixel format {format} should be rejected"
            );
        }

        for (w, h, fps) in [
            (0, 48, 30),
            (10, 48, 30),
            (1024, 48, 30),
            (64, 0, 30),
            (64, 3, 30),
            (64, 1024, 30),
            (64, 48, 0),
        ] {
            assert!(
                VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, w, h, fps).is_err(),
                "VideoHeader::new({w}, {h}, {fps}) should fail"
            );
        }
    }

    #[test]
    fn test_encode_gray_frames_roundtrip_threshold_and_render() {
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

        let mut rendered = String::new();
        let f0 = decoder
            .next_frame()
            .expect("first frame should decode")
            .expect("expected first frame");
        assert_eq!(f0, [0xAA, 0x66]);
        render_half_block(f0, 8, 2, &mut rendered);
        assert_eq!(rendered, "▀▄█ ▀▄█ ");

        let f1 = decoder
            .next_frame()
            .expect("second frame should decode")
            .expect("expected second frame");
        assert_eq!(f1, [0x00, 0x00]);
        render_half_block(f1, 8, 2, &mut rendered);
        assert_eq!(rendered, "        ");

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

    #[tokio::test]
    async fn test_run_play_rejects_json_non_interactive_context() {
        let ctx = non_interactive_ctx();
        let args = BadAppleArgs {
            command: BadAppleCommand::Play(PlayArgs {
                path: PathBuf::from("nonexistent.ba1b"),
            }),
        };
        let err = run(&ctx, &args)
            .await
            .expect_err("bad-apple play should reject non-interactive/JSON mode");
        assert!(
            err.to_string().contains("interactive terminal"),
            "unexpected error message: {err}"
        );
    }

    #[tokio::test]
    async fn test_run_encode_rejects_missing_input_invalid_dimensions_and_unsupported_format() {
        let temp = TempDirGuard::create_in_temp("cli_bad_apple_encode_guard")
            .expect("failed to create temp test dir");
        let ctx = non_interactive_ctx();
        let output = temp.path().join("out.ba1b");

        // Non-existent input must fail before creating the output file.
        let missing_args = BadAppleArgs {
            command: BadAppleCommand::Encode(EncodeArgs {
                input: temp.path().join("missing.mp4"),
                output: output.clone(),
                width: 64,
                height: 48,
                fps: 30,
                threshold: 128,
                format: PixelFormat::Gray1,
                compression: Compression::Deflate,
            }),
        };
        let err = run(&ctx, &missing_args)
            .await
            .expect_err("missing input file should fail");
        assert!(
            err.to_string().contains("does not exist"),
            "unexpected missing input error: {err}"
        );
        assert!(
            !output.exists(),
            "output file must not be created when input is missing"
        );

        // Existing input with invalid dimensions must fail before spawning ffmpeg.
        let dummy_input = temp.path().join("dummy.mp4");
        std::fs::write(&dummy_input, b"not a real video")
            .expect("writing dummy input file should succeed");
        let invalid_dim_args = BadAppleArgs {
            command: BadAppleCommand::Encode(EncodeArgs {
                input: dummy_input.clone(),
                output: output.clone(),
                width: 65,
                height: 48,
                fps: 30,
                threshold: 128,
                format: PixelFormat::Gray1,
                compression: Compression::Deflate,
            }),
        };
        let err = run(&ctx, &invalid_dim_args)
            .await
            .expect_err("invalid width should fail validation");
        assert!(
            err.to_string().contains("Invalid video width"),
            "unexpected dimension error: {err}"
        );
        assert!(
            !output.exists(),
            "output file must not be created when header validation fails"
        );

        // Unimplemented pixel format must be rejected rather than silently downgraded to gray1.
        let unsupported_format_args = BadAppleArgs {
            command: BadAppleCommand::Encode(EncodeArgs {
                input: dummy_input,
                output: output.clone(),
                width: 64,
                height: 48,
                fps: 30,
                threshold: 128,
                format: PixelFormat::Gray4,
                compression: Compression::Deflate,
            }),
        };
        let err = run(&ctx, &unsupported_format_args)
            .await
            .expect_err("gray4 format should fail validation");
        assert!(
            err.to_string().contains("Unsupported pixel format"),
            "unexpected format error: {err}"
        );
        assert!(
            !output.exists(),
            "output file must not be created when format validation fails"
        );
    }
}
