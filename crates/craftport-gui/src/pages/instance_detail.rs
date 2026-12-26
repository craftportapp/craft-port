// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use adw::prelude::*;
use anyhow::bail;
use craftport_core::manager::InstanceManager;
use craftport_core::task::TaskManager;
use craftport_core::{LauncherConfig, ModLoader};
use craftport_minecraft::VersionEntry;
use libadwaita::NavigationPage;
use relm4::prelude::*;
use relm4::{SharedState, SimpleComponent};
use tracing::error;

use crate::icon_cache::IconCache;
use crate::install::ModifyInstanceRequest;
use crate::pages::download::game::{GameInit, GameInput, GameOutput, GamePage};
use crate::pages::installer::loader_select::{
    LoaderSelectInit, LoaderSelectInput, LoaderSelectOutput, LoaderSelectPage,
};
use crate::pages::instance_detail::modify::{ModifyInit, ModifyInput, ModifyOutput, ModifyPage};
use crate::pages::instance_detail::mods::{ModsInit, ModsInput, ModsOutput, ModsPage};
use crate::pages::instance_detail::settings::{
    InstanceSettings, InstanceSettingsInit, InstanceSettingsInput, InstanceSettingsOutput,
};
use crate::t;

pub mod modify;
pub mod mods;
pub mod settings;

#[derive(Debug, Clone, Copy)]
pub enum FolderKind {
    Root,
    Saves,
    Screenshots,
    Mods,
    ResourcePacks,
    ShaderPacks,
    Schematics,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavPage {
    #[default]
    Settings,
    Mods,
    Modify,
}

impl NavPage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Mods => "mods",
            Self::Modify => "modify",
        }
    }

    fn title(self) -> String {
        match self {
            Self::Settings => t!("instance-navigation-page-settings", "Settings"),
            Self::Mods => t!("instance-navigation-page-mods", "Mods"),
            Self::Modify => t!("instance-navigation-page-modify", "Modify"),
        }
    }
}

impl FromStr for NavPage {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "settings" => Ok(Self::Settings),
            "mods" => Ok(Self::Mods),
            "modify" => Ok(Self::Modify),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DetailView {
    #[default]
    Detail,
    LoaderSelect,
    VersionSelect,
}

impl DetailView {
    fn as_str(self) -> &'static str {
        match self {
            Self::Detail => "detail",
            Self::LoaderSelect => "loader_select",
            Self::VersionSelect => "version_select",
        }
    }
}

pub struct InstanceDetail {
    current_page: NavPage,
    current: Option<String>,
    stack: adw::ViewStack,
    instances: Arc<SharedState<InstanceManager>>,
    settings: Controller<InstanceSettings>,
    mods: Controller<ModsPage>,
    modify: Controller<ModifyPage>,
    loader_select: Controller<LoaderSelectPage>,
    game_page: Controller<GamePage>,
    detail_view: DetailView,
    checking_updates: bool,
    can_apply_modify: bool,
}

impl InstanceDetail {
    fn current_name(&self) -> String {
        let Some(current) = self.current.as_deref() else {
            return t!("instance-settings-none", "None");
        };
        self.instances
            .read()
            .instance(current)
            .map(|ins| ins.config.name.clone())
            .unwrap_or(t!("instance-settings-none", "None"))
    }

    fn open_directory(path: &Path) -> anyhow::Result<()> {
        if let Err(err) = std::fs::create_dir_all(path) {
            error!("Failed to create directory '{}': {err}", path.display());
            bail!(t!(
                "instance-detail-error-create-directory",
                "Failed to create directory: {err}",
                err = err,
            ));
        }

        let file = gtk::gio::File::for_path(path);
        if let Err(err) =
            gtk::gio::AppInfo::launch_default_for_uri(&file.uri(), gtk::gio::AppLaunchContext::NONE)
        {
            error!("Failed to open directory '{}': {err}", path.display());
            bail!(t!(
                "instance-detail-error-open-directory",
                "Failed to open directory: {err}",
                err = err,
            ));
        }

        Ok(())
    }

