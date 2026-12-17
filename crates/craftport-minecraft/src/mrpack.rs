// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Doc: <https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack>

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
};

use craftport_common::fs::TempFileGuard;
use serde::{Deserialize, Serialize};
use tracing::warn;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    MinecraftError, ProjectHost, Result,
    modpack::{
        ModpackFile, ModpackFileSource, ModpackLoader, ModpackManifest, normalize_relative_path,
    },
    modrinth::{FileHashes, SideSupport},
};

const STORED_EXTENSIONS: &[&str] = &[
    "jar", "zip", "png", "jpg", "jpeg", "webp", "ogg", "gz", "xz", "zst", "mrpack",
];

pub const MRPACK_FORMAT_VERSION: u32 = 1;
pub const MRPACK_INDEX_FILE: &str = "modrinth.index.json";
pub const MRPACK_GAME: &str = "minecraft";

const fn default_required_side() -> SideSupport {
    SideSupport::Required
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MrpackFileEnv {
    #[serde(default = "default_required_side")]
    pub client: SideSupport,
    #[serde(default = "default_required_side")]
    pub server: SideSupport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackFile {
    /// Relative path inside the instance directory, e.g. "mods/sodium.jar"
    pub path: String,
    #[serde(default)]
    pub hashes: FileHashes,
    /// If omitted, the file is required on both client and server
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<MrpackFileEnv>,
    #[serde(default)]
    pub downloads: Vec<String>,
    pub file_size: u64,
}

impl MrpackFile {
    /// Returns `None` if unsupported on the client, `Some(true)` if required,
    /// and `Some(false)` if optional.
    pub fn client_requirement(&self) -> Option<bool> {
        match self.env.map(|env| env.client) {
            None | Some(SideSupport::Required | SideSupport::Unknown) => Some(true),
            Some(SideSupport::Optional) => Some(false),
            Some(SideSupport::Unsupported) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<MrpackFile>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
}

impl MrpackIndex {
    pub fn new(
        name: String,
        version_id: String,
        summary: Option<String>,
        game_version: &str,
        loader: Option<&ModpackLoader>,
        mut files: Vec<MrpackFile>,
    ) -> Result<Self> {
        let game_version = game_version.trim();
        if game_version.is_empty() {
            return Err(MinecraftError::ModpackEmptyDependencyVersion {
                dependency: "minecraft".to_string(),
            });
        }

        let mut dependencies = BTreeMap::new();
        dependencies.insert("minecraft".to_string(), game_version.to_string());

        if let Some(loader) = loader {
            let (key, version) = match loader {
                ModpackLoader::Fabric(v) => ("fabric-loader", v.trim()),
                ModpackLoader::Quilt(v) => ("quilt-loader", v.trim()),
                ModpackLoader::Forge(v) => ("forge", v.trim()),
                ModpackLoader::NeoForge(v) => ("neoforge", v.trim()),
            };
            if version.is_empty() {
                return Err(MinecraftError::ModpackEmptyDependencyVersion {
                    dependency: key.to_string(),
                });
            }
            dependencies.insert(key.to_string(), version.to_string());
        }

        for file in &mut files {
            file.path = normalize_relative_path(&file.path)?;
            for url in &mut file.downloads {
                let trimmed = url.trim();
                if trimmed.len() != url.len() {
                    *url = trimmed.to_string();
                }
            }
            if file.downloads.is_empty() || file.downloads.iter().any(String::is_empty) {
                return Err(MinecraftError::ModpackMissingDownloads {
                    path: file.path.clone(),
                });
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);

        let summary = summary
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Ok(Self {
            format_version: MRPACK_FORMAT_VERSION,
            game: MRPACK_GAME.to_string(),
            version_id: version_id.trim().to_string(),
            name: name.trim().to_string(),
            summary,
            files,
            dependencies,
        })
    }

    /// Write mrpack file
    pub fn write_to_zip(
        &self,
        output_path: &Path,
        overrides: &[(String, PathBuf)],
        mut on_progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let indexed_paths: HashSet<String> = self
            .files
            .iter()
            .map(|f| normalize_relative_path(&f.path))
            .collect::<Result<_>>()?;

        let mut normalized_overrides = Vec::with_capacity(overrides.len());
        for (raw_rel, src_path) in overrides {
            let rel = normalize_relative_path(raw_rel)?;
            if indexed_paths.contains(&rel) {
                warn!("Skipping override '{rel}' because it conflicts with an indexed file");
                continue;
            }
            normalized_overrides.push((rel, src_path.as_path()));
        }
        normalized_overrides.sort_by(|(a, _), (b, _)| a.cmp(b));
        normalized_overrides.dedup_by(|(a, _), (b, _)| a == b);

        if let Some(parent) = output_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|source| MinecraftError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        // Flatpak does not allow the creation of subfolders, use TempFileGuard
        let mut tmp_guard = TempFileGuard::new(output_path);
        let tmp_path = tmp_guard.path().to_path_buf();

        let total = (normalized_overrides.len() as u64) + 1;
        let mut done: u64 = 0;

        let tmp_file = File::create(&tmp_path).map_err(|source| MinecraftError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        let mut zip = ZipWriter::new(BufWriter::new(tmp_file));

        let index_json = serde_json::to_vec_pretty(self)?;

        // Slower than Zstd and worse than LZMA, yet Deflate is the English of compression—a 30-year-old relic that still owns ZIP, so we stick with it to keep other launchers from choking.
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file(MRPACK_INDEX_FILE, deflated)
            .map_err(|source| MinecraftError::Zip {
                path: tmp_path.clone(),
                source,
            })?;
        zip.write_all(&index_json)
            .map_err(|source| MinecraftError::Io {
                path: tmp_path.clone(),
                source,
            })?;
        done += 1;
        on_progress(done, total);

        for (rel_path, src_path) in normalized_overrides {
            // Use STORE (no compression) for already-compressed files to save time.
            let is_compressed = Path::new(&rel_path)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    STORED_EXTENSIONS
                        .iter()
                        .any(|c| ext.eq_ignore_ascii_case(c))
                });
            let method = if is_compressed {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            let options = SimpleFileOptions::default().compression_method(method);

            let entry_name = format!("overrides/{rel_path}");
            zip.start_file(&entry_name, options)
                .map_err(|source| MinecraftError::Zip {
                    path: tmp_path.clone(),
                    source,
                })?;

            let src_file = File::open(src_path).map_err(|source| MinecraftError::Io {
                path: src_path.to_path_buf(),
                source,
            })?;
            let mut reader = BufReader::new(src_file);
            io::copy(&mut reader, &mut zip).map_err(|source| MinecraftError::Io {
                path: src_path.to_path_buf(),
                source,
            })?;

            done += 1;
            on_progress(done, total);
        }

        let writer = zip.finish().map_err(|source| MinecraftError::Zip {
            path: tmp_path.clone(),
            source,
        })?;
        let file = writer.into_inner().map_err(|err| MinecraftError::Io {
            path: tmp_path.clone(),
            source: err.into_error(),
        })?;
        file.sync_all().map_err(|source| MinecraftError::Io {
            path: tmp_path.clone(),
            source,
        })?;

        drop(file);

        fs::rename(&tmp_path, output_path).map_err(|source| MinecraftError::Io {
            path: output_path.to_path_buf(),
            source,
        })?;

        tmp_guard.disarm();

        Ok(())
    }
}

fn parse_mrpack_dependencies(
    dependencies: &BTreeMap<String, String>,
) -> Result<(String, Option<ModpackLoader>)> {
    let mut game_version: Option<String> = None;
    let mut loader: Option<ModpackLoader> = None;

    for (key, value) in dependencies {
        let value = value.trim();
        if value.is_empty() {
            return Err(MinecraftError::ModpackEmptyDependencyVersion {
                dependency: key.clone(),
            });
        }

        if key == "minecraft" {
            game_version = Some(value.to_string());
            continue;
        }

        let parsed_loader = match key.as_str() {
            "fabric-loader" => ModpackLoader::Fabric(value.to_string()),
            "quilt-loader" => ModpackLoader::Quilt(value.to_string()),
            "forge" => ModpackLoader::Forge(value.to_string()),
            "neoforge" => ModpackLoader::NeoForge(value.to_string()),
            other => {
                return Err(MinecraftError::ModpackUnsupportedDependency {
                    dependency: other.to_string(),
                });
            }
        };

        if loader.is_some() {
            return Err(MinecraftError::ModpackMultipleModLoaders);
        }
        loader = Some(parsed_loader);
    }

    let game_version =
        game_version.ok_or_else(|| MinecraftError::ModpackMissingMinecraftVersion)?;

    Ok((game_version, loader))
}

impl TryFrom<MrpackIndex> for ModpackManifest {
    type Error = MinecraftError;

    fn try_from(index: MrpackIndex) -> Result<Self> {
        if index.format_version != MRPACK_FORMAT_VERSION {
            return Err(MinecraftError::ModpackUnsupportedFormatVersion {
                version: index.format_version,
            });
        }

        if index.game != MRPACK_GAME {
            return Err(MinecraftError::ModpackUnsupportedGame { game: index.game });
        }

        let (game_version, loader) = parse_mrpack_dependencies(&index.dependencies)?;

        let mut files = Vec::with_capacity(index.files.len());
        for file in index.files {
            let Some(required) = file.client_requirement() else {
                continue;
            };

            let normalized_path = normalize_relative_path(&file.path)?;
            if file.downloads.is_empty() || file.downloads.iter().any(|url| url.trim().is_empty()) {
                return Err(MinecraftError::ModpackMissingDownloads {
                    path: normalized_path,
                });
            }

            files.push(ModpackFile {
                source: ModpackFileSource::Direct {
                    path: normalized_path,
                    downloads: file.downloads,
                    size: file.file_size,
                    sha1: file.hashes.sha1,
                    sha512: file.hashes.sha512,
                },
                required,
            });
        }

        Ok(Self {
            host: ProjectHost::Modrinth,
            name: index.name,
            version: index.version_id,
            summary: index.summary,
            author: None,
            game_version,
            loader,
            recommended_ram_mb: None,
            override_dirs: vec!["overrides".to_string(), "client-overrides".to_string()],
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_file(path: &str, env: Option<MrpackFileEnv>, downloads: Vec<String>) -> MrpackFile {
        MrpackFile {
            path: path.to_string(),
            hashes: FileHashes {
                sha1: Some("deadbeef".to_string()),
                sha512: Some("cafebabe".to_string()),
            },
            env,
            downloads,
            file_size: 1024,
        }
    }

    fn base_index(dependencies: BTreeMap<String, String>, files: Vec<MrpackFile>) -> MrpackIndex {
        MrpackIndex {
            format_version: 1,
            game: "minecraft".to_string(),
            version_id: "1.0.0".to_string(),
            name: "Sample Pack".to_string(),
            summary: Some("A sample modpack".to_string()),
            files,
            dependencies,
        }
    }

    #[test]
    fn test_mrpack_file_client_requirement() {
        let no_env = sample_file(
            "mods/a.jar",
            None,
            vec!["https://example.com/a.jar".to_string()],
        );
        assert_eq!(no_env.client_requirement(), Some(true));

        let required = sample_file(
            "mods/b.jar",
            Some(MrpackFileEnv {
                client: SideSupport::Required,
                server: SideSupport::Unsupported,
            }),
            vec!["https://example.com/b.jar".to_string()],
        );
        assert_eq!(required.client_requirement(), Some(true));

        let unknown = sample_file(
            "mods/c.jar",
            Some(MrpackFileEnv {
                client: SideSupport::Unknown,
                server: SideSupport::Required,
            }),
            vec!["https://example.com/c.jar".to_string()],
        );
        assert_eq!(unknown.client_requirement(), Some(true));

        let optional = sample_file(
            "mods/d.jar",
            Some(MrpackFileEnv {
                client: SideSupport::Optional,
                server: SideSupport::Required,
            }),
            vec!["https://example.com/d.jar".to_string()],
        );
        assert_eq!(optional.client_requirement(), Some(false));

        let unsupported = sample_file(
            "mods/e.jar",
            Some(MrpackFileEnv {
                client: SideSupport::Unsupported,
                server: SideSupport::Required,
            }),
            vec!["https://example.com/e.jar".to_string()],
        );
        assert_eq!(unsupported.client_requirement(), None);

        // Omitting `client` in JSON defaults `client` to `Required`
        let json = r#"{
            "path": "mods/f.jar",
            "hashes": {},
            "env": { "server": "unsupported" },
            "downloads": ["https://example.com/f.jar"],
            "fileSize": 512
        }"#;
        let parsed: MrpackFile =
            serde_json::from_str(json).expect("failed to deserialize MrpackFile");
        assert_eq!(
            parsed.env.expect("env should be present").client,
            SideSupport::Required
        );
        assert_eq!(parsed.client_requirement(), Some(true));
    }

    #[test]
    fn test_mrpack_index_try_from_loaders_and_files() {
        let loader_cases = [
            (None, None),
            (
                Some(("fabric-loader", "0.15.11")),
                Some(ModpackLoader::Fabric("0.15.11".to_string())),
            ),
            (
                Some(("quilt-loader", "0.26.0")),
                Some(ModpackLoader::Quilt("0.26.0".to_string())),
            ),
            (
                Some(("forge", "47.2.0")),
                Some(ModpackLoader::Forge("47.2.0".to_string())),
            ),
            (
                Some(("neoforge", "21.1.72")),
                Some(ModpackLoader::NeoForge("21.1.72".to_string())),
            ),
        ];

        for (loader_entry, expected_loader) in loader_cases {
            let mut deps = BTreeMap::new();
            deps.insert("minecraft".to_string(), "1.20.1".to_string());
            if let Some((key, ver)) = loader_entry {
                deps.insert(key.to_string(), ver.to_string());
            }

            let files = vec![
                sample_file(
                    "mods\\sodium.jar",
                    None,
                    vec!["https://cdn.modrinth.com/sodium.jar".to_string()],
                ),
                sample_file(
                    "mods/iris.jar",
                    Some(MrpackFileEnv {
                        client: SideSupport::Optional,
                        server: SideSupport::Unsupported,
                    }),
                    vec![
                        "https://cdn.modrinth.com/iris.jar".to_string(),
                        "https://mirror.example.com/iris.jar".to_string(),
                    ],
                ),
                sample_file(
                    "mods/server-only.jar",
                    Some(MrpackFileEnv {
                        client: SideSupport::Unsupported,
                        server: SideSupport::Required,
                    }),
                    vec!["https://cdn.modrinth.com/server-only.jar".to_string()],
                ),
            ];

            let index = base_index(deps, files);
            let manifest = ModpackManifest::try_from(index)
                .expect("valid mrpack index should convert to ModpackManifest");

            assert_eq!(manifest.host, ProjectHost::Modrinth);
            assert_eq!(manifest.name, "Sample Pack");
            assert_eq!(manifest.version, "1.0.0");
            assert_eq!(manifest.summary.as_deref(), Some("A sample modpack"));
            assert_eq!(manifest.author, None);
            assert_eq!(manifest.game_version, "1.20.1");
            assert_eq!(manifest.loader, expected_loader);
            assert_eq!(manifest.recommended_ram_mb, None);
            assert_eq!(
                manifest.override_dirs,
                vec!["overrides".to_string(), "client-overrides".to_string()]
            );

            assert_eq!(
                manifest.files,
                vec![
                    ModpackFile {
                        source: ModpackFileSource::Direct {
                            path: "mods/sodium.jar".to_string(),
                            downloads: vec!["https://cdn.modrinth.com/sodium.jar".to_string()],
                            size: 1024,
                            sha1: Some("deadbeef".to_string()),
                            sha512: Some("cafebabe".to_string()),
                        },
                        required: true,
                    },
                    ModpackFile {
                        source: ModpackFileSource::Direct {
                            path: "mods/iris.jar".to_string(),
                            downloads: vec![
                                "https://cdn.modrinth.com/iris.jar".to_string(),
                                "https://mirror.example.com/iris.jar".to_string(),
                            ],
                            size: 1024,
                            sha1: Some("deadbeef".to_string()),
                            sha512: Some("cafebabe".to_string()),
                        },
                        required: false,
                    },
                ]
            );
        }
    }

    #[test]
    fn test_mrpack_index_validation_errors() {
        let mut valid_deps = BTreeMap::new();
        valid_deps.insert("minecraft".to_string(), "1.20.1".to_string());

        // Unsupported format version
        let mut bad_format = base_index(valid_deps.clone(), Vec::new());
        bad_format.format_version = 2;
        assert!(matches!(
            ModpackManifest::try_from(bad_format),
            Err(MinecraftError::ModpackUnsupportedFormatVersion { version: 2 })
        ));

        // Unsupported game
        let mut bad_game = base_index(valid_deps.clone(), Vec::new());
        bad_game.game = "other".to_string();
        assert!(matches!(
            ModpackManifest::try_from(bad_game),
            Err(MinecraftError::ModpackUnsupportedGame { ref game }) if game == "other"
        ));

        // Missing minecraft dependency
        let mut no_mc = BTreeMap::new();
        no_mc.insert("fabric-loader".to_string(), "0.15.11".to_string());
        assert!(matches!(
            ModpackManifest::try_from(base_index(no_mc, Vec::new())),
            Err(MinecraftError::ModpackMissingMinecraftVersion)
        ));

        // Empty or whitespace-only dependency version
        let mut empty_dep = valid_deps.clone();
        empty_dep.insert("fabric-loader".to_string(), "   ".to_string());
        assert!(matches!(
            ModpackManifest::try_from(base_index(empty_dep, Vec::new())),
            Err(MinecraftError::ModpackEmptyDependencyVersion { ref dependency })
                if dependency == "fabric-loader"
        ));

        // Unsupported dependency key
        let mut unsupported_dep = valid_deps.clone();
        unsupported_dep.insert("liteloader".to_string(), "1.12.2".to_string());
        assert!(matches!(
            ModpackManifest::try_from(base_index(unsupported_dep, Vec::new())),
            Err(MinecraftError::ModpackUnsupportedDependency { ref dependency })
                if dependency == "liteloader"
        ));

        // Multiple mod loaders
        let mut multi_loader = valid_deps.clone();
        multi_loader.insert("fabric-loader".to_string(), "0.15.11".to_string());
        multi_loader.insert("forge".to_string(), "47.2.0".to_string());
        assert!(matches!(
            ModpackManifest::try_from(base_index(multi_loader, Vec::new())),
            Err(MinecraftError::ModpackMultipleModLoaders)
        ));

        // Empty downloads list
        let empty_downloads_file = sample_file("mods/no-url.jar", None, Vec::new());
        assert!(matches!(
            ModpackManifest::try_from(base_index(valid_deps.clone(), vec![empty_downloads_file])),
            Err(MinecraftError::ModpackMissingDownloads { ref path }) if path == "mods/no-url.jar"
        ));

        // Blank URL inside downloads list
        let blank_url_file = sample_file("mods/blank-url.jar", None, vec!["  ".to_string()]);
        assert!(matches!(
            ModpackManifest::try_from(base_index(valid_deps.clone(), vec![blank_url_file])),
            Err(MinecraftError::ModpackMissingDownloads { ref path })
                if path == "mods/blank-url.jar"
        ));

        // Unsafe path traversal in file path
        let unsafe_file = sample_file(
            "../mods/a.jar",
            None,
            vec!["https://example.com/a.jar".to_string()],
        );
        assert!(matches!(
            ModpackManifest::try_from(base_index(valid_deps, vec![unsafe_file])),
            Err(MinecraftError::ModpackUnsafePath { ref path }) if path == "../mods/a.jar"
        ));
    }

    #[test]
    fn test_mrpack_index_new_normalization_sorting_and_dedup() {
        let loader_cases = [
            (None, None),
            (
                Some(ModpackLoader::Fabric(" 0.16.5 ".to_string())),
                Some(("fabric-loader", "0.16.5")),
            ),
            (
                Some(ModpackLoader::Quilt(" 0.26.3 ".to_string())),
                Some(("quilt-loader", "0.26.3")),
            ),
            (
                Some(ModpackLoader::Forge(" 47.3.0 ".to_string())),
                Some(("forge", "47.3.0")),
            ),
            (
                Some(ModpackLoader::NeoForge(" 21.1.80 ".to_string())),
                Some(("neoforge", "21.1.80")),
            ),
        ];

        for (loader, expected_dep) in loader_cases {
            let files = vec![
                sample_file(
                    "mods\\zebra.jar",
                    None,
                    vec!["  https://cdn.modrinth.com/zebra.jar  ".to_string()],
                ),
                sample_file(
                    "./mods/alpha.jar",
                    Some(MrpackFileEnv {
                        client: SideSupport::Optional,
                        server: SideSupport::Unsupported,
                    }),
                    vec!["https://cdn.modrinth.com/alpha.jar".to_string()],
                ),
                // Duplicate normalized path should be deduplicated after sorting.
                sample_file(
                    "mods/zebra.jar",
                    None,
                    vec!["https://cdn.modrinth.com/zebra-dup.jar".to_string()],
                ),
            ];

            let index = MrpackIndex::new(
                "  My Pack  ".to_string(),
                " 1.2.3 ".to_string(),
                Some("   ".to_string()),
                " 1.21.1 ",
                loader.as_ref(),
                files,
            )
            .expect("valid MrpackIndex::new should succeed");

            assert_eq!(index.format_version, MRPACK_FORMAT_VERSION);
            assert_eq!(index.game, MRPACK_GAME);
            assert_eq!(index.name, "My Pack");
            assert_eq!(index.version_id, "1.2.3");
            assert_eq!(index.summary, None);

            let mut expected_deps = BTreeMap::new();
            expected_deps.insert("minecraft".to_string(), "1.21.1".to_string());
            if let Some((key, ver)) = expected_dep {
                expected_deps.insert(key.to_string(), ver.to_string());
            }
            assert_eq!(index.dependencies, expected_deps);

            let paths: Vec<&str> = index.files.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(paths, vec!["mods/alpha.jar", "mods/zebra.jar"]);
            assert_eq!(
                index.files[1].downloads,
                vec!["https://cdn.modrinth.com/zebra.jar".to_string()]
            );

            // `summary: None` and `env: None` must be omitted from serialized JSON.
            let serialized = serde_json::to_value(&index).expect("serialize MrpackIndex");
            assert!(serialized.get("summary").is_none());
            assert!(serialized["files"][0].get("env").is_some());
            assert!(serialized["files"][1].get("env").is_none());
        }

        let with_summary = MrpackIndex::new(
            "Pack".to_string(),
            "1.0.0".to_string(),
            Some("  Nice pack  ".to_string()),
            "1.21.1",
            None,
            Vec::new(),
        )
        .expect("index with summary should succeed");
        assert_eq!(with_summary.summary.as_deref(), Some("Nice pack"));
        let serialized = serde_json::to_value(&with_summary).expect("serialize with summary");
        assert_eq!(serialized["summary"], "Nice pack");
    }

    #[test]
    fn test_mrpack_index_new_validation_errors() {
        // Empty / whitespace game version
        assert!(matches!(
            MrpackIndex::new(
                "Pack".to_string(),
                "1.0.0".to_string(),
                None,
                "   ",
                None,
                Vec::new(),
            ),
            Err(MinecraftError::ModpackEmptyDependencyVersion { ref dependency })
                if dependency == "minecraft"
        ));

        // Empty / whitespace loader versions for all 4 loaders
        for (loader, expected_key) in [
            (ModpackLoader::Fabric(" ".to_string()), "fabric-loader"),
            (ModpackLoader::Quilt(String::new()), "quilt-loader"),
            (ModpackLoader::Forge("\t".to_string()), "forge"),
            (ModpackLoader::NeoForge("  ".to_string()), "neoforge"),
        ] {
            assert!(matches!(
                MrpackIndex::new(
                    "Pack".to_string(),
                    "1.0.0".to_string(),
                    None,
                    "1.21.1",
                    Some(&loader),
                    Vec::new(),
                ),
                Err(MinecraftError::ModpackEmptyDependencyVersion { ref dependency })
                    if dependency == expected_key
            ));
        }

        // Unsafe file path
        let unsafe_file = sample_file(
            "../mods/evil.jar",
            None,
            vec!["https://example.com/evil.jar".to_string()],
        );
        assert!(matches!(
            MrpackIndex::new(
                "Pack".to_string(),
                "1.0.0".to_string(),
                None,
                "1.21.1",
                None,
                vec![unsafe_file],
            ),
            Err(MinecraftError::ModpackUnsafePath { ref path }) if path == "../mods/evil.jar"
        ));

        // Empty downloads list
        let empty_downloads = sample_file("mods/empty.jar", None, Vec::new());
        assert!(matches!(
            MrpackIndex::new(
                "Pack".to_string(),
                "1.0.0".to_string(),
                None,
                "1.21.1",
                None,
                vec![empty_downloads],
            ),
            Err(MinecraftError::ModpackMissingDownloads { ref path }) if path == "mods/empty.jar"
        ));

        // Whitespace-only URL inside downloads list
        let blank_download = sample_file(
            "mods/blank.jar",
            None,
            vec![
                "https://cdn.modrinth.com/ok.jar".to_string(),
                "   ".to_string(),
            ],
        );
        assert!(matches!(
            MrpackIndex::new(
                "Pack".to_string(),
                "1.0.0".to_string(),
                None,
                "1.21.1",
                None,
                vec![blank_download],
            ),
            Err(MinecraftError::ModpackMissingDownloads { ref path }) if path == "mods/blank.jar"
        ));
    }

    #[test]
    fn test_mrpack_index_write_to_zip_roundtrip_compression_and_progress() {
        use craftport_common::fs::TempDirGuard;
        use zip::ZipArchive;

        let temp =
            TempDirGuard::create_in_temp("mrpack_write_zip").expect("failed to create temp dir");
        let src_dir = temp.path().join("src");
        fs::create_dir_all(&src_dir).expect("create src dir");

        let config_src = src_dir.join("sodium.toml");
        let texture_src = src_dir.join("icon.PNG");
        let jar_src = src_dir.join("custom.JAR");
        let conflict_src = src_dir.join("indexed.jar");
        let dup_src = src_dir.join("dup.toml");

        fs::write(&config_src, b"quality = 'fancy'\n").expect("write config");
        fs::write(&texture_src, b"\x89PNG\r\n\x1a\nfake-png").expect("write png");
        fs::write(&jar_src, b"PK\x03\x04fake-jar").expect("write jar");
        fs::write(&conflict_src, b"should-be-skipped").expect("write conflict jar");
        fs::write(&dup_src, b"duplicate-entry").expect("write dup config");

        let index = MrpackIndex::new(
            "Exported Pack".to_string(),
            "2.0.0".to_string(),
            Some("Roundtrip summary".to_string()),
            "1.21.1",
            Some(&ModpackLoader::Fabric("0.16.5".to_string())),
            vec![sample_file(
                "mods/indexed.jar",
                None,
                vec!["https://cdn.modrinth.com/indexed.jar".to_string()],
            )],
        )
        .expect("build index");

        let overrides = vec![
            ("config/sodium.toml".to_string(), config_src),
            // Duplicate normalized path (backslash vs slash) should deduplicate.
            ("config\\sodium.toml".to_string(), dup_src),
            ("resourcepacks/icon.PNG".to_string(), texture_src),
            ("mods/custom.JAR".to_string(), jar_src),
            // Conflicts with indexed file and must be skipped.
            ("mods/indexed.jar".to_string(), conflict_src),
        ];

        // Nested output directory does not exist yet and must be created.
        let out_dir = temp.path().join("nested").join("output");
        let output_path = out_dir.join("pack.mrpack");

        let mut progress = Vec::new();
        index
            .write_to_zip(&output_path, &overrides, |done, total| {
                progress.push((done, total));
            })
            .expect("write_to_zip should succeed");

        // 1 index + 3 unique non-conflicting overrides = 4 total steps.
        assert_eq!(progress, vec![(1, 4), (2, 4), (3, 4), (4, 4)]);

        // Ensure no leftover .tmp files exist next to the output archive.
        let leftover_tmp: Vec<_> = fs::read_dir(&out_dir)
            .expect("read out_dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover_tmp.is_empty(), "leftover tmp: {leftover_tmp:?}");

        // Verify ZIP entries, ordering, and compression methods.
        {
            let file = File::open(&output_path).expect("open exported mrpack");
            let mut archive = ZipArchive::new(file).expect("open zip archive");
            let mut entries = Vec::new();
            for i in 0..archive.len() {
                let entry = archive.by_index(i).expect("read zip entry");
                entries.push((entry.name().to_string(), entry.compression()));
            }
            assert_eq!(
                entries,
                vec![
                    (MRPACK_INDEX_FILE.to_string(), CompressionMethod::Deflated),
                    (
                        "overrides/config/sodium.toml".to_string(),
                        CompressionMethod::Deflated
                    ),
                    (
                        "overrides/mods/custom.JAR".to_string(),
                        CompressionMethod::Stored
                    ),
                    (
                        "overrides/resourcepacks/icon.PNG".to_string(),
                        CompressionMethod::Stored
                    ),
                ]
            );
        }

        // Roundtrip parse + extract_overrides via ModpackManifest.
        let manifest = ModpackManifest::parse_from_zip(&output_path)
            .expect("parse_from_zip should parse exported mrpack");
        assert_eq!(manifest.name, "Exported Pack");
        assert_eq!(manifest.version, "2.0.0");
        assert_eq!(manifest.summary.as_deref(), Some("Roundtrip summary"));
        assert_eq!(manifest.game_version, "1.21.1");
        assert_eq!(
            manifest.loader,
            Some(ModpackLoader::Fabric("0.16.5".to_string()))
        );
        assert_eq!(manifest.files.len(), 1);

        let extract_dir = temp.path().join("extracted");
        fs::create_dir_all(&extract_dir).expect("create extract dir");
        manifest
            .extract_overrides(&output_path, &extract_dir)
            .expect("extract_overrides should succeed");
        assert_eq!(
            fs::read(extract_dir.join("config/sodium.toml")).expect("read extracted toml"),
            b"quality = 'fancy'\n"
        );
        assert_eq!(
            fs::read(extract_dir.join("mods/custom.JAR")).expect("read extracted jar"),
            b"PK\x03\x04fake-jar"
        );
        assert_eq!(
            fs::read(extract_dir.join("resourcepacks/icon.PNG")).expect("read extracted png"),
            b"\x89PNG\r\n\x1a\nfake-png"
        );
        assert!(!extract_dir.join("mods/indexed.jar").exists());

        // Overwriting an existing archive replaces it atomically.
        let updated_index = MrpackIndex::new(
            "Updated Pack".to_string(),
            "2.1.0".to_string(),
            None,
            "1.21.4",
            None,
            Vec::new(),
        )
        .expect("build updated index");
        updated_index
            .write_to_zip(&output_path, &[], |_, _| {})
            .expect("overwrite write_to_zip should succeed");
        let reparsed =
            ModpackManifest::parse_from_zip(&output_path).expect("parse_from_zip after overwrite");
        assert_eq!(reparsed.name, "Updated Pack");
        assert_eq!(reparsed.version, "2.1.0");
        assert_eq!(reparsed.game_version, "1.21.4");
    }

    #[test]
    fn test_mrpack_index_write_to_zip_errors_no_side_effects() {
        use craftport_common::fs::TempDirGuard;

        let temp =
            TempDirGuard::create_in_temp("mrpack_write_errors").expect("failed to create temp dir");

        let valid_index = MrpackIndex::new(
            "Pack".to_string(),
            "1.0.0".to_string(),
            None,
            "1.21.1",
            None,
            Vec::new(),
        )
        .expect("build valid index");

        // Unsafe override path must fail BEFORE creating a non-existent output parent directory.
        let uncreated_dir = temp.path().join("should_not_exist");
        let output_path = uncreated_dir.join("pack.mrpack");
        let dummy_src = temp.path().join("dummy.txt");
        fs::write(&dummy_src, b"data").expect("write dummy");

        let err = valid_index
            .write_to_zip(
                &output_path,
                &[("../escape.txt".to_string(), dummy_src)],
                |_, _| {},
            )
            .expect_err("unsafe override path should fail");
        assert!(matches!(
            err,
            MinecraftError::ModpackUnsafePath { ref path } if path == "../escape.txt"
        ));
        assert!(!uncreated_dir.exists());

        // Unsafe indexed path inside self.files must also fail without creating output dir.
        let mut bad_index = valid_index.clone();
        bad_index.files.push(sample_file(
            "../mods/bad.jar",
            None,
            vec!["https://example.com/bad.jar".to_string()],
        ));
        let err = bad_index
            .write_to_zip(&output_path, &[], |_, _| {})
            .expect_err("unsafe indexed path should fail");
        assert!(matches!(
            err,
            MinecraftError::ModpackUnsafePath { ref path } if path == "../mods/bad.jar"
        ));
        assert!(!uncreated_dir.exists());

        // Missing override source file must return Io error and clean up temporary file.
        let out_dir = temp.path().join("missing_src_out");
        let missing_out = out_dir.join("pack.mrpack");
        let missing_src = temp.path().join("does_not_exist.toml");
        let err = valid_index
            .write_to_zip(
                &missing_out,
                &[("config/missing.toml".to_string(), missing_src.clone())],
                |_, _| {},
            )
            .expect_err("missing override source should fail");
        assert!(matches!(
            err,
            MinecraftError::Io { ref path, .. } if path == &missing_src
        ));
        assert!(!missing_out.exists());
        let leftover_tmp: Vec<_> = fs::read_dir(&out_dir)
            .expect("read out_dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover_tmp.is_empty(), "leftover tmp: {leftover_tmp:?}");
    }
}
