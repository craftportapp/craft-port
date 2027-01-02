// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use craftport_common::platform::Os;
use tracing::{debug, warn};
use zip::ZipArchive;

use crate::{MinecraftError, Result};

pub const DEFAULT_NATIVE_EXCLUDE: &str = "META-INF/";

#[derive(Debug, Clone)]
pub struct NativeArchive {
    /// Library coordinate name for logging.
    pub name: String,
    /// Full local path to the downloaded native `.jar` file.
    pub archive_path: PathBuf,
    /// Path prefixes to exclude during extraction (e.g., `["META-INF/"]`).
    pub exclude: Vec<String>,
}

impl NativeArchive {
    pub fn is_excluded(&self, entry_name: &str) -> bool {
        if entry_name.starts_with(DEFAULT_NATIVE_EXCLUDE) {
            return true;
        }

        self.exclude
            .iter()
            .any(|prefix| entry_name.starts_with(prefix))
    }
}

/// Extract a single native `.jar` archive into `natives_dir`.
pub fn extract_native_archive(archive: &NativeArchive, natives_dir: &Path) -> Result<()> {
    extract_native_archive_for_os(archive, natives_dir, Os::current())
}

pub fn extract_native_archive_for_os(
    archive: &NativeArchive,
    natives_dir: &Path,
    os: Os,
) -> Result<()> {
    debug!(
        "Extracting native library '{}' from {}",
        archive.name,
        archive.archive_path.display()
    );

    let file = File::open(&archive.archive_path).map_err(|source| MinecraftError::Io {
        path: archive.archive_path.clone(),
        source,
    })?;

    let mut zip = ZipArchive::new(file).map_err(|source| MinecraftError::Zip {
        path: archive.archive_path.clone(),
        source,
    })?;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|source| MinecraftError::Zip {
            path: archive.archive_path.clone(),
            source,
        })?;

        if entry.is_dir() {
            continue;
        }

        let entry_name = entry.name().to_string();

        if archive.is_excluded(&entry_name) {
            continue;
        }

        let rel_path = Path::new(&entry_name);

        if !craftport_common::fs::is_safe_relative_path(rel_path) {
            warn!(
                "Skipping unsafe zip entry '{}' in native archive '{}'",
                entry_name, archive.name
            );
            continue;
        }

        // Flatten directory structure
        let Some(file_name) = rel_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if !os.is_native_lib_file(file_name) {
            continue;
        }

        let dest_path = natives_dir.join(file_name);

        let mut buf = Vec::with_capacity(entry.size() as usize);

        entry
            .read_to_end(&mut buf)
            .map_err(|source| MinecraftError::Io {
                path: archive.archive_path.clone(),
                source,
            })?;

        craftport_common::fs::write_atomic(&dest_path, &buf).map_err(|source| {
            MinecraftError::Io {
                path: dest_path,
                source,
            }
        })?;
    }

    Ok(())
}

