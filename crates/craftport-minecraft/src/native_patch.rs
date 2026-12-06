// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;

use craftport_common::arch::Arch;
use craftport_common::fs::is_safe_relative_path;
use craftport_common::hash::is_valid_sha1;
use craftport_common::maven::MavenCoordinate;
use craftport_common::maven::compare_maven_rules;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tracing::warn;

use crate::ExtractRules;
use crate::Library;
use crate::LibraryArtifact;
use crate::LibraryDownloads;
use crate::MinecraftError;
use crate::Result;
use crate::StringOrVec;

pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;
const DEFAULT_LINUX_CLASSIFIER: &str = "natives-linux";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PatchAction {
    /// Explicitly keep the original library entry and stop falling through to lower-priority rules.
    #[default]
    Keep,
    /// Remove this library entry from the launch manifest.
    Remove,
    /// Replace with the artifact identified by this key in `NativePatchTable::artifacts`.
    Replace(String),
}

impl PatchAction {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Keep => "keep",
            Self::Remove => "remove",
            Self::Replace(id) => id.as_str(),
        }
    }
}

impl Serialize for PatchAction {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PatchAction {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(serde::de::Error::custom("Patch action cannot be empty"));
        }

        match trimmed {
            "keep" => Ok(Self::Keep),
            "remove" => Ok(Self::Remove),
            id => Ok(Self::Replace(id.to_string())),
        }
    }
}

fn matches_version_predicate(actual: &str, pred: &str) -> bool {
    let Some((op, bound)) = VersionOp::parse_version_predicate(pred) else {
        return false;
    };

    match op {
        VersionOp::Eq => actual == bound,
        VersionOp::Lt => matches!(compare_maven_rules(actual, bound), Some(Ordering::Less)),
        VersionOp::Le => matches!(
            compare_maven_rules(actual, bound),
            Some(Ordering::Less | Ordering::Equal)
        ),
        VersionOp::Gt => matches!(compare_maven_rules(actual, bound), Some(Ordering::Greater)),
        VersionOp::Ge => matches!(
            compare_maven_rules(actual, bound),
            Some(Ordering::Greater | Ordering::Equal)
        ),
    }
}