    fn show_mods_actions(&self) -> bool {
        if self.current_page != NavPage::Mods {
            return false;
        }
        let Some(id) = self.current.as_deref() else {
            return false;
        };
        self.instances
            .read()
            .instance(id)
            .is_some_and(|ins| ins.config.mod_loader != ModLoader::Vanilla)
    }
}

#[derive(Debug)]
pub enum InstanceDetailInput {
    ShowToast(String),
    SetCurrentInstance(String),
    OpenFolder(FolderKind),
    Navigate(NavPage),
    ImportMods,
    CheckModUpdates,
    SetCheckingUpdates(bool),
    OpenModDownload(String),
    ApplyModify,
    OpenLoader {
        loader: ModLoader,
        game_version: String,
    },
    CloseLoaderSelect,
    LoaderSelected {
        loader: ModLoader,
        version: Option<String>,
    },
    SetCanApplyModify(bool),
    ModifyInstance(ModifyInstanceRequest),
    InstancesChanged,
    OpenVersionSelect,
    CloseVersionSelect,
    GameVersionSelected(Box<VersionEntry>),
    Refresh,
}

#[derive(Debug)]
pub enum InstanceDetailOutput {
    ShowToast(String),
    OpenModDownload(String),
    ModifyInstance(ModifyInstanceRequest),
    Back,
}

pub struct InstanceDetailInit {
    pub config: Arc<SharedState<LauncherConfig>>,
    pub instances: Arc<SharedState<InstanceManager>>,

    pub client: reqwest::Client,
    pub cache_dir: PathBuf,
    pub icon_cache: Arc<IconCache>,

    pub bulk_client: reqwest::Client,
    pub tasks: Arc<TaskManager>,
}

#[relm4::component(pub)]
impl SimpleComponent for InstanceDetail {
    type Init = InstanceDetailInit;
    type Input = InstanceDetailInput;
    type Output = InstanceDetailOutput;