pub fn extract_all_natives(archives: &[NativeArchive], natives_dir: &Path) -> Result<()> {
    for archive in archives {
        extract_native_archive(archive, natives_dir)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::create_test_zip;
    use craftport_common::fs::TempDirGuard;

    #[test]
    fn test_native_archive_is_excluded() {
        let archive = NativeArchive {
            name: "org.lwjgl:lwjgl:3.3.3:natives-linux".to_string(),
            archive_path: PathBuf::from("/mock/lwjgl.jar"),
            exclude: vec!["custom/".to_string(), "ignored_dir/".to_string()],
        };

        // Default META-INF/ exclude
        assert!(archive.is_excluded("META-INF/MANIFEST.MF"));
        assert!(archive.is_excluded("META-INF/versions/9/module-info.class"));

        // Custom excludes
        assert!(archive.is_excluded("custom/libtest.so"));
        assert!(archive.is_excluded("ignored_dir/file.txt"));

        // Allowed files
        assert!(!archive.is_excluded("liblwjgl.so"));
        assert!(!archive.is_excluded("linux/x64/liblwjgl.so"));
        assert!(!archive.is_excluded("other/libfoo.so"));
    }

    #[test]
    fn test_extract_native_archive_filters_and_flattens_for_linux_and_macos() {
        let temp =
            TempDirGuard::create_in_temp("extract_filter").expect("failed to create temp test dir");
        let archive_path = temp.path().join("test_natives.jar");
        let linux_out = temp.path().join("natives_linux");
        let macos_out = temp.path().join("natives_macos");
        std::fs::create_dir_all(&linux_out).expect("failed to create linux natives output dir");
        std::fs::create_dir_all(&macos_out).expect("failed to create macos natives output dir");

        create_test_zip(
            &archive_path,
            &[
                ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0"),
                (
                    "META-INF/dummy.so",
                    b"should be excluded by default META-INF/",
                ),
                (
                    "META-INF/dummy.dylib",
                    b"should be excluded by default META-INF/",
                ),
                ("exclude_me/libignored.so", b"custom excluded"),
                ("exclude_me/libignored.dylib", b"custom excluded"),
                ("libvalid.so", b"ELF_ROOT_SO"),
                ("linux/x64/libnested.so", b"ELF_NESTED_SO"),
                ("libversioned.so.3.3", b"ELF_VERSIONED_SO"),
                ("windows.dll", b"DLL_FILE"),
                ("macos/arm64/liblwjgl.dylib", b"DYLIB_FILE"),
                ("libjinput-osx.jnilib", b"JNILIB_FILE"),
                ("readme.txt", b"TEXT_FILE"),
                ("empty_dir/", b""),
            ],
        );

        let archive = NativeArchive {
            name: "org.lwjgl:lwjgl:3.3.3:natives".to_string(),
            archive_path,
            exclude: vec!["exclude_me/".to_string()],
        };

        extract_native_archive_for_os(&archive, &linux_out, Os::Linux)
            .expect("linux extraction should succeed");

        assert_eq!(
            std::fs::read(linux_out.join("libvalid.so")).expect("libvalid.so should exist"),
            b"ELF_ROOT_SO"
        );
        assert_eq!(
            std::fs::read(linux_out.join("libnested.so")).expect("libnested.so should exist"),
            b"ELF_NESTED_SO"
        );
        assert_eq!(
            std::fs::read(linux_out.join("libversioned.so.3.3"))
                .expect("libversioned.so.3.3 should exist"),
            b"ELF_VERSIONED_SO"
        );
        assert!(!linux_out.join("MANIFEST.MF").exists());
        assert!(!linux_out.join("dummy.so").exists());
        assert!(!linux_out.join("libignored.so").exists());
        assert!(!linux_out.join("windows.dll").exists());
        assert!(!linux_out.join("liblwjgl.dylib").exists());
        assert!(!linux_out.join("libjinput-osx.jnilib").exists());
        assert!(!linux_out.join("readme.txt").exists());

        extract_native_archive_for_os(&archive, &macos_out, Os::Macos)
            .expect("macos extraction should succeed");

        assert_eq!(
            std::fs::read(macos_out.join("liblwjgl.dylib")).expect("liblwjgl.dylib should exist"),
            b"DYLIB_FILE"
        );
        assert_eq!(
            std::fs::read(macos_out.join("libjinput-osx.jnilib"))
                .expect("libjinput-osx.jnilib should exist"),
            b"JNILIB_FILE"
        );
        assert!(!macos_out.join("MANIFEST.MF").exists());
        assert!(!macos_out.join("dummy.dylib").exists());
        assert!(!macos_out.join("libignored.dylib").exists());
        assert!(!macos_out.join("libvalid.so").exists());
        assert!(!macos_out.join("libversioned.so.3.3").exists());
        assert!(!macos_out.join("windows.dll").exists());
        assert!(!macos_out.join("readme.txt").exists());
    }

    #[test]
    fn test_extract_native_archive_unsafe_entries_skipped() {
        let temp =
            TempDirGuard::create_in_temp("extract_unsafe").expect("failed to create temp test dir");
        let archive_path = temp.path().join("unsafe.jar");
        let natives_dir = temp.path().join("natives_out");
        std::fs::create_dir_all(&natives_dir).expect("failed to create natives output dir");

        let (valid_name, escaping_name) = match Os::current() {
            Os::Linux => ("valid.so", "../escaping.so"),
            Os::Macos => ("valid.dylib", "../escaping.dylib"),
        };

        create_test_zip(
            &archive_path,
            &[(valid_name, b"VALID_NATIVE"), (escaping_name, b"UNSAFE")],
        );

        let archive = NativeArchive {
            name: "test:unsafe:1.0".to_string(),
            archive_path,
            exclude: Vec::new(),
        };

        extract_native_archive(&archive, &natives_dir)
            .expect("extraction should ignore unsafe entry");
        assert!(natives_dir.join(valid_name).exists());
        assert!(
            !temp
                .path()
                .join(escaping_name.trim_start_matches("../"))
                .exists()
        );
    }

    #[test]
    fn test_extract_native_archive_errors() {
        let temp =
            TempDirGuard::create_in_temp("extract_errors").expect("failed to create temp test dir");
        let non_existent = temp.path().join("non_existent.jar");
        let natives_dir = temp.path().join("natives_out");
        std::fs::create_dir_all(&natives_dir).expect("failed to create natives output dir");

        let archive = NativeArchive {
            name: "test:missing:1.0".to_string(),
            archive_path: non_existent.clone(),
            exclude: Vec::new(),
        };

        let err = extract_native_archive(&archive, &natives_dir)
            .expect_err("should fail when archive does not exist");
        assert!(matches!(err, MinecraftError::Io { path, .. } if path == non_existent));

        let invalid_zip_path = temp.path().join("corrupt.jar");
        std::fs::write(&invalid_zip_path, b"not a zip file").expect("failed to write corrupt file");
        let corrupt_archive = NativeArchive {
            name: "test:corrupt:1.0".to_string(),
            archive_path: invalid_zip_path.clone(),
            exclude: Vec::new(),
        };

        let err2 = extract_native_archive(&corrupt_archive, &natives_dir)
            .expect_err("should fail for invalid zip content");
        assert!(matches!(err2, MinecraftError::Zip { path, .. } if path == invalid_zip_path));
    }

    #[test]
    fn test_extract_all_natives() {
        let temp =
            TempDirGuard::create_in_temp("extract_all").expect("failed to create temp test dir");
        let jar1 = temp.path().join("jar1.jar");
        let jar2 = temp.path().join("jar2.jar");
        let natives_dir = temp.path().join("natives_out");
        std::fs::create_dir_all(&natives_dir).expect("failed to create natives output dir");

        let (lib1, lib2) = match Os::current() {
            Os::Linux => ("libone.so", "libtwo.so"),
            Os::Macos => ("libone.dylib", "libtwo.jnilib"),
        };

        create_test_zip(&jar1, &[(lib1, b"ONE")]);
        create_test_zip(&jar2, &[(lib2, b"TWO")]);

        let archives = vec![
            NativeArchive {
                name: "test:one:1.0".to_string(),
                archive_path: jar1,
                exclude: Vec::new(),
            },
            NativeArchive {
                name: "test:two:1.0".to_string(),
                archive_path: jar2,
                exclude: Vec::new(),
            },
        ];

        extract_all_natives(&archives, &natives_dir).expect("extract all should succeed");
        assert_eq!(
            std::fs::read(natives_dir.join(lib1)).expect("first native should exist"),
            b"ONE"
        );
        assert_eq!(
            std::fs::read(natives_dir.join(lib2)).expect("second native should exist"),
            b"TWO"
        );
    }
}
