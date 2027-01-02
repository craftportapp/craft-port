// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(target_os = "linux")]
mod linux;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Libc {
    Glibc,
    Musl,
    LibSystem,
}

impl Libc {
    /// Returns the libc environment of the host system.
    pub fn current() -> Self {
        #[cfg(target_os = "linux")]
        {
            linux::current_libc()
        }
        #[cfg(target_os = "macos")]
        {
            Self::LibSystem
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            compile_error!("Unsupported target OS");
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Glibc => "glibc",
            Self::Musl => "musl",
            Self::LibSystem => "libsystem",
        }
    }

    pub fn is_musl(self) -> bool {
        matches!(self, Libc::Musl)
    }
}

pub fn is_flatpak() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::is_flatpak()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn is_wayland_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::is_wayland_session()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn session_type() -> String {
    #[cfg(target_os = "linux")]
    {
        linux::session_type()
    }
    #[cfg(target_os = "macos")]
    {
        if std::env::var("GDK_BACKEND").is_ok_and(|v| v.eq_ignore_ascii_case("x11")) {
            "x11".to_string()
        } else {
            "quartz".to_string()
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        "unknown".to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Os {
    Linux,
    Macos,
}

impl Os {
    pub const fn current() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            compile_error!("Unsupported target OS");
        }
    }

    pub fn is_linux(self) -> bool {
        self == Self::Linux
    }

    pub fn is_macos(self) -> bool {
        self == Self::Macos
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
        }
    }

    pub const fn mojang_name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "osx", // Mojang legacy holdover—it's 2027 and still called "osx".
        }
    }

    pub fn is_native_lib_file(self, file_name: &str) -> bool {
        match self {
            Self::Linux => file_name.ends_with(".so") || file_name.contains(".so."),
            Self::Macos => file_name.ends_with(".dylib") || file_name.ends_with(".jnilib"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_libc_as_str_and_is_musl() {
        assert_eq!(Libc::Glibc.as_str(), "glibc");
        assert_eq!(Libc::Musl.as_str(), "musl");
        assert_eq!(Libc::LibSystem.as_str(), "libsystem");
        assert!(!Libc::Glibc.is_musl());
        assert!(Libc::Musl.is_musl());
        assert!(!Libc::LibSystem.is_musl());
    }

    #[test]
    fn test_libc_current_is_stable() {
        let first = Libc::current();
        let second = Libc::current();
        assert_eq!(first, second);
        assert_eq!(first.is_musl(), first == Libc::Musl);

        #[cfg(target_os = "linux")]
        assert_ne!(first, Libc::LibSystem);

        #[cfg(target_os = "macos")]
        assert_eq!(first, Libc::LibSystem);
    }

    #[test]
    fn test_os_metadata_and_predicates() {
        assert!(Os::Linux.is_linux());
        assert!(!Os::Linux.is_macos());
        assert_eq!(Os::Linux.as_str(), "linux");
        assert_eq!(Os::Linux.mojang_name(), "linux");

        assert!(!Os::Macos.is_linux());
        assert!(Os::Macos.is_macos());
        assert_eq!(Os::Macos.as_str(), "macos");
        assert_eq!(Os::Macos.mojang_name(), "osx");

        #[cfg(target_os = "linux")]
        assert_eq!(Os::current(), Os::Linux);

        #[cfg(target_os = "macos")]
        assert_eq!(Os::current(), Os::Macos);
    }

    #[test]
    fn test_os_is_native_lib_file() {
        for valid_linux in ["liblwjgl.so", "libglfw.so.3", "libopenal.so.1.23.1"] {
            assert!(
                Os::Linux.is_native_lib_file(valid_linux),
                "expected Linux native lib: {valid_linux}"
            );
            assert!(
                !Os::Macos.is_native_lib_file(valid_linux),
                "unexpected macOS native lib: {valid_linux}"
            );
        }

        for invalid_linux in ["foo.socket", "bar.source", "readme.txt", "lwjgl.dll", "so"] {
            assert!(
                !Os::Linux.is_native_lib_file(invalid_linux),
                "unexpected Linux native lib: {invalid_linux}"
            );
        }

        for valid_macos in ["liblwjgl.dylib", "libopenal.jnilib"] {
            assert!(
                Os::Macos.is_native_lib_file(valid_macos),
                "expected macOS native lib: {valid_macos}"
            );
            assert!(
                !Os::Linux.is_native_lib_file(valid_macos),
                "unexpected Linux native lib: {valid_macos}"
            );
        }

        for invalid_macos in ["liblwjgl.dylib.bak", "dylib", "jnilib", "lwjgl.dll", ""] {
            assert!(
                !Os::Macos.is_native_lib_file(invalid_macos),
                "unexpected macOS native lib: {invalid_macos}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn test_is_wayland_session_false_on_macos() {
        use crate::test_util::TempEnv;

        let mut env = TempEnv::lock_blocking();
        env.set("WAYLAND_DISPLAY", "wayland-0");
        env.set("XDG_SESSION_TYPE", "wayland");
        assert!(!is_wayland_session());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn test_session_type_macos_detection() {
        use crate::test_util::TempEnv;

        let mut env = TempEnv::lock_blocking();
        env.remove("GDK_BACKEND");
        assert_eq!(session_type(), "quartz");

        env.set("GDK_BACKEND", "macos");
        assert_eq!(session_type(), "quartz");

        env.set("GDK_BACKEND", "x11");
        assert_eq!(session_type(), "x11");

        env.set("GDK_BACKEND", "X11");
        assert_eq!(session_type(), "x11");
    }
}