    view! {
        #[root]
        gtk::Stack {
            set_transition_type: gtk::StackTransitionType::Crossfade,
            set_transition_duration: 150,

            #[name = "split_view"]
            add_named[Some(DetailView::Detail.as_str())] = &adw::NavigationSplitView {
                #[wrap(Some)]
                set_sidebar = &adw::NavigationPage {

                    #[watch]
                    set_title: &model.current_name(),

                    #[wrap(Some)]
                    set_child = &adw::ToolbarView {
                        add_top_bar = &adw::HeaderBar {
                            pack_start = &gtk::Button {
                                set_icon_name: "go-previous-symbolic",
                                #[watch]
                                set_tooltip_text: Some(&t!("instance-detail-button-back", "Back")),
                                connect_clicked[sender] => move |_|{
                                    let _ = sender.output(InstanceDetailOutput::Back);
                                }
                            },
                            pack_end = &gtk::MenuButton {
                                set_icon_name: "folder-symbolic",
                                #[watch]
                                set_tooltip_text: Some(&t!("instance-detail-tooltip-open-folder", "Open Folder")),
                                set_popover: Some(&folder_popover),
                            },
                        },
                        #[wrap(Some)]
                        set_content = &adw::ViewSwitcherSidebar {
                            set_stack: Some(stack),
                        },
                    },
                },

                #[wrap(Some)]
                set_content = &NavigationPage {

                    #[watch]
                    set_title: &model.current_page.title(),

                    #[wrap(Some)]
                    set_child = &adw::ToolbarView {

                        add_top_bar = &adw::HeaderBar {

                            pack_start = &gtk::Button {
                                add_css_class: "flat",
                                #[watch]
                                set_visible: model.show_mods_actions(),
                                #[watch]
                                set_tooltip_text: Some(&t!(
                                    "instance-mods-download-tooltip",
                                    "Browse and download mods"
                                )),
                                connect_clicked => InstanceDetailInput::OpenModDownload(String::new()),

                                adw::ButtonContent {
                                    set_icon_name: "list-add-symbolic",
                                    #[watch]
                                    set_label: &t!("instance-mods-download", "Get Mods"),
                                },

                            },

                            pack_end = &gtk::Button {
                                add_css_class: "suggested-action",
                                #[watch]
                                set_visible: model.current_page == NavPage::Modify,
                                #[watch]
                                set_sensitive: model.can_apply_modify,
                                #[watch]
                                set_label: &t!("instance-modify-button-apply", "Apply"),
                                connect_clicked => InstanceDetailInput::ApplyModify,
                            },

                            pack_end = &gtk::Button {
                                add_css_class: "flat",

                                #[watch]
                                set_visible: model.show_mods_actions(),

                                connect_clicked[sender] => move |_| {
                                    sender.input(InstanceDetailInput::ImportMods);
                                },

                                #[watch]
                                set_tooltip_text: Some(&t!(
                                    "instance-mods-import-tooltip",
                                    "Import local mods (.jar, .jar.disabled)"
                                )),

                                adw::ButtonContent {
                                    set_icon_name: "document-open-symbolic",
                                    #[watch]
                                    set_label: &t!("instance-mods-import", "Import"),
                                },
                            },

                        pack_end = &gtk::Button {
                                #[watch]
                                set_visible: model.show_mods_actions(),
                                #[watch]
                                set_sensitive: !model.checking_updates,
                                #[watch]
                                set_tooltip_text: Some(&t!(
                                    "instance-mods-check-updates-tooltip",
                                    "Check for mod updates"
                                )),
                                connect_clicked => InstanceDetailInput::CheckModUpdates,

                                gtk::Stack {
                                    set_transition_type: gtk::StackTransitionType::Crossfade,
                                    set_transition_duration: 150,

                                    add_named[Some("idle")] = &adw::ButtonContent {
                                        set_icon_name: "software-update-available-symbolic",
                                        #[watch]
                                        set_label: &t!("instance-mods-check-updates", "Check Updates"),
                                    },

                                    add_named[Some("checking")] = &gtk::Box {
                                        set_halign: gtk::Align::Center,
                                        set_valign: gtk::Align::Center,
                                        set_spacing: 6,

                                        adw::Spinner {},

                                        gtk::Label {
                                            #[watch]
                                            set_label: &t!("instance-mods-checking-updates", "Checking..."),
                                        },
                                    },

                                    #[watch]
                                    set_visible_child_name: if model.checking_updates { "checking" } else { "idle" },

                                },

                            },
                        },

                        #[wrap(Some)]
                        #[local_ref]
                        set_content = stack ->adw::ViewStack {

                            add_titled_with_icon: (model.settings.widget(), Some(NavPage::Settings.as_str()), &NavPage::Settings.title(), "emblem-system-symbolic"),
                            add_titled_with_icon: (model.mods.widget(), Some(NavPage::Mods.as_str()), &NavPage::Mods.title(), "application-x-addon-symbolic"),
                            add_titled_with_icon: (model.modify.widget(), Some(NavPage::Modify.as_str()), &NavPage::Modify.title(), "document-edit-symbolic"),

                            #[watch]
                            set_visible_child_name: model.current_page.as_str(),
                        },
                    }
                }

            },

            add_named[Some(DetailView::LoaderSelect.as_str())] = model.loader_select.widget(),

            add_named[Some(DetailView::VersionSelect.as_str())] = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {

                #[wrap(Some)]
                set_title_widget = &adw::WindowTitle {
                    #[watch]
                    set_title: &t!("instances-create-settings-game-version", "Game Version"),
                },
                pack_start = &gtk::Button {
                    connect_clicked => InstanceDetailInput::CloseVersionSelect,
                        adw::ButtonContent {
                            set_icon_name: "go-previous-symbolic",
                            #[watch]
                            set_label: &t!("instances-create-button-back", "Back"),
                        },
                    },
                },
                set_content: Some(model.game_page.widget()),
            },


            #[watch]
            set_visible_child_name: model.detail_view.as_str(),

        },

