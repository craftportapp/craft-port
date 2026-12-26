// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod asset_config;
pub mod configure;
pub mod loader_select;
pub mod manual;
pub mod modpack_config;
pub mod version_select;

use std::{collections::HashMap, num::NonZeroUsize, path::PathBuf, sync::Arc, time::Duration};

use anyhow::bail;
use craftport_common::cache::memory::MemoryCache;
use craftport_core::{
    CoreError, Instance, InstanceConfig, LauncherConfig, ModLoader, manager::InstanceManager,
};
use craftport_i18n::LocalizedResultExt;
use craftport_minecraft::{
    AssetItemData, AssetVersion, DownloadSource, ModpackManifest, ProjectHost, ProjectType,
    VersionEntry, curseforge, modrinth,
};

use parking_lot::Mutex;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, SharedState,
};
use tracing::{error, info};

use crate::{
    i18n::LocalizeError,
    install::ModpackInstallSource,
    pages::installer::{
        asset_config::{
            AssetConfigInit, AssetConfigInput, AssetConfigOutput, AssetConfigPage, InstallTarget,
            ResolvedDep,
        },
        configure::{ConfigureInit, ConfigureInput, ConfigureOutput, ConfigurePage},
        loader_select::{
            LoaderSelectInit, LoaderSelectInput, LoaderSelectOutput, LoaderSelectPage,
        },
        manual::{ManualInit, ManualInput, ManualOutput, ManualPage},
        modpack_config::{ModpackInit, ModpackInput, ModpackOutput, ModpackPage, ModpackSource},
        version_select::{
            VersionSelectInit, VersionSelectInput, VersionSelectOutput, VersionSelectPage,
        },
    },
    t,
};

const ASSET_VERSIONS_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const ASSET_DETAILS_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const ASSET_VERSIONS_CACHE_CAPACITY: usize = 32;
const ASSET_DETAILS_CACHE_CAPACITY: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AssetCacheKey {
    download_source: DownloadSource,
    host: ProjectHost,
    project_id: String,
}

impl AssetCacheKey {
    fn new(
        download_source: DownloadSource,
        host: ProjectHost,
        project_id: impl Into<String>,
    ) -> Self {
        let download_source = match host {
            ProjectHost::Modrinth => download_source,
            // CurseForge is unaffected by mirror download sources, preventing duplicate caching of the same data across different mirrors.
            ProjectHost::CurseForge => DownloadSource::Official,
        };
        Self {
            download_source,
            host,
            project_id: project_id.into(),
        }
    }
}

#[derive(Debug)]
pub struct AssetCache {
    versions: MemoryCache<AssetCacheKey, Vec<AssetVersion>>,
    details: MemoryCache<AssetCacheKey, AssetItemData>,
}

impl AssetCache {
    pub fn new() -> Self {
        Self {
            versions: MemoryCache::new(
                NonZeroUsize::new(ASSET_VERSIONS_CACHE_CAPACITY).unwrap_or(NonZeroUsize::MIN),
            ),
            details: MemoryCache::new(
                NonZeroUsize::new(ASSET_DETAILS_CACHE_CAPACITY).unwrap_or(NonZeroUsize::MIN),
            ),
        }
    }

    pub fn get_versions(
        &self,
        download_source: DownloadSource,
        host: ProjectHost,
        project_id: &str,
    ) -> Option<Vec<AssetVersion>> {
        let key = AssetCacheKey::new(download_source, host, project_id);
        self.versions.get(&key)
    }

    pub fn get_detail(
        &self,
        download_source: DownloadSource,
        host: ProjectHost,
        project_id: &str,
    ) -> Option<AssetItemData> {
        let key = AssetCacheKey::new(download_source, host, project_id);
        self.details.get(&key)
    }

    pub fn insert_versions(
        &self,
        download_source: DownloadSource,
        host: ProjectHost,
        project_id: impl Into<String>,
        versions: Vec<AssetVersion>,
    ) {
        let key = AssetCacheKey::new(download_source, host, project_id);
        self.versions
            .insert(key, versions, ASSET_VERSIONS_CACHE_TTL);
    }

