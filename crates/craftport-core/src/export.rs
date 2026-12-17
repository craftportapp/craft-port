// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use craftport_common::fs::is_safe_filename;
use craftport_minecraft::MinecraftError;
use craftport_minecraft::ModpackLoader;
use craftport_minecraft::modpack::normalize_relative_path;
use craftport_minecraft::modrinth::FileHashes;
use craftport_minecraft::modrinth::MODRINTH_API_BASE_URL;
use craftport_minecraft::mrpack::MrpackFile;
use tracing::warn;
use walkdir::WalkDir;

use crate::CoreError;
use crate::Instance;
use crate::ModLoader;
use crate::Result;

const HARD_EXCLUDED_FILES: &[&str] = &[
    "craftport.toml",
    "loader.json",
    ".abnormal",
    crate::instance::INSTALL_MARK,
    crate::manual::MANUAL_DOWNLOADS_FILE,
];

/// Check the whitelist by default instead of the blacklist to avoid including junk files.
/// Assume users of this feature aren't beginners, as novices generally won't use it anyway.
const DEFAULT_SELECTED_DIRS: &[&str] = &[
    "mods",
    "config",
    "defaultconfigs",
    "resourcepacks",
    "shaderpacks",
    "kubejs",
    "scripts",
];

const NATIVES_DIR_PREFIX: &str = "natives-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub default_selected: bool,
}

fn is_hard_excluded_dir(name: &str) -> bool {
    name.starts_with(NATIVES_DIR_PREFIX)
}

fn is_hard_excluded_file(name: &str, client_jar: &str, version_json: &str) -> bool {
    HARD_EXCLUDED_FILES.contains(&name) || name == client_jar || name == version_json
}

pub fn scan_instance_files(instance: &Instance) -> Result<Vec<ExportEntry>> {
    let root = instance.game_dir();
    if !root.exists() {
        return Ok(Vec::new());
    }

    let client_jar = format!("{}.jar", instance.id());
    let version_json = format!("{}.json", instance.id());

    let mut entries = Vec::new();

    for entry in fs::read_dir(root).map_err(|source| CoreError::Io {
        path: root.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        let path = entry.path();

        // `DirEntry::file_type` does not follow symlinks.
        let file_type = entry.file_type().map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            warn!("Skipping non-UTF-8 entry: {}", path.display());
            continue;
        };

        if file_type.is_dir() {
            if is_hard_excluded_dir(&name) {
                // No need for natives dir
                continue;
            }
            let default_selected = DEFAULT_SELECTED_DIRS.contains(&name.as_str());
            entries.push(ExportEntry {
                name,
                is_dir: true,
                size: None,
                default_selected,
            });
        } else if file_type.is_file() {
            if is_hard_excluded_file(&name, &client_jar, &version_json) {
                continue;
            }
            let size = entry
                .metadata()
                .map_err(|source| CoreError::Io { path, source })?
                .len();

            entries.push(ExportEntry {
                name,
                is_dir: false,
                size: Some(size),
                default_selected: false, // Generally, files in the instance root directory don't need to be checked by default.
            });
        }
    }

    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectedFiles {
    pub mods: Vec<(String, PathBuf)>,
    pub overrides: Vec<(String, PathBuf)>,
}

pub fn collect_export_files(instance: &Instance, selected: &[String]) -> Result<CollectedFiles> {
    let root = instance.game_dir();
    let client_jar = format!("{}.jar", instance.id());
    let version_json = format!("{}.json", instance.id());

    let mut seen = HashSet::with_capacity(selected.len());
    let mut mods = Vec::new();
    let mut overrides = Vec::new();

    for name in selected {
        if !seen.insert(name.as_str()) {
            continue;
        }
        if !is_safe_filename(name) {
            return Err(CoreError::InvalidFileName { name: name.clone() });
        }

        let abs = root.join(name);
        let meta = match fs::symlink_metadata(&abs) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(source) => return Err(CoreError::Io { path: abs, source }),
        };
        if meta.file_type().is_symlink() {
            continue;
        }

        if meta.is_file() {
            if is_hard_excluded_file(name, &client_jar, &version_json) {
                continue;
            }
            let rel_path = normalize_relative_path(name)?;
            overrides.push((rel_path, abs));
            continue;
        }
        if !meta.is_dir() || is_hard_excluded_dir(name) {
            continue;
        }

        let is_mods_dir = name == "mods";
        let walker = WalkDir::new(&abs)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.path_is_symlink());

        for item in walker {
            let entry = match item {
                Ok(entry) => entry,
                Err(err) => {
                    let path = err.path().unwrap_or(&abs).to_path_buf();
                    if let Some(source) = err.into_io_error() {
                        return Err(CoreError::Io { path, source });
                    }
                    continue;
                }
            };

            if !entry.file_type().is_file() {
                continue;
            }

            let Ok(rel) = entry.path().strip_prefix(root) else {
                continue;
            };

            let Some(raw_rel) = rel.to_str() else {
                warn!("Skipping non-UTF-8 path: {}", entry.path().display());
                continue;
            };

            if is_mods_dir {
                let lower_name = entry.file_name().to_str().map(str::to_ascii_lowercase);
                if lower_name
                    .as_deref()
                    .is_some_and(|n| n.ends_with(".jar.disabled"))
                {
                    continue;
                }
                let rel_path = normalize_relative_path(raw_rel)?;
                // Only collect non-disabled mods in the mods folder layer
                if entry.depth() == 1 && lower_name.as_deref().is_some_and(|n| n.ends_with(".jar"))
                {
                    mods.push((rel_path, entry.into_path()));
                } else {
                    // All other content will be put into overrides
                    overrides.push((rel_path, entry.into_path()));
                }
            } else {
                let rel_path = normalize_relative_path(raw_rel)?;
                overrides.push((rel_path, entry.into_path()));
            }
        }
    }

    mods.sort_by(|(a, _), (b, _)| a.cmp(b));
    overrides.sort_by(|(a, _), (b, _)| a.cmp(b));

    Ok(CollectedFiles { mods, overrides })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedMods {
    pub indexed: Vec<MrpackFile>,
    pub fallback_overrides: Vec<(String, PathBuf)>,
}