        #[name = "folder_popover"]
        gtk::Popover {
            add_css_class: "folder-menu",
            gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
                set_spacing: 4,
                set_margin_top: 6,
                set_margin_bottom: 6,
                set_margin_start: 6,
                set_margin_end: 6,

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Root));
                    },
                    adw::ButtonContent {
                        set_icon_name: "folder-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-root", "Instance Directory"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Saves));
                    },
                    adw::ButtonContent {
                        set_icon_name: "document-save-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-saves", "Saves"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Screenshots));
                    },
                    adw::ButtonContent {
                        set_icon_name: "image-x-generic-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-screenshots", "Screenshots"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Mods));
                    },
                    adw::ButtonContent {
                        set_icon_name: "application-x-addon-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-mods", "Mods"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::ResourcePacks));
                    },
                    adw::ButtonContent {
                        set_icon_name: "package-x-generic-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-resourcepacks", "Resource Packs"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::ShaderPacks));
                    },
                    adw::ButtonContent {
                        set_icon_name: "weather-clear-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-shaderpacks", "Shader Packs"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Schematics));
                    },
                    adw::ButtonContent {
                         set_icon_name: "x-office-drawing-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-schematics", "Schematics"),
                    }
                },

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, folder_popover] => move |_| {
                        folder_popover.popdown();
                        sender.input(InstanceDetailInput::OpenFolder(FolderKind::Logs));
                    },
                    adw::ButtonContent {
                        set_icon_name: "utilities-terminal-symbolic",
                        #[watch]
                        set_label: &t!("instance-folder-logs", "Logs"),
                    }
                },

            }
        }

    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: relm4::prelude::ComponentSender<Self>,
    ) -> relm4::prelude::ComponentParts<Self> {
        init.instances.subscribe(sender.input_sender(), |_| {
            InstanceDetailInput::InstancesChanged
        });
        init.config
            .subscribe(sender.input_sender(), |_| InstanceDetailInput::Refresh);

        let settings = InstanceSettings::builder()
            .launch(InstanceSettingsInit {
                config: Arc::clone(&init.config),
                instances: Arc::clone(&init.instances),
            })
            .forward(sender.input_sender(), |msg| match msg {
                InstanceSettingsOutput::ShowToast(message) => {
                    InstanceDetailInput::ShowToast(message)
                }
            });

        let modify = ModifyPage::builder()
            .launch(ModifyInit {
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                ModifyOutput::OpenLoader {
                    loader,
                    game_version,
                } => InstanceDetailInput::OpenLoader {
                    loader,
                    game_version,
                },
                ModifyOutput::Apply(req) => InstanceDetailInput::ModifyInstance(req),
                ModifyOutput::CanApplyChanged(can_apply) => {
                    InstanceDetailInput::SetCanApplyModify(can_apply)
                }
                ModifyOutput::OpenVersionSelect => InstanceDetailInput::OpenVersionSelect,
            });

        let loader_select = LoaderSelectPage::builder()
            .launch(LoaderSelectInit {
                config: Arc::clone(&init.config),
                client: init.client.clone(),
                cache_dir: init.cache_dir.clone(),
            })
            .forward(sender.input_sender(), |msg| match msg {
                LoaderSelectOutput::Back => InstanceDetailInput::CloseLoaderSelect,
                LoaderSelectOutput::Selected { loader, version } => {
                    InstanceDetailInput::LoaderSelected { loader, version }
                }
                LoaderSelectOutput::ShowToast(message) => InstanceDetailInput::ShowToast(message),
            });

        let game_page = GamePage::builder()
            .launch(GameInit {
                config: Arc::clone(&init.config),
                client: init.client.clone(),
                cache_dir: init.cache_dir.clone(),
            })
            .forward(sender.input_sender(), |msg| match msg {
                GameOutput::Selected(entry) => {
                    InstanceDetailInput::GameVersionSelected(Box::new(entry))
                }
                GameOutput::ShowToast(message) => InstanceDetailInput::ShowToast(message),
            });

        let mods = ModsPage::builder()
            .launch(ModsInit {
                config: init.config,
                instances: Arc::clone(&init.instances),
                client: init.client,
                cache_dir: init.cache_dir,
                icon_cache: init.icon_cache,
                bulk_client: init.bulk_client,
                tasks: init.tasks,
            })
            .forward(sender.input_sender(), |msg| match msg {
                ModsOutput::ShowToast(message) => InstanceDetailInput::ShowToast(message),
                ModsOutput::CheckingUpdates(checking) => {
                    InstanceDetailInput::SetCheckingUpdates(checking)
                }
                ModsOutput::OpenModDownload(query) => InstanceDetailInput::OpenModDownload(query),
            });

        let model = Self {
            current_page: NavPage::Settings,
            current: None,
            stack: adw::ViewStack::new(),
            instances: init.instances,
            settings,
            mods,
            modify,
            loader_select,
            game_page,
            detail_view: DetailView::Detail,
            checking_updates: false,
            can_apply_modify: false,
        };

        let stack = &model.stack;

        let widgets = view_output!();

        model.stack.connect_visible_child_name_notify({
            let sender = sender.clone();
            let split_view = widgets.split_view.clone();
            move |stack| {
                if let Some(name) = stack.visible_child_name()
                    && let Ok(page) = name.parse::<NavPage>()
                {
                    sender.input(InstanceDetailInput::Navigate(page));
                }
                split_view.set_show_content(true);
            }
        });

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            InstanceDetailInput::ShowToast(message) => {
                let _ = sender.output(InstanceDetailOutput::ShowToast(message));
            }
            InstanceDetailInput::SetCurrentInstance(id) => {
                self.current = Some(id.clone());
                self.current_page = NavPage::Settings;
                self.detail_view = DetailView::Detail;
                self.can_apply_modify = false;
                self.loader_select.emit(LoaderSelectInput::Abort);
                if let Some(instance) = self.instances.read().instance(&id).cloned() {
                    self.modify.emit(ModifyInput::Open(Box::new(instance)));
                }
                self.settings
                    .emit(InstanceSettingsInput::SetCurrentInstance(id.clone()));
                self.checking_updates = false;
                self.mods.emit(ModsInput::SetCurrentInstance(id));
            }
            InstanceDetailInput::OpenFolder(kind) => {
                let Some(id) = self.current.as_deref() else {
                    return;
                };
                let instances = self.instances.read();
                let Some(instance) = instances.instance(id) else {
                    return;
                };

                let target_dir = match kind {
                    FolderKind::Root => instance.game_dir().to_path_buf(),
                    FolderKind::Saves => instance.saves_dir(),
                    FolderKind::Screenshots => instance.screenshots_dir(),
                    FolderKind::Mods => instance.mods_dir(),
                    FolderKind::ResourcePacks => instance.resourcepacks_dir(),
                    FolderKind::ShaderPacks => instance.shaderpacks_dir(),
                    FolderKind::Schematics => instance.schematics_dir(),
                    FolderKind::Logs => instance.logs_dir(),
                };

                if let Err(err) = Self::open_directory(&target_dir) {
                    let _ = sender.output(InstanceDetailOutput::ShowToast(format!("{err:#}")));
                }
            }
            InstanceDetailInput::Refresh => {
                self.stack
                    .page(self.settings.widget())
                    .set_title(Some(&NavPage::Settings.title()));
                self.stack
                    .page(self.mods.widget())
                    .set_title(Some(&NavPage::Mods.title()));
                self.stack
                    .page(self.modify.widget())
                    .set_title(Some(&NavPage::Modify.title()));
            }
            InstanceDetailInput::Navigate(page) => {
                self.current_page = page;
                match page {
                    NavPage::Modify => {
                        self.modify.emit(ModifyInput::ReloadFiles);
                    }
                    NavPage::Mods => {
                        self.mods.emit(ModsInput::Reload);
                    }
                    _ => {}
                }
            }
            InstanceDetailInput::ImportMods => {
                self.mods.emit(ModsInput::OpenImportDialog);
            }
            InstanceDetailInput::CheckModUpdates => {
                self.mods.emit(ModsInput::CheckUpdates);
            }
            InstanceDetailInput::SetCheckingUpdates(checking) => {
                self.checking_updates = checking;
            }
            InstanceDetailInput::OpenModDownload(query) => {
                let _ = sender.output(InstanceDetailOutput::OpenModDownload(query));
            }
            InstanceDetailInput::ApplyModify => {
                self.modify.emit(ModifyInput::ApplyClicked);
            }
            InstanceDetailInput::OpenLoader {
                loader,
                game_version,
            } => {
                self.loader_select.emit(LoaderSelectInput::Load {
                    loader,
                    game_version,
                });
                self.detail_view = DetailView::LoaderSelect;
            }
            InstanceDetailInput::CloseLoaderSelect => {
                self.detail_view = DetailView::Detail;
            }
            InstanceDetailInput::LoaderSelected { loader, version } => {
                self.detail_view = DetailView::Detail;
                self.modify.emit(ModifyInput::SetLoader(loader, version));
            }
            InstanceDetailInput::SetCanApplyModify(can_apply) => {
                self.can_apply_modify = can_apply;
            }
            InstanceDetailInput::ModifyInstance(req) => {
                let _ = sender.output(InstanceDetailOutput::ModifyInstance(req));
            }
            InstanceDetailInput::InstancesChanged => {
                if let Some(id) = self.current.as_deref()
                    && let Some(instance) = self.instances.read().instance(id).cloned()
                {
                    self.modify
                        .emit(ModifyInput::SyncInstance(Box::new(instance)));
                }
            }
            InstanceDetailInput::OpenVersionSelect => {
                self.game_page.emit(GameInput::EnsureLoaded);
                self.detail_view = DetailView::VersionSelect;
            }
            InstanceDetailInput::CloseVersionSelect => {
                self.detail_view = DetailView::Detail;
            }
            InstanceDetailInput::GameVersionSelected(entry) => {
                self.detail_view = DetailView::Detail;
                self.modify.emit(ModifyInput::SetGameVersion(entry));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nav_page_from_str_and_as_str() {
        assert_eq!(NavPage::default(), NavPage::Settings);
        assert_eq!(NavPage::Settings.as_str(), "settings");
        assert_eq!(NavPage::Mods.as_str(), "mods");
        assert_eq!(NavPage::Modify.as_str(), "modify");

        assert_eq!("settings".parse::<NavPage>(), Ok(NavPage::Settings));
        assert_eq!("mods".parse::<NavPage>(), Ok(NavPage::Mods));
        assert_eq!("modify".parse::<NavPage>(), Ok(NavPage::Modify));
        assert_eq!("unknown".parse::<NavPage>(), Err(()));
        assert_eq!("Mods".parse::<NavPage>(), Err(()));
        assert_eq!("Modify".parse::<NavPage>(), Err(()));
        assert_eq!("".parse::<NavPage>(), Err(()));
    }

    #[test]
    fn test_detail_view_default_and_as_str() {
        assert_eq!(DetailView::default(), DetailView::Detail);
        assert_eq!(DetailView::Detail.as_str(), "detail");
        assert_eq!(DetailView::LoaderSelect.as_str(), "loader_select");
        assert_eq!(DetailView::VersionSelect.as_str(), "version_select");
    }
}
