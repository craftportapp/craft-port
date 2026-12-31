// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! ```text
//! ████████████████████████████████████████████████████████████████
//! █████████████████████████████████████▀▀▀████████████████████████
//! ████████████████████████████████████      ▀██▀▀█████████████████
//! ████████████████████████████████████▄           ▀███████████████
//! ██████████████████████████████████▀▀              ██████████████
//! ████████████████████████████████▀                  █████████████
//! ████████████████████████████████                   ▀████████████
//! ███████████████████████████████                     ████████████
//! ███████████████████████████████                      ███████████
//! ████████████████████████████████▄                    ███████████
//! ███████████████████████████████████                  ███████████
//! ██████████████████████████████████▄                  ███████████
//! ████████████████████████████████████▄                ███████████
//! █████████████████████████████████████   ▀            ███████████
//! █████████████████████████████████████               ▄███████████
//! ██████████████████▀▀    ▀████████████             ██████████████
//! █████████████████▀       ██████████▀▀            ▄██████████████
//! ██████████████████       ▀▀███████               █▄█████████████
//! ██████████████████▄           ▀▀█▀                ██████████████
//! █████████████████████▄▄                           ██████████████
//! ███████████████████████                           ██▀▀██████████
//! ███████████████████████                             ▄▄██████████
//! ██████████████████████▀                            ▀████████████
//! ██████████████████████                              ▀███████████
//! ```

mod codec;
mod render;

use std::io::{BufReader, BufWriter, IsTerminal, Read, Write};

use anyhow::{Context, bail};
use craftport_common::fs::TempFileGuard;

use crate::{
    cli::bad_apple::{BadAppleArgs, BadAppleCommand, EncodeArgs, PlayArgs},
    commands::{
        CliContext,
        bad_apple::{
            codec::{FrameDecoder, VideoHeader, encode_gray_frames},
            render::render_frame,
        },
    },
};