struct HashedMod {
    rel_path: String,
    abs_path: PathBuf,
    sha1: String,
    size: u64,
}

async fn resolve_export_mods_with_base_url(
    client: &reqwest::Client,
    mods: Vec<(String, PathBuf)>,
    base_url: &str,
) -> Result<ResolvedMods> {
    if mods.is_empty() {
        return Ok(ResolvedMods::default());
    }

    let hashed = tokio::task::spawn_blocking(move || -> Result<Vec<HashedMod>> {
        let mut out = Vec::with_capacity(mods.len());
        for (rel_path, abs_path) in mods {
            let size = fs::metadata(&abs_path)
                .map_err(|source| CoreError::Io {
                    path: abs_path.clone(),
                    source,
                })?
                .len();
            let sha1 =
                craftport_common::hash::sha1_file(&abs_path).map_err(|source| CoreError::Io {
                    path: abs_path.clone(),
                    source,
                })?;

            out.push(HashedMod {
                rel_path,
                abs_path,
                sha1,
                size,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|err| CoreError::Io {
        path: PathBuf::new(),
        source: std::io::Error::other(err),
    })??;

    let hashes: Vec<String> = hashed.iter().map(|item| item.sha1.clone()).collect();
    let versions = craftport_minecraft::modrinth::fetch_versions_by_sha1_with_base_url(
        client, &hashes, base_url,
    )
    .await?;

    let mut indexed = Vec::new();
    let mut fallback_overrides = Vec::new();

    for item in hashed {
        // Must match strictly
        let matched = versions.get(&item.sha1).and_then(|version| {
            version.files.iter().find(|file| {
                file.hashes
                    .sha1
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&item.sha1))
            })
        });

        if let Some(file) = matched
            && file.size == item.size
            && !file.url.trim().is_empty()
            && let Some(sha512) = file
                .hashes
                .sha512
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            // Only put the mods that strictly match successfully
            indexed.push(MrpackFile {
                path: item.rel_path,
                hashes: FileHashes {
                    sha1: Some(item.sha1),
                    sha512: Some(sha512.to_string()),
                },
                env: None,
                downloads: vec![file.url.trim().to_string()],
                file_size: item.size,
            });
        } else {
            fallback_overrides.push((item.rel_path, item.abs_path));
        }
    }

    Ok(ResolvedMods {
        indexed,
        fallback_overrides,
    })
}

pub async fn resolve_export_mods(
    client: &reqwest::Client,
    mods: Vec<(String, PathBuf)>,
) -> Result<ResolvedMods> {
    resolve_export_mods_with_base_url(client, mods, MODRINTH_API_BASE_URL).await
}

pub fn modpack_loader(instance: &Instance) -> Result<Option<ModpackLoader>> {
    let key = match instance.config.mod_loader {
        ModLoader::Vanilla => return Ok(None),
        ModLoader::Fabric => "fabric-loader",
        ModLoader::Quilt => "quilt-loader",
        ModLoader::Forge => "forge",
        ModLoader::NeoForge => "neoforge",
    };

    let version = instance
        .config
        .mod_loader_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| MinecraftError::ModpackEmptyDependencyVersion {
            dependency: key.to_string(),
        })?
        .to_string();

    let loader = match instance.config.mod_loader {
        ModLoader::Vanilla => return Ok(None),
        ModLoader::Fabric => ModpackLoader::Fabric(version),
        ModLoader::Quilt => ModpackLoader::Quilt(version),
        ModLoader::Forge => ModpackLoader::Forge(version),
        ModLoader::NeoForge => ModpackLoader::NeoForge(version),
    };

    Ok(Some(loader))
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::fs::TempDirGuard;
    use craftport_common::hash::sha1_hex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    fn create_test_instance(base_dir: &std::path::Path, id: &str) -> Instance {
        Instance::new(id, "Test Pack", "1.21.1", base_dir).expect("should create test instance")
    }

    async fn read_http_post(stream: &mut TcpStream) -> (String, Vec<u8>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut chunk).await.expect("read request chunk");
            assert!(n > 0, "unexpected EOF while reading HTTP headers");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };

        let headers_str = String::from_utf8_lossy(&buf[..header_end]);
        let req_line = headers_str.lines().next().unwrap_or_default().to_string();
        let content_length: usize = headers_str
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);

        while buf.len() < header_end + content_length {
            let n = stream.read(&mut chunk).await.expect("read request body");
            assert!(n > 0, "unexpected EOF while reading HTTP body");
            buf.extend_from_slice(&chunk[..n]);
        }

        let body = buf[header_end..header_end + content_length].to_vec();
        (req_line, body)
    }

    #[test]
    fn test_scan_instance_files_filtering_defaults_and_sorting() {
        let temp = TempDirGuard::create_in_temp("export_scan").expect("create temp dir");
        let instance = create_test_instance(temp.path(), "inst-1");

        // Non-existent game_dir returns an empty list rather than an error.
        assert!(
            scan_instance_files(&instance)
                .expect("scan missing dir should succeed")
                .is_empty()
        );

        let root = instance.game_dir();
        fs::create_dir_all(root).expect("create game_dir");

        // Hard-excluded files and natives-* directory must not appear.
        for file in [
            "craftport.toml",
            "loader.json",
            ".abnormal",
            crate::instance::INSTALL_MARK,
            crate::manual::MANUAL_DOWNLOADS_FILE,
            "inst-1.jar",
            "inst-1.json",
        ] {
            fs::write(root.join(file), b"excluded").expect("write excluded file");
        }
        fs::create_dir_all(root.join("natives-linux-x86_64-gnu")).expect("create natives dir");

        // Regular file with `natives-` prefix is NOT a natives dir, so it stays visible (unselected).
        fs::write(root.join("natives-notes.txt"), b"hello").expect("write natives-notes.txt");

        // Whitelisted dirs (default_selected == true)
        for dir in [
            "mods",
            "config",
            "defaultconfigs",
            "resourcepacks",
            "shaderpacks",
            "kubejs",
            "scripts",
        ] {
            fs::create_dir_all(root.join(dir)).expect("create whitelist dir");
        }

        // Non-whitelisted dirs (default_selected == false)
        for dir in ["saves", "logs", "backups"] {
            fs::create_dir_all(root.join(dir)).expect("create non-whitelist dir");
        }

        // Root-level regular files (default_selected == false)
        fs::write(root.join("options.txt"), b"fov:90\n").expect("write options.txt");
        fs::write(root.join("debugprofile.json"), b"{}").expect("write debugprofile.json");

        // Symlinks (file and directory) must be skipped.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("options.txt"), root.join("link-file.txt"))
                .expect("create file symlink");
            std::os::unix::fs::symlink(root.join("config"), root.join("link-dir"))
                .expect("create dir symlink");
        }

        let entries = scan_instance_files(&instance).expect("scan_instance_files should succeed");
        assert_eq!(
            entries,
            vec![
                ExportEntry {
                    name: "backups".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: false,
                },
                ExportEntry {
                    name: "config".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "defaultconfigs".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "kubejs".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "logs".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: false,
                },
                ExportEntry {
                    name: "mods".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "resourcepacks".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "saves".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: false,
                },
                ExportEntry {
                    name: "scripts".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "shaderpacks".to_string(),
                    is_dir: true,
                    size: None,
                    default_selected: true,
                },
                ExportEntry {
                    name: "debugprofile.json".to_string(),
                    is_dir: false,
                    size: Some(2),
                    default_selected: false,
                },
                ExportEntry {
                    name: "natives-notes.txt".to_string(),
                    is_dir: false,
                    size: Some(5),
                    default_selected: false,
                },
                ExportEntry {
                    name: "options.txt".to_string(),
                    is_dir: false,
                    size: Some(7),
                    default_selected: false,
                },
            ]
        );

        // A directory sharing a hard-excluded filename (e.g. `loader.json/`) is not excluded as a file.
        let dir_case_inst = create_test_instance(temp.path(), "inst-2");
        fs::create_dir_all(dir_case_inst.game_dir().join("loader.json"))
            .expect("create loader.json dir");
        let dir_entries = scan_instance_files(&dir_case_inst).expect("scan inst-2 should succeed");
        assert_eq!(
            dir_entries,
            vec![ExportEntry {
                name: "loader.json".to_string(),
                is_dir: true,
                size: None,
                default_selected: false,
            }]
        );
    }

    #[test]
    fn test_collect_export_files_routing_filtering_and_errors() {
        let temp = TempDirGuard::create_in_temp("export_collect").expect("create temp dir");
        let instance = create_test_instance(temp.path(), "inst-1");
        let root = instance.game_dir();

        fs::create_dir_all(root.join("mods/sub")).expect("create mods/sub");
        fs::create_dir_all(root.join("config/nested")).expect("create config/nested");
        fs::create_dir_all(root.join("natives-linux-x86_64-gnu")).expect("create natives dir");

        // Hard-excluded entries
        fs::write(root.join("craftport.toml"), b"cfg").expect("write craftport.toml");
        fs::write(root.join("inst-1.jar"), b"client").expect("write client jar");
        fs::write(root.join("inst-1.json"), b"{}").expect("write version json");
        fs::write(root.join("natives-linux-x86_64-gnu/lib.so"), b"so").expect("write native lib");

        // Regular root files (including a file prefixed with `natives-`, matching scan rules)
        fs::write(root.join("options.txt"), b"fov:90").expect("write options.txt");
        fs::write(root.join("natives-notes.txt"), b"notes").expect("write natives-notes.txt");

        // Mods folder contents
        fs::write(root.join("mods/sodium.jar"), b"sodium").expect("write sodium.jar");
        fs::write(root.join("mods/IRIS.JAR"), b"iris").expect("write IRIS.JAR");
        fs::write(root.join("mods/off.jar.disabled"), b"disabled").expect("write disabled mod");
        fs::write(root.join("mods/OFF2.JAR.DISABLED"), b"disabled2")
            .expect("write upper disabled mod");
        fs::write(root.join("mods/sub/nested-off.jar.disabled"), b"disabled3")
            .expect("write nested disabled mod");
        fs::write(root.join("mods/readme.txt"), b"readme").expect("write mods readme");
        fs::write(root.join("mods/sub/nested.jar"), b"nested").expect("write nested jar");

        // Config folder contents
        fs::write(root.join("config/z.toml"), b"z").expect("write z.toml");
        fs::write(root.join("config/nested/a.json"), b"a").expect("write a.json");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("options.txt"), root.join("top-link.txt"))
                .expect("create top-level symlink");
            std::os::unix::fs::symlink(root.join("options.txt"), root.join("config/link.txt"))
                .expect("create nested symlink");
            std::os::unix::fs::symlink(root.join("mods/sodium.jar"), root.join("mods/linked.jar"))
                .expect("create mod symlink");
        }

        // Unsafe filenames must fail with CoreError::InvalidFileName.
        for bad_name in ["../escape", "a/b", "", "."] {
            let err = collect_export_files(&instance, &[bad_name.to_string()])
                .expect_err("unsafe filename should fail");
            assert!(
                matches!(err, CoreError::InvalidFileName { ref name } if name == bad_name),
                "unexpected error for '{bad_name}': {err:?}"
            );
        }

        let selected = vec![
            "mods".to_string(),
            "mods".to_string(), // duplicate selection
            "config".to_string(),
            "options.txt".to_string(),
            "natives-notes.txt".to_string(),
            "missing-entry".to_string(),
            "craftport.toml".to_string(),
            "inst-1.jar".to_string(),
            "inst-1.json".to_string(),
            "natives-linux-x86_64-gnu".to_string(),
            "top-link.txt".to_string(),
        ];

        let collected =
            collect_export_files(&instance, &selected).expect("collect_export_files should pass");

        assert_eq!(
            collected.mods,
            vec![
                ("mods/IRIS.JAR".to_string(), root.join("mods/IRIS.JAR")),
                ("mods/sodium.jar".to_string(), root.join("mods/sodium.jar")),
            ]
        );
        assert_eq!(
            collected.overrides,
            vec![
                (
                    "config/nested/a.json".to_string(),
                    root.join("config/nested/a.json")
                ),
                ("config/z.toml".to_string(), root.join("config/z.toml")),
                ("mods/readme.txt".to_string(), root.join("mods/readme.txt")),
                (
                    "mods/sub/nested.jar".to_string(),
                    root.join("mods/sub/nested.jar")
                ),
                (
                    "natives-notes.txt".to_string(),
                    root.join("natives-notes.txt")
                ),
                ("options.txt".to_string(), root.join("options.txt")),
            ]
        );
    }

    #[tokio::test]
    async fn test_resolve_export_mods_with_base_url_matching_fallback_and_errors() {
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build test reqwest client");

        // Empty input short-circuits without performing any HTTP request.
        let empty = resolve_export_mods_with_base_url(&client, Vec::new(), "http://127.0.0.1:1")
            .await
            .expect("empty mods should succeed");
        assert_eq!(empty, ResolvedMods::default());

        let temp = TempDirGuard::create_in_temp("export_resolve").expect("create temp dir");
        let mods_dir = temp.path().join("mods");
        fs::create_dir_all(&mods_dir).expect("create mods dir");

        let ok_bytes = b"matched-mod-payload";
        let bad_size_bytes = b"bad-size-mod";
        let no_url_bytes = b"no-url-mod";
        let no_sha512_bytes = b"no-sha512-mod";
        let wrong_file_sha_bytes = b"wrong-file-sha-mod";
        let local_only_bytes = b"local-only-mod";

        let ok_path = mods_dir.join("ok.jar");
        let ok_copy_path = mods_dir.join("ok-copy.jar");
        let bad_size_path = mods_dir.join("bad-size.jar");
        let no_url_path = mods_dir.join("no-url.jar");
        let no_sha512_path = mods_dir.join("no-sha512.jar");
        let wrong_file_sha_path = mods_dir.join("wrong-file-sha.jar");
        let local_only_path = mods_dir.join("local-only.jar");

        fs::write(&ok_path, ok_bytes).expect("write ok.jar");
        fs::write(&ok_copy_path, ok_bytes).expect("write ok-copy.jar");
        fs::write(&bad_size_path, bad_size_bytes).expect("write bad-size.jar");
        fs::write(&no_url_path, no_url_bytes).expect("write no-url.jar");
        fs::write(&no_sha512_path, no_sha512_bytes).expect("write no-sha512.jar");
        fs::write(&wrong_file_sha_path, wrong_file_sha_bytes).expect("write wrong-file-sha.jar");
        fs::write(&local_only_path, local_only_bytes).expect("write local-only.jar");

        let ok_sha1 = sha1_hex(ok_bytes);
        let bad_size_sha1 = sha1_hex(bad_size_bytes);
        let no_url_sha1 = sha1_hex(no_url_bytes);
        let no_sha512_sha1 = sha1_hex(no_sha512_bytes);
        let wrong_file_sha1 = sha1_hex(wrong_file_sha_bytes);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");

        let resp_body = serde_json::json!({
            ok_sha1.clone(): {
                "id": "v-ok",
                "project_id": "p-ok",
                "name": "OK Mod",
                "version_number": "1.0.0",
                "date_published": "2026-01-01T00:00:00Z",
                "downloads": 100,
                "files": [
                    {
                        "hashes": {
                            "sha1": "0000000000000000000000000000000000000000",
                            "sha512": "other"
                        },
                        "url": "https://cdn.modrinth.com/wrong.jar",
                        "filename": "wrong.jar",
                        "primary": false,
                        "size": 1
                    },
                    {
                        "hashes": {
                            "sha1": ok_sha1.to_ascii_uppercase(),
                            "sha512": "  deadbeef512  "
                        },
                        "url": "  https://cdn.modrinth.com/ok.jar  ",
                        "filename": "ok.jar",
                        "primary": true,
                        "size": ok_bytes.len() as u64
                    }
                ]
            },
            bad_size_sha1.clone(): {
                "id": "v-size",
                "project_id": "p-size",
                "name": "Bad Size",
                "version_number": "1.0.0",
                "date_published": "2026-01-01T00:00:00Z",
                "downloads": 10,
                "files": [{
                    "hashes": { "sha1": bad_size_sha1, "sha512": "aaa512" },
                    "url": "https://cdn.modrinth.com/bad-size.jar",
                    "filename": "bad-size.jar",
                    "primary": true,
                    "size": (bad_size_bytes.len() as u64) + 1
                }]
            },
            no_url_sha1.clone(): {
                "id": "v-url",
                "project_id": "p-url",
                "name": "No URL",
                "version_number": "1.0.0",
                "date_published": "2026-01-01T00:00:00Z",
                "downloads": 10,
                "files": [{
                    "hashes": { "sha1": no_url_sha1, "sha512": "bbb512" },
                    "url": "   ",
                    "filename": "no-url.jar",
                    "primary": true,
                    "size": no_url_bytes.len() as u64
                }]
            },
            no_sha512_sha1.clone(): {
                "id": "v-512",
                "project_id": "p-512",
                "name": "No SHA512",
                "version_number": "1.0.0",
                "date_published": "2026-01-01T00:00:00Z",
                "downloads": 10,
                "files": [{
                    "hashes": { "sha1": no_sha512_sha1, "sha512": "  " },
                    "url": "https://cdn.modrinth.com/no-sha512.jar",
                    "filename": "no-sha512.jar",
                    "primary": true,
                    "size": no_sha512_bytes.len() as u64
                }]
            },
            wrong_file_sha1: {
                "id": "v-mismatch",
                "project_id": "p-mismatch",
                "name": "Mismatch",
                "version_number": "1.0.0",
                "date_published": "2026-01-01T00:00:00Z",
                "downloads": 10,
                "files": [{
                    "hashes": {
                        "sha1": "ffffffffffffffffffffffffffffffffffffffff",
                        "sha512": "ccc512"
                    },
                    "url": "https://cdn.modrinth.com/mismatch.jar",
                    "filename": "mismatch.jar",
                    "primary": true,
                    "size": wrong_file_sha_bytes.len() as u64
                }]
            }
        })
        .to_string();

        let server = tokio::spawn(async move {
            // First request: 200 OK with mixed strict-match and fallback entries.
            let (mut stream, _) = listener.accept().await.expect("accept first conn");
            let (req_line, body) = read_http_post(&mut stream).await;
            let parsed: serde_json::Value =
                serde_json::from_slice(&body).expect("parse request json");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 200 response");

            // Second request: 500 error propagation check.
            let (mut err_stream, _) = listener.accept().await.expect("accept second conn");
            let _ = read_http_post(&mut err_stream).await;
            let err_resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            err_stream
                .write_all(err_resp.as_bytes())
                .await
                .expect("write 500 response");

            (req_line, parsed)
        });

        let base_url = format!("http://{addr}/v2");
        let mods_input = vec![
            ("mods/ok.jar".to_string(), ok_path.clone()),
            ("mods/ok-copy.jar".to_string(), ok_copy_path),
            ("mods/bad-size.jar".to_string(), bad_size_path.clone()),
            ("mods/no-url.jar".to_string(), no_url_path.clone()),
            ("mods/no-sha512.jar".to_string(), no_sha512_path.clone()),
            (
                "mods/wrong-file-sha.jar".to_string(),
                wrong_file_sha_path.clone(),
            ),
            ("mods/local-only.jar".to_string(), local_only_path.clone()),
        ];

        let resolved = resolve_export_mods_with_base_url(&client, mods_input, &base_url)
            .await
            .expect("resolve_export_mods_with_base_url should succeed");

        assert_eq!(
            resolved.indexed,
            vec![
                MrpackFile {
                    path: "mods/ok.jar".to_string(),
                    hashes: FileHashes {
                        sha1: Some(ok_sha1.clone()),
                        sha512: Some("deadbeef512".to_string()),
                    },
                    env: None,
                    downloads: vec!["https://cdn.modrinth.com/ok.jar".to_string()],
                    file_size: ok_bytes.len() as u64,
                },
                MrpackFile {
                    path: "mods/ok-copy.jar".to_string(),
                    hashes: FileHashes {
                        sha1: Some(ok_sha1),
                        sha512: Some("deadbeef512".to_string()),
                    },
                    env: None,
                    downloads: vec!["https://cdn.modrinth.com/ok.jar".to_string()],
                    file_size: ok_bytes.len() as u64,
                },
            ]
        );
        assert_eq!(
            resolved.fallback_overrides,
            vec![
                ("mods/bad-size.jar".to_string(), bad_size_path),
                ("mods/no-url.jar".to_string(), no_url_path),
                ("mods/no-sha512.jar".to_string(), no_sha512_path),
                ("mods/wrong-file-sha.jar".to_string(), wrong_file_sha_path),
                ("mods/local-only.jar".to_string(), local_only_path),
            ]
        );

        // HTTP 500 error propagates as CoreError::Minecraft(MinecraftError::Http(_)).
        let http_err = resolve_export_mods_with_base_url(
            &client,
            vec![("mods/ok.jar".to_string(), ok_path)],
            &base_url,
        )
        .await
        .expect_err("HTTP 500 should return an error");
        assert!(matches!(
            http_err,
            CoreError::Minecraft(MinecraftError::Http(_))
        ));

        let (req_line, parsed) = server.await.expect("join mock server");
        assert_eq!(req_line, "POST /v2/version_files HTTP/1.1");
        assert_eq!(parsed["algorithm"], "sha1");

        // Missing local mod file fails with CoreError::Io before hitting the network.
        let missing_path = mods_dir.join("missing.jar");
        let io_err = resolve_export_mods_with_base_url(
            &client,
            vec![("mods/missing.jar".to_string(), missing_path.clone())],
            "http://127.0.0.1:1",
        )
        .await
        .expect_err("missing mod file should fail with Io error");
        assert!(matches!(io_err, CoreError::Io { ref path, .. } if path == &missing_path));
    }

    #[test]
    fn test_modpack_loader_all_variants_and_missing_version() {
        let temp = TempDirGuard::create_in_temp("export_loader").expect("create temp dir");
        let mut instance = create_test_instance(temp.path(), "loader-test");

        // Vanilla returns Ok(None) regardless of mod_loader_version.
        instance.config.mod_loader = ModLoader::Vanilla;
        instance.config.mod_loader_version = None;
        assert_eq!(modpack_loader(&instance).expect("vanilla none"), None);
        instance.config.mod_loader_version = Some("ignored".to_string());
        assert_eq!(modpack_loader(&instance).expect("vanilla some"), None);

        // All 4 mod loaders map and trim versions properly.
        let cases = [
            (
                ModLoader::Fabric,
                "fabric-loader",
                ModpackLoader::Fabric("0.16.5".to_string()),
            ),
            (
                ModLoader::Quilt,
                "quilt-loader",
                ModpackLoader::Quilt("0.16.5".to_string()),
            ),
            (
                ModLoader::Forge,
                "forge",
                ModpackLoader::Forge("0.16.5".to_string()),
            ),
            (
                ModLoader::NeoForge,
                "neoforge",
                ModpackLoader::NeoForge("0.16.5".to_string()),
            ),
        ];

        for (loader, expected_key, expected_modpack_loader) in cases {
            instance.config.mod_loader = loader;
            instance.config.mod_loader_version = Some("  0.16.5  ".to_string());
            assert_eq!(
                modpack_loader(&instance).expect("valid loader version"),
                Some(expected_modpack_loader)
            );

            for bad_ver in [None, Some(String::new()), Some("   ".to_string())] {
                instance.config.mod_loader_version = bad_ver;
                let err = modpack_loader(&instance).expect_err("missing loader version must fail");
                assert!(
                    matches!(
                        err,
                        CoreError::Minecraft(MinecraftError::ModpackEmptyDependencyVersion {
                            ref dependency
                        }) if dependency == expected_key
                    ),
                    "unexpected error for {expected_key}: {err:?}"
                );
            }
        }
    }
}
