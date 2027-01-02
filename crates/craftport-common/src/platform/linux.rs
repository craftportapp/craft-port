// SPDX-FileCopyrightText: 2027 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{fs::File, path::Path, process::Command, sync::OnceLock};

use crate::fs::host_path;
use crate::platform::Libc;

const HOST_PROBE_BINARIES: &[&[&str]] = &[
    // The one path even NixOS and Flatpak agree on.
    &["usr", "bin", "env"],
    &["bin", "sh"],
    &["usr", "bin", "sh"],
    &["bin", "ls"],
    &["usr", "bin", "ls"],
];

fn detect_host_libc() -> Libc {
    for segments in HOST_PROBE_BINARIES {
        if let Some(libc) = Libc::from_elf(&host_path(segments)) {
            return libc;
        }
    }

    if let Some(libc) = detect_libc_via_ldd() {
        return libc;
    }

    if cfg!(target_env = "musl") {
        Libc::Musl
    } else {
        Libc::Glibc
    }
}

fn classify_interp(interp: &str) -> Option<Libc> {
    // Only check the basename to avoid false matches from parent directories.
    let name = interp.rsplit('/').next()?;
    if name.starts_with("ld-musl") {
        Some(Libc::Musl)
    } else if name.starts_with("ld-linux") {
        Some(Libc::Glibc)
    } else {
        None
    }
}

fn classify_ldd_output(stdout: &str, stderr: &str) -> Option<Libc> {
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if combined.contains("musl") {
        Some(Libc::Musl)
    } else if combined.contains("glibc") || combined.contains("gnu libc") {
        Some(Libc::Glibc)
    } else {
        None
    }
}

fn detect_libc_via_ldd() -> Option<Libc> {
    let output = Command::new("ldd")
        .env("LC_ALL", "C")
        .arg("--version")
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);

    // musl's `ldd --version` exits non-zero and prints version info to stderr.
    let stderr = String::from_utf8_lossy(&output.stderr);
    classify_ldd_output(&stdout, &stderr)
}

pub(super) fn current_libc() -> Libc {
    static CURRENT: OnceLock<Libc> = OnceLock::new();
    *CURRENT.get_or_init(detect_host_libc)
}

pub(super) fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

pub(super) fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
}