fn read_bounded_stderr(mut stderr: std::process::ChildStderr) -> String {
    let mut buf = Vec::new();
    let _ = stderr.by_ref().take(16 * 1024).read_to_end(&mut buf);
    // Drain any remaining stderr so ffmpeg cannot block on a full pipe.
    let _ = std::io::copy(&mut stderr, &mut std::io::sink());
    String::from_utf8_lossy(&buf).trim().to_string()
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
        header.fps(),
        header.width(),
        header.height()
    );

    let mut tmp = TempFileGuard::new(&args.output);
    let out_file = std::fs::File::create(tmp.path())
        .with_context(|| format!("Failed to create output file: {}", args.output.display()))?;

    let mut child = match std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&args.input)
        .args(["-vf", &filter, "-f", "rawvideo", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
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
    let stderr = child
        .stderr
        .take()
        .context("Failed to capture ffmpeg stderr")?;

    let stderr_handle = std::thread::spawn(move || read_bounded_stderr(stderr));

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

            let stderr_msg = stderr_handle.join().unwrap_or_default();
            if stderr_msg.is_empty() {
                return Err(err);
            }
            let msg = format!("{err} (ffmpeg stderr: {stderr_msg})");
            return Err(err.context(msg));
        }
    };

    let status = child.wait().context("Failed to wait for ffmpeg")?;
    let stderr_msg = stderr_handle.join().unwrap_or_default();
    if !status.success() {
        if stderr_msg.is_empty() {
            bail!("ffmpeg exited with status {status}");
        } else {
            bail!("ffmpeg exited with status {status}: {stderr_msg}")
        }
    }

    anyhow::ensure!(frames > 0, "ffmpeg produced no video frames");

    std::fs::rename(tmp.path(), &args.output)
        .with_context(|| format!("Failed to write output file: {}", args.output.display()))?;
    tmp.disarm();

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
        let _ = stderr.write_all(b"\x1b[0m\x1b[?25h\x1b[?1049l");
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

    let header = decoder.header.clone();
    let fps = u64::from(header.fps());
    let mut rendered = String::with_capacity(header.frame_buffer_capacity());

    let _guard = TerminalGuard::enter()?;
    let mut output = String::with_capacity(rendered.capacity() + 32);

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    let start = tokio::time::Instant::now();
    let mut frame_idx: u64 = 0;

    while let Some(frame) = decoder.next_frame()? {
        render_frame(frame, &header, &mut rendered);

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
    use crate::{
        cli::bad_apple::{Compression, PixelFormat},
        commands::bad_apple::render::render_half_block,
        test_util::non_interactive_ctx,
    };

    #[test]
    fn test_frame_decoder_from_buffered_file_and_render() {
        let temp = TempDirGuard::create_in_temp("cli_bad_apple_file")
            .expect("failed to create temp test dir");
        let file_path = temp.path().join("sample.ba1b");

        let expected_header =
            VideoHeader::new(PixelFormat::Gray1, Compression::Deflate, 64, 48, 30)
                .expect("64x48 header should be valid");
        let frame0 = [0xFFu8; 384];
        let mut frame1 = [0x00u8; 384];
        frame1[0] = 0x80;

        let mut encoded = expected_header.to_bytes().to_vec();
        let mut encoder = DeflateEncoder::new(Vec::new(), FlateCompression::fast());
        encoder
            .write_all(&frame0)
            .expect("writing first frame into deflate encoder should succeed");
        encoder
            .write_all(&frame1)
            .expect("writing second frame into deflate encoder should succeed");
        let compressed = encoder
            .finish()
            .expect("finishing deflate encoder should succeed");
        encoded.extend_from_slice(&compressed);
        std::fs::write(&file_path, &encoded).expect("writing temp .ba1b file should succeed");

        let file = File::open(&file_path).expect("opening temp .ba1b file should succeed");
        let mut decoder =
            FrameDecoder::new(io::BufReader::new(file)).expect("header from file should parse");
        assert_eq!(decoder.header, expected_header);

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
    async fn test_run_encode_rejects_missing_input_and_invalid_dimensions() {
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

        // Existing input with invalid per-format widths must fail before spawning ffmpeg.
        let dummy_input = temp.path().join("dummy.mp4");
        std::fs::write(&dummy_input, b"not a real video")
            .expect("writing dummy input file should succeed");
        for (format, bad_width) in [
            (PixelFormat::Gray1, 65),
            (PixelFormat::Gray4, 65),
            (PixelFormat::Gray8, 1024),
        ] {
            let invalid_dim_args = BadAppleArgs {
                command: BadAppleCommand::Encode(EncodeArgs {
                    input: dummy_input.clone(),
                    output: output.clone(),
                    width: bad_width,
                    height: 48,
                    fps: 30,
                    threshold: 128,
                    format,
                    compression: Compression::Deflate,
                }),
            };
            let err = run(&ctx, &invalid_dim_args)
                .await
                .expect_err("invalid width should fail validation");
            assert!(
                err.to_string().contains("Invalid video width"),
                "unexpected dimension error for {format} width {bad_width}: {err}"
            );
            assert!(
                !output.exists(),
                "output file must not be created when header validation fails"
            );
        }

        // Pre-existing output file must stay intact and leave no temp files on validation failure.
        let existing_payload = b"existing valid ba1b";
        std::fs::write(&output, existing_payload)
            .expect("writing sentinel existing output file should succeed");
        let existing_invalid_args = BadAppleArgs {
            command: BadAppleCommand::Encode(EncodeArgs {
                input: dummy_input,
                output: output.clone(),
                width: 65,
                height: 48,
                fps: 30,
                threshold: 128,
                format: PixelFormat::Gray4,
                compression: Compression::Deflate,
            }),
        };
        assert!(run(&ctx, &existing_invalid_args).await.is_err());
        assert_eq!(
            std::fs::read(&output).expect("existing output file should remain readable"),
            existing_payload
        );
        let leftover_tmp: Vec<_> = std::fs::read_dir(temp.path())
            .expect("reading temp dir should succeed")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(
            leftover_tmp.is_empty(),
            "unexpected leftover temp files: {leftover_tmp:?}"
        );
    }
}
