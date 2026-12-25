// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reference: <https://gabi.xinuos.com/elf.pdf>

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use crate::arch::Arch;

const ELF_MAGIC: [u8; 4] = *b"\x7fELF";

const EI_CLASS: usize = 4;
const EI_DATA: usize = 5;

const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ELFDATA2MSB: u8 = 2;

const ET_DYN: u16 = 3;
const EM_386: u16 = 3;
const EM_ARM: u16 = 40;
const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;

const ELF32_EHDR_SIZE: usize = 52;
const ELF64_EHDR_SIZE: usize = 64;

const PT_INTERP: u32 = 3;
const ELF32_PHDR_SIZE: usize = 32;
const ELF64_PHDR_SIZE: usize = 56;

const MAX_PHNUM: usize = 256;
const MAX_PHENTSIZE: usize = 256;
const MAX_INTERP_LEN: usize = 4096;

/// Directly inspect the 20-byte ELF header to determine if it is compatible.
pub fn is_compatible_elf_so(path: &Path, arch: Option<Arch>, is_64bit: bool) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };

    let mut header = [0u8; 20];
    if file.read_exact(&mut header).is_err() {
        return false;
    }

    // First 4-byte magic number \x7fELF
    if header[0..4] != ELF_MAGIC {
        return false;
    }

    // Byte 5 (EI_CLASS): 0x02 = 64-bit, 0x01 = 32-bit
    let expected_class = if is_64bit { ELFCLASS64 } else { ELFCLASS32 };
    if header[EI_CLASS] != expected_class {
        return false;
    }

    // Byte 6 (EI_DATA): x86_64 & aarch64 = little-endian (0x01)
    if header[EI_DATA] != ELFDATA2LSB {
        return false;
    }

    // Must be a shared object (ET_DYN) and match the target architecture
    let e_type = u16::from_le_bytes([header[16], header[17]]);
    if e_type != ET_DYN {
        return false;
    }

    let e_machine = u16::from_le_bytes([header[18], header[19]]);
    match (arch, is_64bit) {
        (Some(Arch::X64), true) => e_machine == EM_X86_64,
        (Some(Arch::X64), false) => e_machine == EM_386,
        (Some(Arch::Aarch64), true) => e_machine == EM_AARCH64,
        (Some(Arch::Aarch64), false) => e_machine == EM_ARM,

        (None, _) => false,
    }
}