    pub fn insert_detail(
        &self,
        download_source: DownloadSource,
        host: ProjectHost,
        project_id: impl Into<String>,
        detail: AssetItemData,
    ) {
        let key = AssetCacheKey::new(download_source, host, project_id);
        self.details.insert(key, detail, ASSET_DETAILS_CACHE_TTL);
    }
}

impl Default for AssetCache {
    fn default() -> Self {
        Self::new()
    }
}

async fn fetch_asset_versions(
    client: &reqwest::Client,
    host: ProjectHost,
    project_id: &str,

    download_source: DownloadSource,
) -> anyhow::Result<Vec<AssetVersion>> {
    match host {
        ProjectHost::Modrinth => {
            modrinth::ProjectVersion::fetch_list(client, project_id, &[], &[], download_source)
                .await
                .map(|list| list.into_iter().map(AssetVersion::from).collect())
                .localize()
        }
        ProjectHost::CurseForge => {
            let mod_id = curseforge::parse_project_id(project_id).localize()?;

            curseforge::ModFile::fetch_list(client, mod_id, None, None)
                .await
                .map(|list| list.into_iter().map(AssetVersion::from).collect())
                .localize()
        }
    }
}

async fn fetch_project_details(
    client: &reqwest::Client,
    host: ProjectHost,
    ids: &[String],

    download_source: DownloadSource,
) -> anyhow::Result<HashMap<String, AssetItemData>> {
    match host {
        ProjectHost::Modrinth => modrinth::ProjectDetail::fetch_batch(client, ids, download_source)
            .await
            .map(|list| {
                list.into_iter()
                    .map(|detail| {
                        let id = detail.id.clone();
                        (id, AssetItemData::from(detail))
                    })
                    .collect()
            })
            .localize(),
        ProjectHost::CurseForge => {
            let mod_ids: Vec<u64> = ids
                .iter()
                .map(|id| curseforge::parse_project_id(id))
                .collect::<craftport_minecraft::Result<Vec<_>>>()
                .localize()?;

            curseforge::fetch_projects_batch(client, &mod_ids)
                .await
                .map(|list| {
                    list.into_iter()
                        .map(|info| (info.id.to_string(), AssetItemData::from(info)))
                        .collect()
                })
                .localize()
        }
    }
}