pub(super) fn session_type() -> String {
    std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

impl Libc {
    /// Detects the libc required by an ELF executable from its `PT_INTERP` header.
    pub fn from_elf(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let interp = crate::elf::read_elf_interp(&mut file)?;
        classify_interp(&interp)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::fs::TempDirGuard;

    fn make_elf64_with_interp(interp: Option<&[u8]>) -> Vec<u8> {
        let phdr_count = usize::from(interp.is_some());
        let data_offset = 64 + 56 * phdr_count;
        let payload = interp.unwrap_or(&[]);
        let mut buf = vec![0u8; data_offset + payload.len()];

        buf[0..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2; // ELFCLASS64
        buf[5] = 1; // ELFDATA2LSB

        if !payload.is_empty() {
            buf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
            buf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
            buf[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum

            let phdr = &mut buf[64..120];
            phdr[0..4].copy_from_slice(&3u32.to_le_bytes()); // PT_INTERP
            phdr[8..16].copy_from_slice(&(data_offset as u64).to_le_bytes()); // p_offset
            phdr[32..40].copy_from_slice(&(payload.len() as u64).to_le_bytes()); // p_filesz

            buf[data_offset..].copy_from_slice(payload);
        }

        buf
    }

    #[test]
    fn test_classify_interp() {
        for musl in [
            "/lib/ld-musl-x86_64.so.1",
            "/lib/ld-musl-aarch64.so.1",
            "/nix/store/abc123-musl-1.2.5/lib/ld-musl-x86_64.so.1",
            "/opt/ld-linux/ld-musl-x86_64.so.1",
            "ld-musl-x86_64.so.1",
        ] {
            assert_eq!(classify_interp(musl), Some(Libc::Musl), "interp: {musl}");
        }

        for glibc in [
            "/lib64/ld-linux-x86-64.so.2",
            "/lib/ld-linux-aarch64.so.1",
            "/lib/ld-linux.so.2",
            "/lib/ld-linux-armhf.so.3",
            "/nix/store/abc123-glibc-2.40/lib/ld-linux-x86-64.so.2",
            "/opt/ld-musl/ld-linux-x86-64.so.2",
            "ld-linux-x86-64.so.2",
        ] {
            assert_eq!(classify_interp(glibc), Some(Libc::Glibc), "interp: {glibc}");
        }

        for unknown in ["", "/", "/lib/ld-uClibc.so.0", "/usr/bin/env"] {
            assert_eq!(classify_interp(unknown), None, "interp: {unknown}");
        }
    }

    #[test]
    fn test_classify_ldd_output() {
        // musl ldd prints to stderr
        assert_eq!(
            classify_ldd_output("", "musl libc (x86_64)\nVersion 1.2.5\n"),
            Some(Libc::Musl)
        );
        // Arch / Fedora glibc prints "GNU libc" to stdout
        assert_eq!(
            classify_ldd_output("ldd (GNU libc) 2.40\nCopyright (C) 2024", ""),
            Some(Libc::Glibc)
        );
        // Ubuntu / Debian glibc prints "GLIBC" to stdout
        assert_eq!(
            classify_ldd_output("ldd (Ubuntu GLIBC 2.39-0ubuntu8) 2.39\n", ""),
            Some(Libc::Glibc)
        );
        // Unknown or empty output
        assert_eq!(classify_ldd_output("", ""), None);
        assert_eq!(classify_ldd_output("unknown dynamic linker", "error"), None);
    }

    #[test]
    fn test_libc_from_elf() {
        let temp = TempDirGuard::create_in_temp("craftport-platform-elf").expect("create temp dir");

        let musl_bin = temp.path().join("musl_bin");
        fs::write(
            &musl_bin,
            make_elf64_with_interp(Some(b"/lib/ld-musl-x86_64.so.1\0")),
        )
        .expect("write musl bin");
        assert_eq!(Libc::from_elf(&musl_bin), Some(Libc::Musl));

        let glibc_bin = temp.path().join("glibc_bin");
        fs::write(
            &glibc_bin,
            make_elf64_with_interp(Some(b"/lib64/ld-linux-x86-64.so.2\0")),
        )
        .expect("write glibc bin");
        assert_eq!(Libc::from_elf(&glibc_bin), Some(Libc::Glibc));

        let static_bin = temp.path().join("static_bin");
        fs::write(&static_bin, make_elf64_with_interp(None)).expect("write static bin");
        assert_eq!(Libc::from_elf(&static_bin), None);

        let unknown_bin = temp.path().join("unknown_bin");
        fs::write(
            &unknown_bin,
            make_elf64_with_interp(Some(b"/lib/ld-uClibc.so.0\0")),
        )
        .expect("write unknown bin");
        assert_eq!(Libc::from_elf(&unknown_bin), None);

        let script = temp.path().join("script.sh");
        fs::write(&script, b"#!/bin/sh\necho hi\n").expect("write script");
        assert_eq!(Libc::from_elf(&script), None);

        assert_eq!(Libc::from_elf(&temp.path().join("missing")), None);
    }

    #[test]
    fn test_host_probe_binaries_paths() {
        let resolved: Vec<std::path::PathBuf> =
            HOST_PROBE_BINARIES.iter().copied().map(host_path).collect();

        assert_eq!(
            resolved,
            vec![
                std::path::PathBuf::from("/usr/bin/env"),
                std::path::PathBuf::from("/bin/sh"),
                std::path::PathBuf::from("/usr/bin/sh"),
                std::path::PathBuf::from("/bin/ls"),
                std::path::PathBuf::from("/usr/bin/ls"),
            ]
        );
    }

    #[test]
    fn test_is_wayland_session_env_detection() {
        use crate::test_util::TempEnv;

        let mut env = TempEnv::lock_blocking();
        env.remove("WAYLAND_DISPLAY");
        env.remove("XDG_SESSION_TYPE");
        assert!(!is_wayland_session());

        env.set("XDG_SESSION_TYPE", "x11");
        assert!(!is_wayland_session());

        env.set("XDG_SESSION_TYPE", "Wayland");
        assert!(is_wayland_session());

        env.set("XDG_SESSION_TYPE", "x11");
        env.set("WAYLAND_DISPLAY", "wayland-0");
        assert!(is_wayland_session());
    }

    #[test]
    fn test_session_type_env_detection() {
        use crate::test_util::TempEnv;

        let mut env = TempEnv::lock_blocking();
        env.remove("XDG_SESSION_TYPE");
        assert_eq!(session_type(), "unknown");

        env.set("XDG_SESSION_TYPE", "");
        assert_eq!(session_type(), "unknown");

        env.set("XDG_SESSION_TYPE", "wayland");
        assert_eq!(session_type(), "wayland");

        env.set("XDG_SESSION_TYPE", "x11");
        assert_eq!(session_type(), "x11");
    }
}
