// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod config;
pub mod crash;
pub mod dirs;
pub mod error;
pub mod export;
pub mod gpu;
pub mod instance;
pub mod java;
pub mod launch;
pub mod manager;
pub mod manual;
pub mod mods;
pub mod native_libs;
pub mod system;
pub mod task;
#[cfg(any(test, feature = "test-util"))]
pub mod test_util;
#[cfg(feature = "update-check")]
pub mod update;

pub use config::LauncherConfig;
pub use dirs::LauncherDirs;
pub use error::{CoreError, Result};
pub use instance::{Instance, InstanceConfig, ModLoader};
pub use manager::*;