/// Reads the ELF file to determine the exact `PT_INTERP` dynamic linker path.
pub fn read_elf_interp(reader: &mut (impl Read + Seek)) -> Option<String> {
    let mut header = [0u8; ELF64_EHDR_SIZE];
    reader.seek(SeekFrom::Start(0)).ok()?;
    reader.read_exact(&mut header[..ELF32_EHDR_SIZE]).ok()?;
    if header[0..4] != ELF_MAGIC {
        return None;
    }

    let is_64 = match header[EI_CLASS] {
        ELFCLASS32 => false,
        ELFCLASS64 => true,
        _ => return None,
    };

    let is_le = match header[EI_DATA] {
        ELFDATA2LSB => true,
        ELFDATA2MSB => false,
        _ => return None,
    };

    if is_64 {
        reader.read_exact(&mut header[ELF32_EHDR_SIZE..]).ok()?;
    }

    let u16_at = |b: &[u8]| -> Option<u16> {
        let arr: [u8; 2] = b.try_into().ok()?;
        Some(if is_le {
            u16::from_le_bytes(arr)
        } else {
            u16::from_be_bytes(arr)
        })
    };

    let u32_at = |b: &[u8]| -> Option<u32> {
        let arr: [u8; 4] = b.try_into().ok()?;
        Some(if is_le {
            u32::from_le_bytes(arr)
        } else {
            u32::from_be_bytes(arr)
        })
    };

    let u64_at = |b: &[u8]| -> Option<u64> {
        let arr: [u8; 8] = b.try_into().ok()?;
        Some(if is_le {
            u64::from_le_bytes(arr)
        } else {
            u64::from_be_bytes(arr)
        })
    };

    let (phoff, phentsize, phnum) = if is_64 {
        (
            u64_at(&header[32..40])?,
            usize::from(u16_at(&header[54..56])?),
            usize::from(u16_at(&header[56..58])?),
        )
    } else {
        (
            u64::from(u32_at(&header[28..32])?),
            usize::from(u16_at(&header[42..44])?),
            usize::from(u16_at(&header[44..46])?),
        )
    };

    let min_entry = if is_64 {
        ELF64_PHDR_SIZE
    } else {
        ELF32_PHDR_SIZE
    };
    if phoff == 0
        || phnum == 0
        || phnum > MAX_PHNUM
        || phentsize < min_entry
        || phentsize > MAX_PHENTSIZE
    {
        return None;
    }

    reader.seek(SeekFrom::Start(phoff)).ok()?;

    let mut entry = vec![0u8; phentsize];

    for _ in 0..phnum {
        reader.read_exact(&mut entry).ok()?;
        if u32_at(&entry[0..4])? == PT_INTERP {
            let (offset, size) = if is_64 {
                (
                    u64_at(&entry[8..16])?,
                    usize::try_from(u64_at(&entry[32..40])?).ok()?,
                )
            } else {
                (
                    u64::from(u32_at(&entry[4..8])?),
                    usize::try_from(u32_at(&entry[16..20])?).ok()?,
                )
            };

            if size == 0 || size > MAX_INTERP_LEN {
                return None;
            }

            reader.seek(SeekFrom::Start(offset)).ok()?;
            let mut buf = vec![0u8; size];
            reader.read_exact(&mut buf).ok()?;
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return std::str::from_utf8(&buf[..end]).ok().map(str::to_owned);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Cursor};

    use super::*;
    use crate::fs::TempDirGuard;

    fn write_bytes(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("failed to create parent directory");
        }
        fs::write(path, bytes).expect("failed to write test file");
    }

    fn make_elf_header(class: u8, data: u8, e_type: u16, e_machine: u16) -> [u8; 20] {
        let mut header = [0u8; 20];
        header[0..4].copy_from_slice(&ELF_MAGIC);
        header[EI_CLASS] = class;
        header[EI_DATA] = data;
        header[16..18].copy_from_slice(&e_type.to_le_bytes());
        header[18..20].copy_from_slice(&e_machine.to_le_bytes());
        header
    }

    fn put_u16(buf: &mut [u8], val: u16, is_le: bool) {
        buf.copy_from_slice(&if is_le {
            val.to_le_bytes()
        } else {
            val.to_be_bytes()
        });
    }

    fn put_u32(buf: &mut [u8], val: u32, is_le: bool) {
        buf.copy_from_slice(&if is_le {
            val.to_le_bytes()
        } else {
            val.to_be_bytes()
        });
    }

    fn put_u64(buf: &mut [u8], val: u64, is_le: bool) {
        buf.copy_from_slice(&if is_le {
            val.to_le_bytes()
        } else {
            val.to_be_bytes()
        });
    }

    /// Builds a minimal synthetic ELF binary with the given program headers.
    fn build_elf(is_64: bool, is_le: bool, phdrs: &[(u32, Option<&[u8]>)]) -> Vec<u8> {
        let ehdr_size = if is_64 {
            ELF64_EHDR_SIZE
        } else {
            ELF32_EHDR_SIZE
        };
        let phdr_size = if is_64 {
            ELF64_PHDR_SIZE
        } else {
            ELF32_PHDR_SIZE
        };

        let phoff = ehdr_size;
        let phnum = phdrs.len();
        let mut data_offset = phoff + phdr_size * phnum;

        let mut payloads: Vec<(usize, &[u8])> = Vec::new();
        for (_, payload) in phdrs {
            if let Some(bytes) = payload {
                payloads.push((data_offset, bytes));
                data_offset += bytes.len();
            } else {
                payloads.push((0, &[]));
            }
        }

        let mut buf = vec![0u8; data_offset];
        buf[0..4].copy_from_slice(&ELF_MAGIC);
        buf[EI_CLASS] = if is_64 { ELFCLASS64 } else { ELFCLASS32 };
        buf[EI_DATA] = if is_le { ELFDATA2LSB } else { ELFDATA2MSB };

        if is_64 {
            put_u64(&mut buf[32..40], phoff as u64, is_le);
            put_u16(&mut buf[54..56], phdr_size as u16, is_le);
            put_u16(&mut buf[56..58], phnum as u16, is_le);
        } else {
            put_u32(&mut buf[28..32], phoff as u32, is_le);
            put_u16(&mut buf[42..44], phdr_size as u16, is_le);
            put_u16(&mut buf[44..46], phnum as u16, is_le);
        }

        for (idx, ((p_type, _), (offset, bytes))) in phdrs.iter().zip(payloads.iter()).enumerate() {
            let start = phoff + idx * phdr_size;
            let entry = &mut buf[start..start + phdr_size];
            put_u32(&mut entry[0..4], *p_type, is_le);
            if is_64 {
                put_u64(&mut entry[8..16], *offset as u64, is_le);
                put_u64(&mut entry[32..40], bytes.len() as u64, is_le);
            } else {
                put_u32(&mut entry[4..8], *offset as u32, is_le);
                put_u32(&mut entry[16..20], bytes.len() as u32, is_le);
            }
            if !bytes.is_empty() {
                buf[*offset..*offset + bytes.len()].copy_from_slice(bytes);
            }
        }

        buf
    }

    #[test]
    fn test_is_compatible_elf_so() {
        let temp = TempDirGuard::create_in_temp("craftport-elf-so").expect("create temp dir");

        let x86_64 = temp.path().join("x86_64.so");
        let i386 = temp.path().join("i386.so");
        let aarch64 = temp.path().join("aarch64.so");
        let arm = temp.path().join("arm.so");

        write_bytes(
            &x86_64,
            &make_elf_header(ELFCLASS64, ELFDATA2LSB, ET_DYN, EM_X86_64),
        );
        write_bytes(
            &i386,
            &make_elf_header(ELFCLASS32, ELFDATA2LSB, ET_DYN, EM_386),
        );
        write_bytes(
            &aarch64,
            &make_elf_header(ELFCLASS64, ELFDATA2LSB, ET_DYN, EM_AARCH64),
        );
        write_bytes(
            &arm,
            &make_elf_header(ELFCLASS32, ELFDATA2LSB, ET_DYN, EM_ARM),
        );

        // Matching architecture and bitness succeed
        assert!(is_compatible_elf_so(&x86_64, Some(Arch::X64), true));
        assert!(is_compatible_elf_so(&i386, Some(Arch::X64), false));
        assert!(is_compatible_elf_so(&aarch64, Some(Arch::Aarch64), true));
        assert!(is_compatible_elf_so(&arm, Some(Arch::Aarch64), false));

        // Cross-architecture, bitness mismatch, and unknown arch fail
        assert!(!is_compatible_elf_so(&x86_64, Some(Arch::X64), false));
        assert!(!is_compatible_elf_so(&x86_64, Some(Arch::Aarch64), true));
        assert!(!is_compatible_elf_so(&x86_64, None, true));
        assert!(!is_compatible_elf_so(&i386, Some(Arch::X64), true));
        assert!(!is_compatible_elf_so(&aarch64, Some(Arch::X64), true));
        assert!(!is_compatible_elf_so(&arm, Some(Arch::Aarch64), true));

        // Bad magic, big-endian, non-ET_DYN, truncated, and missing files fail
        let bad_magic = temp.path().join("bad_magic.so");
        write_bytes(&bad_magic, b"NOT_AN_ELF_BINARY_00");
        assert!(!is_compatible_elf_so(&bad_magic, Some(Arch::X64), true));

        let big_endian = temp.path().join("big_endian.so");
        write_bytes(
            &big_endian,
            &make_elf_header(ELFCLASS64, ELFDATA2MSB, ET_DYN, EM_X86_64),
        );
        assert!(!is_compatible_elf_so(&big_endian, Some(Arch::X64), true));

        let executable = temp.path().join("et_exec.so");
        write_bytes(
            &executable,
            &make_elf_header(ELFCLASS64, ELFDATA2LSB, 2, EM_X86_64),
        );
        assert!(!is_compatible_elf_so(&executable, Some(Arch::X64), true));

        let truncated = temp.path().join("truncated.so");
        write_bytes(&truncated, b"\x7fELF\x02\x01");
        assert!(!is_compatible_elf_so(&truncated, Some(Arch::X64), true));

        let missing = temp.path().join("does_not_exist.so");
        assert!(!is_compatible_elf_so(&missing, Some(Arch::X64), true));

        // Symlink to valid ELF succeeds; broken symlink fails
        let valid_link = temp.path().join("link_x86_64.so");
        std::os::unix::fs::symlink(&x86_64, &valid_link).expect("create valid symlink");
        assert!(is_compatible_elf_so(&valid_link, Some(Arch::X64), true));

        let broken_link = temp.path().join("broken_link.so");
        std::os::unix::fs::symlink(temp.path().join("gone.so"), &broken_link)
            .expect("create broken symlink");
        assert!(!is_compatible_elf_so(&broken_link, Some(Arch::X64), true));
    }

    #[test]
    fn test_read_elf_interp_variants() {
        let cases: &[(bool, bool, &[u8], &str)] = &[
            (
                true,
                true,
                b"/lib64/ld-linux-x86-64.so.2\0",
                "/lib64/ld-linux-x86-64.so.2",
            ),
            (
                true,
                false,
                b"/lib/ld-musl-aarch64.so.1\0",
                "/lib/ld-musl-aarch64.so.1",
            ),
            (false, true, b"/lib/ld-linux.so.2\0", "/lib/ld-linux.so.2"),
            (
                false,
                false,
                b"/nix/store/abc123-musl/lib/ld-musl-armhf.so.1\0",
                "/nix/store/abc123-musl/lib/ld-musl-armhf.so.1",
            ),
        ];

        for &(is_64, is_le, interp_bytes, expected) in cases {
            // Place PT_INTERP after PT_PHDR (6) and PT_LOAD (1) to verify iteration
            let elf = build_elf(
                is_64,
                is_le,
                &[(6, None), (1, None), (PT_INTERP, Some(interp_bytes))],
            );
            let mut cursor = Cursor::new(elf);
            assert_eq!(read_elf_interp(&mut cursor).as_deref(), Some(expected));
        }
    }

    #[test]
    fn test_read_elf_interp_nul_handling() {
        let no_nul = build_elf(
            true,
            true,
            &[(PT_INTERP, Some(b"/lib/ld-musl-x86_64.so.1"))],
        );
        assert_eq!(
            read_elf_interp(&mut Cursor::new(no_nul)).as_deref(),
            Some("/lib/ld-musl-x86_64.so.1")
        );

        let multi_nul = build_elf(
            true,
            true,
            &[(PT_INTERP, Some(b"/lib64/ld-linux-x86-64.so.2\0\0\0"))],
        );
        assert_eq!(
            read_elf_interp(&mut Cursor::new(multi_nul)).as_deref(),
            Some("/lib64/ld-linux-x86-64.so.2")
        );
    }

    #[test]
    fn test_read_elf_interp_static_binary_returns_none() {
        let elf = build_elf(true, true, &[(6, None), (1, None)]);
        assert_eq!(read_elf_interp(&mut Cursor::new(elf)), None);
    }

    #[test]
    fn test_read_elf_interp_malformed_and_boundary_cases() {
        // Non-ELF script
        assert_eq!(
            read_elf_interp(&mut Cursor::new(b"#!/bin/sh\necho hello\n".to_vec())),
            None
        );

        // Truncated headers (< ELF32_EHDR_SIZE and ELF64 truncated between 52 and 64)
        assert_eq!(
            read_elf_interp(&mut Cursor::new(b"\x7fELF\x02\x01".to_vec())),
            None
        );
        let mut truncated_64 = vec![0u8; ELF32_EHDR_SIZE + 4];
        truncated_64[0..4].copy_from_slice(&ELF_MAGIC);
        truncated_64[EI_CLASS] = ELFCLASS64;
        truncated_64[EI_DATA] = ELFDATA2LSB;
        assert_eq!(read_elf_interp(&mut Cursor::new(truncated_64)), None);

        // Invalid EI_CLASS and EI_DATA
        let mut bad_class = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        bad_class[EI_CLASS] = 0;
        assert_eq!(read_elf_interp(&mut Cursor::new(bad_class)), None);

        let mut bad_data = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        bad_data[EI_DATA] = 3;
        assert_eq!(read_elf_interp(&mut Cursor::new(bad_data)), None);

        // phoff == 0 and phnum == 0
        let mut zero_phoff = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u64(&mut zero_phoff[32..40], 0, true);
        assert_eq!(read_elf_interp(&mut Cursor::new(zero_phoff)), None);

        let mut zero_phnum = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u16(&mut zero_phnum[56..58], 0, true);
        assert_eq!(read_elf_interp(&mut Cursor::new(zero_phnum)), None);

        // phnum > MAX_PHNUM
        let mut huge_phnum = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u16(&mut huge_phnum[56..58], (MAX_PHNUM + 1) as u16, true);
        assert_eq!(read_elf_interp(&mut Cursor::new(huge_phnum)), None);

        // phentsize < ELF64_PHDR_SIZE and phentsize > MAX_PHENTSIZE
        let mut small_phentsize =
            build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u16(
            &mut small_phentsize[54..56],
            (ELF64_PHDR_SIZE - 1) as u16,
            true,
        );
        assert_eq!(read_elf_interp(&mut Cursor::new(small_phentsize)), None);

        let mut huge_phentsize =
            build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u16(
            &mut huge_phentsize[54..56],
            (MAX_PHENTSIZE + 1) as u16,
            true,
        );
        assert_eq!(read_elf_interp(&mut Cursor::new(huge_phentsize)), None);

        // PT_INTERP size == 0 and size > MAX_INTERP_LEN
        let zero_size = build_elf(true, true, &[(PT_INTERP, None)]);
        assert_eq!(read_elf_interp(&mut Cursor::new(zero_size)), None);

        let mut huge_size = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u64(
            &mut huge_size[ELF64_EHDR_SIZE + 32..ELF64_EHDR_SIZE + 40],
            (MAX_INTERP_LEN + 1) as u64,
            true,
        );
        assert_eq!(read_elf_interp(&mut Cursor::new(huge_size)), None);

        // Out-of-bounds phoff and p_offset
        let mut oob_phoff = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u64(&mut oob_phoff[32..40], 10_000, true);
        assert_eq!(read_elf_interp(&mut Cursor::new(oob_phoff)), None);

        let mut oob_offset = build_elf(true, true, &[(PT_INTERP, Some(b"/lib/ld-musl.so.1\0"))]);
        put_u64(
            &mut oob_offset[ELF64_EHDR_SIZE + 8..ELF64_EHDR_SIZE + 16],
            10_000,
            true,
        );
        assert_eq!(read_elf_interp(&mut Cursor::new(oob_offset)), None);

        // Invalid UTF-8 in PT_INTERP
        let invalid_utf8 = build_elf(true, true, &[(PT_INTERP, Some(&[0xff, 0xfe, 0x00]))]);
        assert_eq!(read_elf_interp(&mut Cursor::new(invalid_utf8)), None);
    }
}
