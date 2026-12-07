// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{maven::MavenCoordinate, version::is_newer_version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LwjglMajor {
    V2,
    V3,
}

/// Detect LWJGL major generation from a single Maven coordinate.
pub fn lwjgl_major_from_coord(coord: &str) -> Option<LwjglMajor> {
    let coord = coord.split_once('@').map_or(coord, |(p, _)| p);
    let mut parts = coord.split(':');
    let (group, artifact) = (parts.next()?, parts.next()?);

    if artifact != "lwjgl" {
        return None;
    }

    match group {
        "org.lwjgl.lwjgl" => Some(LwjglMajor::V2),
        "org.lwjgl" => Some(LwjglMajor::V3),
        _ => None,
    }
}

/// Detect the highest LWJGL major generation from any iterator of Maven coordinates.
pub fn detect_lwjgl_major<I, S>(coords: I) -> Option<LwjglMajor>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    coords
        .into_iter()
        .filter_map(|c| lwjgl_major_from_coord(c.as_ref()))
        .max()
}

/// Returns `true` if the Maven coordinate belongs to LWJGL 2 (`org.lwjgl.lwjgl`),
/// LWJGL 3 (`org.lwjgl`), or patched LWJGL 2 native packages (`org.glavo.hmcl:lwjgl2-natives`),
/// including sub-modules and native classifiers.
pub fn is_lwjgl_coord(coord: &str) -> bool {
    let coord = coord.split_once('@').map_or(coord, |(p, _)| p);
    let mut parts = coord.split(':');
    let (Some(group), Some(artifact)) = (parts.next(), parts.next()) else {
        return false;
    };

    if artifact.is_empty() {
        return false;
    }

    matches!(
        (group, artifact),
        ("org.lwjgl" | "org.lwjgl.lwjgl", _) | ("org.glavo.hmcl", "lwjgl2-natives")
    )
}

