// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Returns the lowercase hex-encoded SHA-256 digest of the input bytes.
pub fn sha256_hex(input: impl AsRef<[u8]>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_ref());
    hex::encode(hasher.finalize())
}

/// Returns the lowercase hex-encoded SHA-1 digest of the input bytes.
pub fn sha1_hex(input: impl AsRef<[u8]>) -> String {
    let mut hasher = Sha1::new();
    hasher.update(input.as_ref());
    hex::encode(hasher.finalize())
}

pub fn is_valid_sha1(sha1: &str) -> bool {
    sha1.len() == 40 && sha1.bytes().all(|b| b.is_ascii_hexdigit())
}

const HASH_BUFFER_SIZE: usize = 64 * 1024;

// Standard 32-bit MurmurHash2 constants; CurseForge fixes the seed to 1.
const MURMUR2_M: u32 = 0x5bd1_e995;
const MURMUR2_R: u32 = 24;
const CURSEFORGE_MURMUR2_SEED: u32 = 1;

/// Streams a file and returns its lowercase hex-encoded SHA-1 digest.
pub fn sha1_file(path: &Path) -> io::Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(HASH_BUFFER_SIZE, file);
    let mut hasher = Sha1::new();
    io::copy(&mut reader, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Returns `true` for the four whitespace bytes CurseForge strips before hashing.
/// Note: `u8::is_ascii_whitespace` also strips form feed (`0x0C`), which breaks CurseForge matching.
fn is_cf_whitespace(b: u8) -> bool {
    // Purely CurseForge's legacy baggage, and I have to eat shit right along with it.
    matches!(b, b'\t' | b'\n' | b'\r' | b' ')
}

/// Counts non-whitespace bytes so MurmurHash2 can initialize `h = seed ^ len`.
fn count_cf_normalized_len(file: &mut File, buf: &mut [u8]) -> io::Result<u32> {
    let mut len: u64 = 0;
    loop {
        let n = file.read(buf)?;
        if n == 0 {
            break;
        }

        len = len.saturating_add(buf[..n].iter().filter(|&&b| !is_cf_whitespace(b)).count() as u64);
    }

    u32::try_from(len)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file too large for MurmurHash2"))
}

#[inline]
fn murmur2_mix_block(h: u32, block: [u8; 4]) -> u32 {
    let mut k = u32::from_le_bytes(block);
    k = k.wrapping_mul(MURMUR2_M);
    k ^= k >> MURMUR2_R;
    k = k.wrapping_mul(MURMUR2_M);
    h.wrapping_mul(MURMUR2_M) ^ k
}

/// Streams a file and computes its CurseForge fingerprint
/// (32-bit MurmurHash2 with seed 1 after stripping whitespace bytes).
pub fn curseforge_fingerprint_file(path: &Path) -> io::Result<u32> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; HASH_BUFFER_SIZE];

    let normalized_len = count_cf_normalized_len(&mut file, &mut buf)?;

    file.seek(SeekFrom::Start(0))?;
    let mut h = CURSEFORGE_MURMUR2_SEED ^ normalized_len;
    let mut tail = [0u8; 4];
    let mut tail_len = 0usize;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if is_cf_whitespace(b) {
                continue;
            }
            tail[tail_len] = b;
            tail_len += 1;
            if tail_len == tail.len() {
                h = murmur2_mix_block(h, tail);
                tail_len = 0;
            }
        }
    }

    if tail_len > 0 {
        for (i, &b) in tail[..tail_len].iter().enumerate() {
            h ^= u32::from(b) << (i * 8);
        }
        h = h.wrapping_mul(MURMUR2_M);
    }

    h ^= h >> 13;
    h = h.wrapping_mul(MURMUR2_M);
    h ^= h >> 15;
    Ok(h)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn test_sha256_hex_deterministic_and_known_vector() {
        let key1 = sha256_hex("https://example.com/icon.png");
        let key2 = sha256_hex("https://example.com/icon.png");
        let key3 = sha256_hex("https://example.com/other.png");

        assert_eq!(key1, key2);
        assert_ne!(key1, key3);
        assert_eq!(key1.len(), 64);
        assert!(
            key1.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );

        // Known SHA-256 test vector for b"hello"
        assert_eq!(
            sha256_hex(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn test_sha1_hex_deterministic_and_known_vector() {
        let key1 = sha1_hex("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
        let key2 = sha1_hex("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
        let key3 = sha1_hex("https://example.com/other.json");

        assert_eq!(key1, key2);
        assert_ne!(key1, key3);
        // SHA-1 is 40 lowercase hex chars
        assert_eq!(key1.len(), 40);
        assert!(
            key1.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );

        // Known SHA-1 test vector for b"hello"
        assert_eq!(
            sha1_hex(b"hello"),
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"
        );
    }

    #[test]
    fn test_is_valid_sha1() {
        assert!(is_valid_sha1("aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"));
        assert!(is_valid_sha1("AAF4C61DDCC5E8A2DABEDE0F3B482CD9AEA9434D"));
        assert!(is_valid_sha1("0123456789abcdefABCDEF0123456789abcdef01"));

        for invalid in [
            "",
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434", // 39 chars
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434dd", // 41 chars
            "gaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d", // non-hex
            " aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434", // whitespace
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434 ", // trailing whitespace
        ] {
            assert!(!is_valid_sha1(invalid), "expected invalid: '{invalid}'");
        }
    }
}