fn manual_download_url(item: &AssetItemData, version: &AssetVersion) -> Option<String> {
    if version.primary_file.is_some() {
        return None;
    }

    match version.host {
        ProjectHost::CurseForge => {
            if let Some(base) = item
                .website_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
            {
                Some(format!(
                    "{}/files/{}",
                    base.trim_end_matches('/'),
                    version.id
                ))
            } else {
                Some(format!(
                    "https://www.curseforge.com/projects/{}",
                    version.project_id
                ))
            }
        }
        ProjectHost::Modrinth => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstallerStep {
    #[default]
    Configure,
    SelectLoader,
    AssetConfig,
    SelectVersion,
    ModpackConfig,
    ManualDownloads,
}

impl InstallerStep {
    fn as_str(self) -> &'static str {
        match self {
            Self::Configure => "configure",
            Self::SelectLoader => "select_loader",
            Self::AssetConfig => "asset_config",
            Self::SelectVersion => "select_version",
            Self::ModpackConfig => "modpack_config",
            Self::ManualDownloads => "manual_downloads",
        }
    }
}

pub struct InstallerInit {
    pub mgr: Arc<SharedState<InstanceManager>>,
    pub config: Arc<SharedState<LauncherConfig>>,
    pub client: reqwest::Client,
    pub cache_dir: PathBuf,
    pub active_install: Arc<Mutex<Option<String>>>,
}

#[derive(Debug)]
pub enum InstallerInput {
    ShowToast(String),
    CancelClicked,
    BackTo(InstallerStep),
    OpenLoader(ModLoader),
    Create {
        id: String,
        name: String,
        loader: ModLoader,
        loader_version: Option<String>,
    },
    Refresh,
    SetLoader(ModLoader, Option<String>),
    OpenVanilla(VersionEntry),

    OpenAsset(Box<AssetItemData>),
    OpenVersionSelect {
        title: String,
        target_mc_version: Option<String>,
        versions: Vec<AssetVersion>,
        return_to: InstallerStep,
    },
    OpenLocalModpack {
        path: PathBuf,
        manifest: Box<ModpackManifest>,
    },
    VersionSelectBack,
    VersionSelectFinish(Box<AssetVersion>),

    OpenDependency(Box<ResolvedDep>),
    InstallAsset {
        item: Box<AssetItemData>,
        version: Box<AssetVersion>,
        target: InstallTarget,
    },

    InstallModpack {
        id: String,
        name: String,
        source: ModpackInstallSource,
    },

    OpenManualDownloads {
        instance_id: String,
        launch_after: bool,
    },
    LaunchBypass(String),
}

#[derive(Debug, Clone)]
pub enum InstallerOutput {
    Cancel,
    Created(Box<Instance>, VersionEntry),
    ShowToast(String),
    InstallAsset {
        item: Box<AssetItemData>,
        version: Box<AssetVersion>,
        target: InstallTarget,
    },

    InstallModpack {
        id: String,
        name: String,
        source: ModpackInstallSource,
    },
    LaunchBypass(String),
}

pub struct InstallerPage {
    mgr: Arc<SharedState<InstanceManager>>,
    step: InstallerStep,
    selected_version: Option<VersionEntry>,

    configure: Controller<ConfigurePage>,
    loader_select: Controller<LoaderSelectPage>,
    asset_config: Controller<AssetConfigPage>,
    modpack_config: Controller<ModpackPage>,
    version_select: Controller<VersionSelectPage>,
    version_select_return_to: InstallerStep,
    manual: Controller<ManualPage>,

    active_install: Arc<Mutex<Option<String>>>,
}

impl InstallerPage {
    fn validate_new_instance_id(&self, id: &str) -> anyhow::Result<()> {
        if self.active_install.lock().is_some() {
            bail!(t!(
                "instances-create-error-active-install",
                "Another installation is already in progress"
            ));
        }

        if let Err(err) = InstanceConfig::validate_instance_id(id) {
            error!("Failed to create instance id: {err}");
            bail!(t!(
                "instances-create-error-create-instance-id",
                "Failed to create instance id: {err}",
                err = err
            ));
        }

        let mgr = self.mgr.read();

        if mgr.is_id_taken(id) {
            bail!(CoreError::InstanceAlreadyExists { id: id.to_string() }.to_i18n());
        }

        Ok(())
    }

    fn validate_new_instance_name(&self, name: &str) -> anyhow::Result<()> {
        if self.active_install.lock().is_some() {
            bail!(t!(
                "instances-create-error-active-install",
                "Another installation is already in progress"
            ));
        }

        if let Err(err) = InstanceConfig::validate_instance_name(name) {
            error!("Failed to create instance name: {err}");
            bail!(t!(
                "instances-create-error-create-instance-name",
                "Failed to create instance name: {err}",
                err = err
            ));
        }

        Ok(())
    }
}

#[relm4::component(pub)]
impl Component for InstallerPage {
    type Init = InstallerInit;
    type Input = InstallerInput;
    type Output = InstallerOutput;
    type CommandOutput = ();

    view! {
        #[root]
        gtk::Stack {
            set_transition_type: gtk::StackTransitionType::Crossfade,
            set_transition_duration: 150,

            add_named[Some(InstallerStep::Configure.as_str())] = model.configure.widget(),
            add_named[Some(InstallerStep::SelectLoader.as_str())] = model.loader_select.widget(),
            add_named[Some(InstallerStep::AssetConfig.as_str())] = model.asset_config.widget(),
            add_named[Some(InstallerStep::SelectVersion.as_str())] = model.version_select.widget(),
            add_named[Some(InstallerStep::ModpackConfig.as_str())] = model.modpack_config.widget(),
            add_named[Some(InstallerStep::ManualDownloads.as_str())] = model.manual.widget(),

            #[watch]
            set_visible_child_name: model.step.as_str(),
        }

    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let configure = ConfigurePage::builder()
            .launch(ConfigureInit {
                config: Arc::clone(&init.config),
                mgr: Arc::clone(&init.mgr),
            })
            .forward(sender.input_sender(), |msg| match msg {
                ConfigureOutput::Back => InstallerInput::CancelClicked,
                ConfigureOutput::Create {
                    id,
                    name,
                    loader,
                    loader_version,
                } => InstallerInput::Create {
                    id,
                    name,
                    loader,
                    loader_version,
                },
                ConfigureOutput::OpenLoader(loader) => InstallerInput::OpenLoader(loader),
            });

        let loader_select = LoaderSelectPage::builder()
            .launch(LoaderSelectInit {
                config: Arc::clone(&init.config),
                client: init.client.clone(),
                cache_dir: init.cache_dir.clone(),
            })
            .forward(sender.input_sender(), |msg| match msg {
                LoaderSelectOutput::Back => InstallerInput::BackTo(InstallerStep::Configure),
                LoaderSelectOutput::Selected { loader, version } => {
                    InstallerInput::SetLoader(loader, version)
                }
                LoaderSelectOutput::ShowToast(message) => InstallerInput::ShowToast(message),
            });

        let asset_cache = Arc::new(AssetCache::new());

        let asset_config = AssetConfigPage::builder()
            .launch(AssetConfigInit {
                mgr: Arc::clone(&init.mgr),
                config: Arc::clone(&init.config),
                client: init.client.clone(),
                asset_cache: Arc::clone(&asset_cache),
            })
            .forward(sender.input_sender(), |msg| match msg {
                AssetConfigOutput::Back => InstallerInput::CancelClicked,
                AssetConfigOutput::Install {
                    item,
                    version,
                    target,
                } => InstallerInput::InstallAsset {
                    item,
                    version,
                    target,
                },
                AssetConfigOutput::OpenDependency(dep) => InstallerInput::OpenDependency(dep),
                AssetConfigOutput::OpenVersionSelect {
                    title,
                    target_mc_version,
                    versions,
                } => InstallerInput::OpenVersionSelect {
                    title,
                    target_mc_version,
                    versions,
                    return_to: InstallerStep::AssetConfig,
                },
                AssetConfigOutput::ShowToast(m) => InstallerInput::ShowToast(m),
            });

        let modpack_config = ModpackPage::builder()
            .launch(ModpackInit {
                config: Arc::clone(&init.config),
                client: init.client.clone(),
                mgr: Arc::clone(&init.mgr),
                asset_cache: Arc::clone(&asset_cache),
            })
            .forward(sender.input_sender(), |msg| match msg {
                ModpackOutput::Back => InstallerInput::CancelClicked,
                ModpackOutput::Install { id, name, source } => {
                    InstallerInput::InstallModpack { id, name, source }
                }
                ModpackOutput::OpenVersionSelect { title, versions } => {
                    InstallerInput::OpenVersionSelect {
                        title,
                        target_mc_version: None,
                        versions,
                        return_to: InstallerStep::ModpackConfig,
                    }
                }
                ModpackOutput::ShowToast(m) => InstallerInput::ShowToast(m),
            });

        let version_select = VersionSelectPage::builder()
            .launch(VersionSelectInit {
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                VersionSelectOutput::Back => InstallerInput::VersionSelectBack,
                VersionSelectOutput::Selected(ver) => InstallerInput::VersionSelectFinish(ver),
            });

        let manual = ManualPage::builder()
            .launch(ManualInit {
                mgr: Arc::clone(&init.mgr),
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                ManualOutput::Back => InstallerInput::CancelClicked,
                ManualOutput::LaunchBypass(id) => InstallerInput::LaunchBypass(id),
                ManualOutput::ShowToast(m) => InstallerInput::ShowToast(m),
            });

        init.config
            .subscribe(sender.input_sender(), |_| InstallerInput::Refresh);

        let model = Self {
            mgr: init.mgr,
            selected_version: None,
            step: InstallerStep::Configure,

            configure,
            loader_select,
            asset_config,
            modpack_config,
            version_select,
            version_select_return_to: InstallerStep::AssetConfig,
            manual,

            active_install: init.active_install,
        };

        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            InstallerInput::CancelClicked => {
                self.loader_select.emit(LoaderSelectInput::Abort);
                let _ = sender.output(InstallerOutput::Cancel);
            }

            // Create version metadata without downloading resource files, file downloads are handled upstream.
            InstallerInput::Create {
                id,
                name,
                loader,
                loader_version,
            } => {
                if let Err(err) = self.validate_new_instance_id(&id) {
                    let _ = sender.output(InstallerOutput::ShowToast(format!("{err:#}")));
                    return;
                }

                if let Err(err) = self.validate_new_instance_name(&name) {
                    let _ = sender.output(InstallerOutput::ShowToast(format!("{err:#}")));
                    return;
                }

                let Some(version_entry) = self.selected_version.clone() else {
                    let _ = sender.output(InstallerOutput::ShowToast(t!(
                        "instances-create-error-empty-version",
                        "Please select a Minecraft version"
                    )));
                    return;
                };

                let versions_dir = self.mgr.read().versions_dir.clone();
                // Only create in memory, do not save, wait until successful installation.
                let mut instance = match Instance::new(&id, &name, &version_entry.id, &versions_dir)
                {
                    Ok(instance) => instance,
                    Err(err) => {
                        error!("Failed to create instance: {err}");
                        let msg = t!(
                            "instances-create-error-create-instance",
                            "Failed to create instance: {err}",
                            err = err
                        );
                        let _ = sender.output(InstallerOutput::ShowToast(msg));
                        return;
                    }
                };

                if loader != ModLoader::Vanilla {
                    instance.config.mod_loader = loader;
                    instance.config.mod_loader_version = loader_version;
                }

                info!(
                    "Queued installation for instance '{}' with version '{}'",
                    name, version_entry.id
                );

                instance.config.version_type = Some(version_entry.version_type);

                self.selected_version = None;
                self.step = InstallerStep::Configure;
                let _ = sender.output(InstallerOutput::Created(Box::new(instance), version_entry));
            }
            InstallerInput::ShowToast(message) => {
                let _ = sender.output(InstallerOutput::ShowToast(message));
            }

            InstallerInput::Refresh => {}
            InstallerInput::BackTo(step) => {
                self.step = step;
            }
            InstallerInput::OpenLoader(loader) => {
                if let Some(entry) = &self.selected_version {
                    self.loader_select.emit(LoaderSelectInput::Load {
                        loader,
                        game_version: entry.id.clone(),
                    });
                    self.step = InstallerStep::SelectLoader;
                }
            }
            InstallerInput::SetLoader(loader, version) => {
                self.configure
                    .emit(ConfigureInput::SetLoader(loader, version));
                self.step = InstallerStep::Configure;
            }
            InstallerInput::OpenVanilla(version) => {
                self.selected_version = Some(version.clone());
                self.configure
                    .emit(ConfigureInput::SetGameVersion(version.id));
                self.step = InstallerStep::Configure;
            }
            InstallerInput::InstallAsset {
                item,
                version,
                target,
            } => {
                let _ = sender.output(InstallerOutput::InstallAsset {
                    item,
                    version,
                    target,
                });
            }
            InstallerInput::OpenAsset(item) => {
                if item.project_type == ProjectType::Modpack {
                    self.modpack_config
                        .emit(ModpackInput::Open(Box::new(ModpackSource::Online(*item))));
                    self.step = InstallerStep::ModpackConfig;
                    return;
                }

                self.asset_config.emit(AssetConfigInput::Open(item));
                self.step = InstallerStep::AssetConfig;
            }
            InstallerInput::OpenDependency(dep) => {
                if let Some(item) = dep.item {
                    self.asset_config
                        .emit(AssetConfigInput::Open(Box::new(item)));
                } else {
                    let _ = sender.output(InstallerOutput::ShowToast(format!(
                        "Dependency project: {}",
                        dep.project_id
                    )));
                }
            }
            InstallerInput::OpenVersionSelect {
                title,
                target_mc_version,
                versions,
                return_to,
            } => {
                self.version_select_return_to = return_to;
                self.version_select.emit(VersionSelectInput::Load {
                    title,
                    target_mc_version,
                    versions,
                });
                self.step = InstallerStep::SelectVersion;
            }
            InstallerInput::VersionSelectFinish(ver) => match self.version_select_return_to {
                InstallerStep::ModpackConfig => {
                    self.modpack_config
                        .emit(ModpackInput::SetManualVersion(ver));
                    self.step = InstallerStep::ModpackConfig;
                }
                _ => {
                    self.asset_config
                        .emit(AssetConfigInput::SetManualVersion(ver));
                    self.step = InstallerStep::AssetConfig;
                }
            },
            InstallerInput::VersionSelectBack => match self.version_select_return_to {
                InstallerStep::ModpackConfig => {
                    self.step = InstallerStep::ModpackConfig;
                }
                _ => {
                    self.step = InstallerStep::AssetConfig;
                }
            },
            InstallerInput::InstallModpack { id, name, source } => {
                if let Err(err) = self.validate_new_instance_name(&name) {
                    let _ = sender.output(InstallerOutput::ShowToast(format!("{err:#}")));
                    return;
                }

                if let Err(err) = self.validate_new_instance_id(&id) {
                    let _ = sender.output(InstallerOutput::ShowToast(format!("{err:#}")));
                    return;
                }

                info!("Queued modpack installation for instance '{name}'");

                self.step = InstallerStep::Configure;
                let _ = sender.output(InstallerOutput::InstallModpack { id, name, source });
            }
            InstallerInput::OpenLocalModpack { path, manifest } => {
                self.modpack_config
                    .emit(ModpackInput::Open(Box::new(ModpackSource::Local {
                        path,
                        manifest: *manifest,
                    })));
                self.step = InstallerStep::ModpackConfig;
            }

            InstallerInput::OpenManualDownloads {
                instance_id,
                launch_after,
            } => {
                self.manual.emit(ManualInput::Open {
                    instance_id,
                    launch_after,
                });
                self.step = InstallerStep::ManualDownloads;
            }

            InstallerInput::LaunchBypass(id) => {
                let _ = sender.output(InstallerOutput::LaunchBypass(id));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_minecraft::{AssetFile, ReleaseType};

    fn sample_asset_version(host: ProjectHost, with_file: bool) -> AssetVersion {
        AssetVersion {
            host,
            id: "54321".to_string(),
            project_id: "12345".to_string(),
            name: "Sample 1.0.0".to_string(),
            version_number: "1.0.0".to_string(),
            release_type: ReleaseType::Release,
            game_versions: vec!["1.21.1".to_string()],
            loaders: vec!["fabric".to_string()],
            date_published: "2026-01-01T00:00:00Z".to_string(),
            downloads: 42,
            primary_file: with_file.then(|| AssetFile {
                url: "https://example.com/sample.jar".to_string(),
                filename: "sample.jar".to_string(),
                size: 1024,
                sha1: None,
                sha512: None,
            }),
            dependencies: Vec::new(),
        }
    }

    #[test]
    fn test_installer_step_default_and_as_str() {
        assert_eq!(InstallerStep::default(), InstallerStep::Configure);
        assert_eq!(InstallerStep::Configure.as_str(), "configure");
        assert_eq!(InstallerStep::SelectLoader.as_str(), "select_loader");
        assert_eq!(InstallerStep::AssetConfig.as_str(), "asset_config");
        assert_eq!(InstallerStep::SelectVersion.as_str(), "select_version");
        assert_eq!(InstallerStep::ModpackConfig.as_str(), "modpack_config");
        assert_eq!(InstallerStep::ManualDownloads.as_str(), "manual_downloads");
    }

    fn sample_asset_item(host: ProjectHost, website_url: Option<&str>) -> AssetItemData {
        AssetItemData {
            host,
            project_type: ProjectType::Mod,
            project_id: "12345".to_string(),
            title: "Sample Mod".to_string(),
            author: "Tester".to_string(),
            description: "Desc".to_string(),
            icon_url: None,
            downloads: 100,
            display_categories: Vec::new(),
            latest_version: None,
            website_url: website_url.map(str::to_string),
        }
    }

    #[test]
    fn test_manual_download_url() {
        let cf_manual = sample_asset_version(ProjectHost::CurseForge, false);
        let cf_item_with_url = sample_asset_item(
            ProjectHost::CurseForge,
            Some(
                "  https://www.curseforge.com/minecraft/mc-mods/mirabilis-vanilla-biome-overhaul/  ",
            ),
        );
        assert_eq!(
            manual_download_url(&cf_item_with_url, &cf_manual).as_deref(),
            Some(
                "https://www.curseforge.com/minecraft/mc-mods/mirabilis-vanilla-biome-overhaul/files/54321"
            )
        );

        let cf_item_no_url = sample_asset_item(ProjectHost::CurseForge, None);
        assert_eq!(
            manual_download_url(&cf_item_no_url, &cf_manual).as_deref(),
            Some("https://www.curseforge.com/projects/12345")
        );

        let cf_item_blank_url = sample_asset_item(ProjectHost::CurseForge, Some("   "));
        assert_eq!(
            manual_download_url(&cf_item_blank_url, &cf_manual).as_deref(),
            Some("https://www.curseforge.com/projects/12345")
        );

        let cf_auto = sample_asset_version(ProjectHost::CurseForge, true);
        assert_eq!(manual_download_url(&cf_item_with_url, &cf_auto), None);

        let mr_item = sample_asset_item(
            ProjectHost::Modrinth,
            Some("https://modrinth.com/mod/sample"),
        );
        let mr_no_file = sample_asset_version(ProjectHost::Modrinth, false);
        assert_eq!(manual_download_url(&mr_item, &mr_no_file), None);

        let mr_with_file = sample_asset_version(ProjectHost::Modrinth, true);
        assert_eq!(manual_download_url(&mr_item, &mr_with_file), None);
    }

    #[test]
    fn test_fetch_helpers_hermetic_paths() {
        let rt = relm4::tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("failed to build current-thread tokio runtime");
        let client = reqwest::Client::new();

        rt.block_on(async {
            // Invalid CurseForge project IDs fail during ID parsing before any I/O.
            for invalid_id in ["", "   ", "not-a-number", "-1"] {
                let err = fetch_asset_versions(
                    &client,
                    ProjectHost::CurseForge,
                    invalid_id,
                    DownloadSource::Official,
                )
                .await
                .expect_err("invalid CurseForge project ID should fail");
                assert!(!err.to_string().is_empty());
            }

            // Empty ID batches return an empty map without network or API key access.
            for host in [ProjectHost::Modrinth, ProjectHost::CurseForge] {
                let details = fetch_project_details(&client, host, &[], DownloadSource::Official)
                    .await
                    .expect("empty project ID batch should succeed");
                assert!(details.is_empty());
            }

            // Invalid CurseForge ID inside a batch fails before any network call.
            let batch_ids = vec!["12345".to_string(), "bad-id".to_string()];
            let err = fetch_project_details(
                &client,
                ProjectHost::CurseForge,
                &batch_ids,
                DownloadSource::Official,
            )
            .await
            .expect_err("batch with invalid CurseForge ID should fail");
            assert!(!err.to_string().is_empty());
        });
    }

    #[test]
    fn test_asset_cache_versions_details_and_key_normalization() {
        let cache = AssetCache::default();

        // Cache miss on empty cache
        assert!(
            cache
                .get_versions(DownloadSource::Official, ProjectHost::Modrinth, "12345")
                .is_none()
        );
        assert!(
            cache
                .get_detail(DownloadSource::Official, ProjectHost::Modrinth, "12345")
                .is_none()
        );

        // Modrinth entries are isolated by DownloadSource
        let mr_ver = sample_asset_version(ProjectHost::Modrinth, true);
        let mut mr_item = sample_asset_item(ProjectHost::Modrinth, None);
        mr_item.title = "Modrinth Official".to_string();

        cache.insert_versions(
            DownloadSource::Official,
            ProjectHost::Modrinth,
            "12345",
            vec![mr_ver],
        );
        cache.insert_detail(
            DownloadSource::Official,
            ProjectHost::Modrinth,
            "12345",
            mr_item,
        );

        let loaded_mr_versions = cache
            .get_versions(DownloadSource::Official, ProjectHost::Modrinth, "12345")
            .expect("Modrinth Official versions should hit");
        assert_eq!(loaded_mr_versions.len(), 1);
        assert_eq!(loaded_mr_versions[0].host, ProjectHost::Modrinth);
        assert_eq!(loaded_mr_versions[0].id, "54321");
        assert!(
            cache
                .get_versions(DownloadSource::Bmclapi, ProjectHost::Modrinth, "12345")
                .is_none(),
            "Modrinth versions should be isolated per download source"
        );

        let loaded_mr_detail = cache
            .get_detail(DownloadSource::Official, ProjectHost::Modrinth, "12345")
            .expect("Modrinth Official detail should hit");
        assert_eq!(loaded_mr_detail.title, "Modrinth Official");
        assert!(
            cache
                .get_detail(DownloadSource::Bmclapi, ProjectHost::Modrinth, "12345")
                .is_none(),
            "Modrinth details should be isolated per download source"
        );

        // Same project_id on CurseForge does not collide with Modrinth
        assert!(
            cache
                .get_versions(DownloadSource::Official, ProjectHost::CurseForge, "12345")
                .is_none()
        );
        assert!(
            cache
                .get_detail(DownloadSource::Official, ProjectHost::CurseForge, "12345")
                .is_none()
        );

        // CurseForge entries normalize DownloadSource so Official and Bmclapi share the same entry
        let mut cf_ver = sample_asset_version(ProjectHost::CurseForge, true);
        cf_ver.id = "cf-ver-1".to_string();
        let mut cf_item = sample_asset_item(ProjectHost::CurseForge, None);
        cf_item.title = "CurseForge Mod".to_string();

        cache.insert_versions(
            DownloadSource::Official,
            ProjectHost::CurseForge,
            "12345",
            vec![cf_ver],
        );
        cache.insert_detail(
            DownloadSource::Bmclapi,
            ProjectHost::CurseForge,
            "12345",
            cf_item,
        );

        let loaded_cf_versions = cache
            .get_versions(DownloadSource::Bmclapi, ProjectHost::CurseForge, "12345")
            .expect("CurseForge versions inserted under Official should hit under Bmclapi");
        assert_eq!(loaded_cf_versions.len(), 1);
        assert_eq!(loaded_cf_versions[0].host, ProjectHost::CurseForge);
        assert_eq!(loaded_cf_versions[0].id, "cf-ver-1");

        let loaded_cf_detail = cache
            .get_detail(DownloadSource::Official, ProjectHost::CurseForge, "12345")
            .expect("CurseForge detail inserted under Bmclapi should hit under Official");
        assert_eq!(loaded_cf_detail.title, "CurseForge Mod");

        // Modrinth entry remains untouched under the same project_id
        let still_mr = cache
            .get_detail(DownloadSource::Official, ProjectHost::Modrinth, "12345")
            .expect("Modrinth entry should not be overwritten by CurseForge");
        assert_eq!(still_mr.title, "Modrinth Official");
    }
}