/// Detect the latest LWJGL 3 core bytecode version from any iterator of Maven coordinates
/// (matches `org.lwjgl:lwjgl:<version>` without a classifier).
pub fn detect_lwjgl3_version<I, S>(coords: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut latest: Option<String> = None;

    for coord in coords {
        let Some(parsed) = MavenCoordinate::parse(coord.as_ref()) else {
            continue;
        };

        if parsed.group != "org.lwjgl" || parsed.artifact != "lwjgl" || parsed.classifier.is_some()
        {
            continue;
        }

        if latest
            .as_deref()
            .is_none_or(|cur| is_newer_version(parsed.version, cur))
        {
            latest = Some(parsed.version.to_string());
        }
    }

    latest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lwjgl_major_from_coord() {
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209"),
            Some(LwjglMajor::V2)
        );
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl.lwjgl:lwjgl:2.9.4:natives-linux@jar"),
            Some(LwjglMajor::V2)
        );
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl:lwjgl:3.3.3"),
            Some(LwjglMajor::V3)
        );
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl:lwjgl:3.3.3:natives-linux"),
            Some(LwjglMajor::V3)
        );
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl:lwjgl:3.3.3@jar"),
            Some(LwjglMajor::V3)
        );

        // Non-core LWJGL artifacts and unrelated coordinates should return None.
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl:lwjgl-jemalloc:3.3.3"),
            None
        );
        assert_eq!(lwjgl_major_from_coord("org.lwjgl:lwjgl-glfw:3.3.3"), None);
        assert_eq!(
            lwjgl_major_from_coord("org.lwjgl.lwjgl:lwjgl_util:2.9.4-nightly-20150209"),
            None
        );
        assert_eq!(lwjgl_major_from_coord("com.mojang:lwjgl:1.0.0"), None);
        assert_eq!(lwjgl_major_from_coord("com.mojang:authlib:6.0.55"), None);
        assert_eq!(lwjgl_major_from_coord("invalid-coord"), None);
        assert_eq!(lwjgl_major_from_coord(""), None);
    }

    #[test]
    fn test_detect_lwjgl_major() {
        assert!(LwjglMajor::V2 < LwjglMajor::V3);

        let empty: [&str; 0] = [];
        assert_eq!(detect_lwjgl_major(empty), None);

        assert_eq!(
            detect_lwjgl_major([
                "com.mojang:authlib:6.0.55",
                "org.lwjgl:lwjgl-jemalloc:3.3.3",
                "org.lwjgl:lwjgl-glfw:3.3.3",
            ]),
            None
        );

        assert_eq!(
            detect_lwjgl_major([
                "com.mojang:authlib:1.5.25",
                "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
                "org.lwjgl.lwjgl:lwjgl_util:2.9.4-nightly-20150209",
            ]),
            Some(LwjglMajor::V2)
        );

        assert_eq!(
            detect_lwjgl_major([
                "com.mojang:authlib:6.0.55",
                "org.lwjgl:lwjgl:3.3.3",
                "org.lwjgl:lwjgl-jemalloc:3.3.3",
            ]),
            Some(LwjglMajor::V3)
        );

        // When both V2 and V3 are present, the highest major generation (V3) wins regardless of order.
        assert_eq!(
            detect_lwjgl_major([
                "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
                "org.lwjgl:lwjgl:3.3.3",
            ]),
            Some(LwjglMajor::V3)
        );
        assert_eq!(
            detect_lwjgl_major([
                "org.lwjgl:lwjgl:3.3.3",
                "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
            ]),
            Some(LwjglMajor::V3)
        );
    }

    #[test]
    fn test_is_lwjgl_coord() {
        // LWJGL 2 core, sub-modules, classifiers, and extension suffixes
        assert!(is_lwjgl_coord(
            "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209"
        ));
        assert!(is_lwjgl_coord(
            "org.lwjgl.lwjgl:lwjgl_util:2.9.4-nightly-20150209"
        ));
        assert!(is_lwjgl_coord(
            "org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209:natives-linux"
        ));
        assert!(is_lwjgl_coord(
            "org.lwjgl.lwjgl:lwjgl:2.9.4:natives-linux@jar"
        ));

        // LWJGL 3 core, sub-modules, classifiers, and extension suffixes
        assert!(is_lwjgl_coord("org.lwjgl:lwjgl:3.3.3"));
        assert!(is_lwjgl_coord("org.lwjgl:lwjgl-glfw:3.3.3"));
        assert!(is_lwjgl_coord("org.lwjgl:lwjgl-openal:3.3.3:natives-linux"));
        assert!(is_lwjgl_coord("org.lwjgl:lwjgl-freetype:3.3.3@jar"));
        assert!(is_lwjgl_coord("org.lwjgl:lwjgl-sdl:3.4.0:natives-linux"));

        // Patched LWJGL 2 native packages (ARM64)
        assert!(is_lwjgl_coord(
            "org.glavo.hmcl:lwjgl2-natives:2.9.3-linux-arm64"
        ));
        assert!(is_lwjgl_coord(
            "org.glavo.hmcl:lwjgl2-natives:2.9.3-linux-arm64:natives-linux"
        ));
        assert!(is_lwjgl_coord(
            "org.glavo.hmcl:lwjgl2-natives:2.9.3-linux-arm64@jar"
        ));

        // Non-LWJGL coordinates
        assert!(!is_lwjgl_coord("com.mojang:authlib:6.0.55"));
        assert!(!is_lwjgl_coord("com.mojang:lwjgl:1.0.0"));
        assert!(!is_lwjgl_coord(
            "net.java.jinput:jinput-platform:2.0.5:natives-linux"
        ));
        assert!(!is_lwjgl_coord("org.lwjgl.extra:lwjgl:1.0.0"));
        assert!(!is_lwjgl_coord("org.glavo.hmcl:other:1.0.0"));
        assert!(!is_lwjgl_coord("org.glavo.hmcl:"));

        // Empty or malformed coordinates
        assert!(!is_lwjgl_coord(""));
        assert!(!is_lwjgl_coord("org.lwjgl"));
        assert!(!is_lwjgl_coord("org.lwjgl:"));
        assert!(!is_lwjgl_coord("org.lwjgl:@jar"));
        assert!(!is_lwjgl_coord("org.lwjgl.lwjgl"));
        assert!(!is_lwjgl_coord("org.lwjgl.lwjgl:"));
    }

    #[test]
    fn test_detect_lwjgl3_version() {
        let empty: [&str; 0] = [];
        assert_eq!(detect_lwjgl3_version(empty), None);

        // Single LWJGL 3 bytecode artifact and extension suffix
        assert_eq!(
            detect_lwjgl3_version(["org.lwjgl:lwjgl:3.3.1"]),
            Some("3.3.1".to_string())
        );
        assert_eq!(
            detect_lwjgl3_version(["org.lwjgl:lwjgl:3.3.2@jar"]),
            Some("3.3.2".to_string())
        );

        // Multiple LWJGL 3 versions resolve to the latest one regardless of order
        assert_eq!(
            detect_lwjgl3_version(["org.lwjgl:lwjgl:3.3.1", "org.lwjgl:lwjgl:3.3.2"]),
            Some("3.3.2".to_string())
        );
        assert_eq!(
            detect_lwjgl3_version(["org.lwjgl:lwjgl:3.4.3", "org.lwjgl:lwjgl:3.3.2"]),
            Some("3.4.3".to_string())
        );

        // Ignore native classifiers, LWJGL 3 sub-modules, LWJGL 2, unrelated, and invalid coords
        assert_eq!(
            detect_lwjgl3_version([
                "org.lwjgl:lwjgl:3.4.3:natives-linux",
                "org.lwjgl:lwjgl:3.4.3:natives-linux-arm64",
                "org.lwjgl:lwjgl-glfw:3.4.3",
                "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
                "org.glavo.hmcl:lwjgl2-natives:2.9.3-linux-arm64",
                "com.mojang:authlib:6.0.55",
                "invalid-coord",
                "",
            ]),
            None
        );

        // Mixed list picks only the core bytecode LWJGL 3 version
        assert_eq!(
            detect_lwjgl3_version([
                "org.lwjgl:lwjgl:3.3.3:natives-linux-arm64",
                "org.lwjgl:lwjgl-glfw:3.3.3",
                "org.lwjgl:lwjgl:3.3.1",
            ]),
            Some("3.3.1".to_string())
        );
    }
}