fn matches_versions(actual: &str, exprs: &[String]) -> bool {
    if exprs.is_empty() {
        return true;
    }

    exprs.iter().any(|expr| {
        expr.split(',')
            .all(|part| matches_version_predicate(actual, part))
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchArtifact {
    /// Full Maven coordinate (`group:artifact:version[:classifier][@ext]`).
    pub coord: String,
    /// Repository alias defined in `NativePatchTable::repos` (used when `url` is not set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// Direct download URL override for non-Maven hosts (takes precedence over `repo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Optional relative library path override; defaults to `coordinate_to_path(&coord)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub sha1: String,
    pub size: u64,
    /// Extra path prefixes excluded during native extraction (`META-INF/` is always excluded by default).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchRule {
    /// One or more `group:artifact` coordinates (without version) to match against the manifest.
    #[serde(rename = "match")]
    pub target: StringOrVec,
    /// Version matchers evaluated as OR across entries and AND across comma-separated predicates
    /// (e.g. `">=3.1.0, <3.3.3"`). Empty matches any version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<String>,
    /// Action for the bytecode library JAR added to the JVM classpath (`-cp`).
    /// `None` means no opinion and falls through to later rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<PatchAction>,
    /// Action for the Linux native library JAR whose `.so` files are extracted into `natives_dir`.
    /// `None` means no opinion and falls through to later rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<PatchAction>,
}

impl PatchRule {
    /// Return `true` if this rule matches the given `group:artifact` and `version`.
    pub fn matches(&self, group_artifact: &str, version: &str) -> bool {
        let target_matched = match &self.target {
            StringOrVec::Single(s) => s == group_artifact,
            StringOrVec::Multiple(list) => list.iter().any(|s| s == group_artifact),
        };

        target_matched && matches_versions(version, &self.versions)
    }
}

/// Parsed native library patch table (either a standalone TOML file or merged `common` + arch table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePatchTable {
    pub schema: u32,
    /// Named Maven repository base URLs referenced by `PatchArtifact::repo`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repos: BTreeMap<String, String>,

    /// Reusable target artifact definitions keyed by local artifact ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artifacts: BTreeMap<String, PatchArtifact>,

    /// Replacement rules evaluated in order (top-to-bottom); for each slot (`java` / `native`),
    /// the first matching rule that specifies an action wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<PatchRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionOp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

impl VersionOp {
    pub fn parse_version_predicate(pred: &str) -> Option<(Self, &str)> {
        let trimmed = pred.trim();
        if trimmed.is_empty() {
            return None;
        }

        let (op, version) = if let Some(v) = trimmed.strip_prefix("<=") {
            (Self::Le, v.trim())
        } else if let Some(v) = trimmed.strip_prefix(">=") {
            (Self::Ge, v.trim())
        } else if let Some(v) = trimmed.strip_prefix('<') {
            (Self::Lt, v.trim())
        } else if let Some(v) = trimmed.strip_prefix('>') {
            (Self::Gt, v.trim())
        } else {
            (Self::Eq, trimmed)
        };

        if version.is_empty() || version.contains(['<', '>', '=']) {
            return None;
        }

        Some((op, version))
    }
}

enum LibraryKind {
    /// Non-Linux classifier or legacy non-Linux native; leave untouched.
    Ignore,
    /// Pure bytecode (classpath) library.
    JavaOnly,
    /// Pure Linux native library (either 1.19+ `:natives-linux` or legacy `natives["linux"]`).
    NativeOnly,
    /// Legacy mixed library containing both a bytecode artifact and a Linux native classifier.
    Mixed,
}

// All thanks to Mojang's terrible legacy design
// A single library entry can act as both -cp and a native archive, and even be duplicated with the same name. Pure genius.
fn split_mixed_library(lib: &Library) -> (Library, Library) {
    let mut java_only = lib.clone();
    java_only.natives = None;
    java_only.extract = None;
    if let Some(downloads) = &mut java_only.downloads {
        downloads.classifiers = None;
    }

    let mut native_only = lib.clone();
    if let Some(downloads) = &mut native_only.downloads {
        downloads.artifact = None;
    }

    (java_only, native_only)
}

fn classify_library(lib: &Library, classifier: Option<&str>) -> LibraryKind {
    if let Some(cls) = classifier {
        return if cls == DEFAULT_LINUX_CLASSIFIER {
            LibraryKind::NativeOnly
        } else {
            LibraryKind::Ignore
        };
    }

    let has_linux_native = lib
        .natives
        .as_ref()
        .is_some_and(|natives| natives.contains_key("linux"));
    let has_java_artifact = lib
        .downloads
        .as_ref()
        .is_some_and(|downloads| downloads.artifact.is_some());

    match (has_java_artifact, has_linux_native) {
        (true, true) => LibraryKind::Mixed,
        (false, true) => LibraryKind::NativeOnly,
        (false, false) if lib.natives.is_some() => LibraryKind::Ignore,
        (_, false) => LibraryKind::JavaOnly,
    }
}

impl NativePatchTable {
    /// Parse, merge, and validate a shared `common` TOML table with an architecture-specific TOML table.
    pub fn load(common_toml: &str, arch_toml: &str) -> Result<Self> {
        let common: Self = toml::from_str(common_toml)?;
        let arch: Self = toml::from_str(arch_toml)?;
        Self::merge(common, arch)
    }

    /// Return the built-in native patch table for the target Linux architecture, if any.
    pub fn for_arch(arch: Arch) -> Result<Option<&'static Self>> {
        match arch {
            Arch::X64 => Ok(None),
            // Built-in `linux-arm64.toml` is not bundled yet.
            Arch::Aarch64 => Ok(None),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != SUPPORTED_SCHEMA_VERSION {
            return Err(MinecraftError::NativePatchUnsupportedSchema {
                version: self.schema,
            });
        }

        for (name, base_url) in &self.repos {
            if name.trim().is_empty() || base_url.trim().is_empty() {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Repository '{name}' has an empty name or base URL"),
                });
            }
        }

        for (id, artifact) in &self.artifacts {
            if id.is_empty() || id != id.trim() || matches!(id.as_str(), "keep" | "remove") {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Artifact ID '{id}' is empty or reserved"),
                });
            }
            let Some(coord) = MavenCoordinate::parse(&artifact.coord) else {
                return Err(MinecraftError::InvalidMavenCoordinate {
                    coordinate: artifact.coord.clone(),
                });
            };

            if !is_safe_relative_path(Path::new(&coord.to_path())) {
                return Err(MinecraftError::InvalidMavenCoordinate {
                    coordinate: artifact.coord.clone(),
                });
            }

            if let Some(repo) = &artifact.repo
                && !self.repos.contains_key(repo)
            {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Artifact '{id}' references unknown repository '{repo}'"),
                });
            }

            if let Some(url) = &artifact.url
                && url.trim().is_empty()
            {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Artifact '{id}' has an empty URL override"),
                });
            }

            if artifact.repo.is_none() && artifact.url.is_none() {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Artifact '{id}' must specify either 'repo' or 'url'"),
                });
            }

            if let Some(path) = &artifact.path {
                let trimmed = path.trim();
                if !is_safe_relative_path(Path::new(trimmed)) {
                    return Err(MinecraftError::NativePatchInvalid {
                        reason: format!(
                            "Artifact '{id}' has an invalid relative path override: '{path}'"
                        ),
                    });
                }
            }

            if !is_valid_sha1(&artifact.sha1) {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!(
                        "Artifact '{id}' has an invalid SHA-1 checksum: '{}'",
                        artifact.sha1
                    ),
                });
            }
        }

        for (index, rule) in self.rules.iter().enumerate() {
            if rule.java.is_none() && rule.native.is_none() {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!(
                        "Rule #{index} must specify at least one of 'java' or 'native'"
                    ),
                });
            }

            let targets: &[String] = match &rule.target {
                StringOrVec::Single(s) => std::slice::from_ref(s),
                StringOrVec::Multiple(list) => list.as_slice(),
            };

            if targets.is_empty() {
                return Err(MinecraftError::NativePatchInvalid {
                    reason: format!("Rule #{index} has an empty match target list"),
                });
            }

            for target in targets {
                if !Self::is_valid_group_artifact(target) {
                    return Err(MinecraftError::NativePatchInvalid {
                        reason: format!(
                            "Rule #{index} has an invalid 'group:artifact' target: '{target}'"
                        ),
                    });
                }
            }

            for expr in &rule.versions {
                if !Self::is_valid_version_expr(expr) {
                    return Err(MinecraftError::NativePatchInvalid {
                        reason: format!("Rule #{index} has an invalid version matcher: '{expr}'"),
                    });
                }
            }

            for action in [&rule.java, &rule.native].into_iter().flatten() {
                if let PatchAction::Replace(id) = action
                    && !self.artifacts.contains_key(id)
                {
                    return Err(MinecraftError::NativePatchInvalid {
                        reason: format!("Rule #{index} references unknown artifact '{id}'"),
                    });
                }
            }
        }

        Ok(())
    }

    fn is_valid_version_expr(expr: &str) -> bool {
        let mut has_any = false;
        for part in expr.split(',') {
            if VersionOp::parse_version_predicate(part).is_none() {
                return false;
            }
            has_any = true;
        }
        has_any
    }

    fn is_valid_group_artifact(target: &str) -> bool {
        let Some((group, artifact)) = target.split_once(':') else {
            return false;
        };

        !group.is_empty()
            && !artifact.is_empty()
            && !artifact.contains(':')
            && !group.chars().any(char::is_whitespace)
            && !artifact.chars().any(char::is_whitespace)
    }

    /// Merge a shared `common` table with an architecture-specific `arch` table and validate the result.
    /// Entries and rules from `arch` take precedence over `common`.
    pub fn merge(common: Self, arch: Self) -> Result<Self> {
        if common.schema != SUPPORTED_SCHEMA_VERSION {
            return Err(MinecraftError::NativePatchUnsupportedSchema {
                version: common.schema,
            });
        }
        if arch.schema != SUPPORTED_SCHEMA_VERSION {
            return Err(MinecraftError::NativePatchUnsupportedSchema {
                version: arch.schema,
            });
        }

        let mut repos = common.repos;
        repos.extend(arch.repos);

        let mut artifacts = common.artifacts;
        artifacts.extend(arch.artifacts);

        let mut rules = arch.rules;
        rules.extend(common.rules);

        let merged = Self {
            schema: SUPPORTED_SCHEMA_VERSION,
            repos,
            artifacts,
            rules,
        };
        merged.validate()?;
        Ok(merged)
    }

    /// Resolve `(java_action, native_action)` for the given `group:artifact` and `version`(obtained from version metadata).
    /// Each slot takes the first matching rule that specifies an action, defaulting to `Keep`.
    pub fn resolve_actions(
        &self,
        group_artifact: &str,
        version: &str,
    ) -> (PatchAction, PatchAction) {
        let mut java = None;
        let mut native = None;

        for rule in &self.rules {
            if !rule.matches(group_artifact, version) {
                continue;
            }

            if java.is_none()
                && let Some(action) = &rule.java
            {
                java = Some(action.clone());
            }

            if native.is_none()
                && let Some(action) = &rule.native
            {
                native = Some(action.clone());
            }

            if java.is_some() && native.is_some() {
                break;
            }
        }

        (
            java.unwrap_or(PatchAction::Keep),
            native.unwrap_or(PatchAction::Keep),
        )
    }

    pub fn resolve_download(&self, artifact: &PatchArtifact) -> Option<(String, String)> {
        let rel_path = artifact
            .path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .or_else(|| MavenCoordinate::parse(&artifact.coord).map(|c| c.to_path()))?;

        let url = if let Some(url) = artifact
            .url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            url.to_string()
        } else {
            let repo_key = artifact.repo.as_deref()?;
            let base = self.repos.get(repo_key)?.trim();
            if base.is_empty() {
                return None;
            }
            format!(
                "{}/{}",
                base.trim_end_matches('/'),
                rel_path.trim_start_matches('/')
            )
        };

        Some((rel_path, url))
    }

    pub fn build_java_library(&self, id: &str) -> Option<Library> {
        let artifact = self.artifacts.get(id)?;
        let (rel_path, url) = self.resolve_download(artifact)?;

        Some(Library {
            name: artifact.coord.clone(),
            downloads: Some(LibraryDownloads {
                artifact: Some(LibraryArtifact {
                    path: Some(rel_path),
                    sha1: artifact.sha1.clone(),
                    size: artifact.size,
                    url,
                }),
                classifiers: None,
            }),
            url: None,
            sha1: None,
            size: None,
            natives: None,
            rules: None,
            extract: None,
        })
    }

    pub fn build_native_library(&self, id: &str) -> Option<Library> {
        let artifact = self.artifacts.get(id)?;
        let (rel_path, url) = self.resolve_download(artifact)?;
        let coord = MavenCoordinate::parse(&artifact.coord)?;
        let classifier_key = coord
            .classifier
            .unwrap_or(DEFAULT_LINUX_CLASSIFIER)
            .to_string();

        let native_artifact = LibraryArtifact {
            path: Some(rel_path),
            sha1: artifact.sha1.clone(),
            size: artifact.size,
            url,
        };

        let mut classifiers = HashMap::new();
        classifiers.insert(classifier_key.clone(), native_artifact);

        let mut natives = HashMap::new();
        natives.insert("linux".to_string(), classifier_key);

        let extract = (!artifact.exclude.is_empty()).then(|| ExtractRules {
            exclude: Some(artifact.exclude.clone()),
        });

        Some(Library {
            name: coord.base_coord(),
            downloads: Some(LibraryDownloads {
                artifact: None,
                classifiers: Some(classifiers),
            }),
            url: None,
            sha1: None,
            size: None,
            natives: Some(natives),
            rules: None,
            extract,
        })
    }

    fn apply_action(
        &self,
        original: &Library,
        action: &PatchAction,
        is_native: bool,
        seen: &mut HashSet<(bool, String)>,
        out: &mut Vec<Library>,
    ) {
        match action {
            PatchAction::Keep => out.push(original.clone()),
            PatchAction::Remove => {}
            PatchAction::Replace(id) => {
                let key = (is_native, id.clone());
                if seen.contains(&key) {
                    return;
                }

                let built = if is_native {
                    self.build_native_library(id)
                } else {
                    self.build_java_library(id)
                };

                match built {
                    Some(library) => {
                        seen.insert(key);
                        out.push(library);
                    }
                    None => {
                        warn!(
                            "Failed to resolve patch artifact '{}' for library '{}'; keeping original entry",
                            id, original.name
                        );
                        out.push(original.clone());
                    }
                }
            }
        }
    }

    /// Apply this patch table to a slice of libraries in memory, returning the patched list.
    pub fn patch_libraries(&self, libraries: &[Library]) -> Vec<Library> {
        let mut result = Vec::with_capacity(libraries.len());
        let mut seen: HashSet<(bool, String)> = HashSet::new();

        for lib in libraries {
            if !lib.is_allowed_on_linux() {
                result.push(lib.clone());
                continue;
            }

            let Some(coord) = MavenCoordinate::parse(&lib.name) else {
                result.push(lib.clone());
                continue;
            };

            let (java_action, native_action) =
                self.resolve_actions(&coord.group_artifact(), coord.version);

            match classify_library(lib, coord.classifier) {
                LibraryKind::Ignore => result.push(lib.clone()),
                LibraryKind::JavaOnly => {
                    self.apply_action(lib, &java_action, false, &mut seen, &mut result);
                }
                LibraryKind::NativeOnly => {
                    self.apply_action(lib, &native_action, true, &mut seen, &mut result);
                }
                LibraryKind::Mixed => {
                    if java_action == PatchAction::Keep && native_action == PatchAction::Keep {
                        result.push(lib.clone());
                    } else {
                        let (java_only, native_only) = split_mixed_library(lib);
                        self.apply_action(&java_only, &java_action, false, &mut seen, &mut result);
                        self.apply_action(
                            &native_only,
                            &native_action,
                            true,
                            &mut seen,
                            &mut result,
                        );
                    }
                }
            }
        }

        result
    }
}
