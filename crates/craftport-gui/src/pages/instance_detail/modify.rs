// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::Arc;

use craftport_core::{Instance, LauncherConfig, ModLoader};
use gtk::prelude::*;
use libadwaita::prelude::*;
use relm4::ComponentParts;
use relm4::{SharedState, prelude::*};

use crate::install::ModifyInstanceRequest;
use crate::pages::{is_loader_compatible, loader_subtitle};
use crate::t;

pub struct ModifyInit {
    pub config: Arc<SharedState<LauncherConfig>>,
}

#[derive(Debug, Clone)]
pub enum ModifyInput {
    Open(Box<Instance>),
    SyncInstance(Box<Instance>),
    SetLoader(ModLoader, Option<String>),
    ClearLoader,
    ApplyClicked,
    ReloadMods,
    Refresh,
}

#[derive(Debug, Clone)]
pub enum ModifyOutput {
    OpenLoader(ModLoader),
    Apply(ModifyInstanceRequest),
    CanApplyChanged(bool),
}

pub struct ModifyPage {
    instance_id: String,
    game_version: String,
    original_loader: ModLoader,
    original_loader_version: Option<String>,
    selected_loader: ModLoader,
    selected_loader_version: Option<String>,
    is_modpack: bool,
    has_mods: bool,
    mods_dir: Option<PathBuf>,
}

impl ModifyPage {
    fn has_changes(&self) -> bool {
        self.selected_loader != self.original_loader
            || self.selected_loader_version != self.original_loader_version
    }

    fn can_apply(&self) -> bool {
        !self.instance_id.is_empty()
            && self.has_changes()
            && (self.selected_loader == ModLoader::Vanilla
                || self.selected_loader_version.is_some())
    }

    fn show_mods_incompat_warning(&self) -> bool {
        self.has_mods && self.selected_loader != self.original_loader
    }

    fn is_loader_compatible(&self, loader: ModLoader) -> bool {
        is_loader_compatible(self.selected_loader, loader)
    }

    fn loader_subtitle(&self, loader: ModLoader) -> String {
        loader_subtitle(
            self.selected_loader,
            self.selected_loader_version.as_deref(),
            loader,
        )
    }
}

#[relm4::component(pub)]
impl SimpleComponent for ModifyPage {
    type Init = ModifyInit;
    type Input = ModifyInput;
    type Output = ModifyOutput;

    view! {
        #[root]
        adw::PreferencesPage {
            adw::PreferencesGroup {
                #[watch]
                set_title: &t!("instances-create-settings-game-version", "Game Version"),

                adw::ActionRow {
                    add_css_class: "property",
                    #[watch]
                    set_title: &t!("instances-create-settings-game-version", "Game Version"),
                    #[watch]
                    set_subtitle: &model.game_version,
                },

            },

            adw::PreferencesGroup {
                #[watch]
                set_title: &t!("instances-create-settings-loader-title", "Mod Loader"),

                adw::ActionRow {
                    set_title: "Fabric",
                    #[watch]
                    set_subtitle: &model.loader_subtitle(ModLoader::Fabric),
                    #[watch]
                    set_activatable: model.is_loader_compatible(ModLoader::Fabric),
                    connect_activated[sender] => move |_| {
                        let _ = sender.output(ModifyOutput::OpenLoader(ModLoader::Fabric));
                    },
                    add_suffix = &gtk::Button {
                        add_css_class: "flat",
                        set_valign: gtk::Align::Center,
                        set_icon_name: "edit-clear-symbolic",
                        #[watch]
                        set_visible: model.selected_loader == ModLoader::Fabric,
                        #[watch]
                        set_tooltip_text: Some(&t!("instance-modify-clear-loader", "Remove Mod Loader")),
                        connect_clicked => ModifyInput::ClearLoader,
                    },
                    add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                },

                 adw::ActionRow {
                    set_title: "NeoForge",
                    #[watch]
                    set_subtitle: &model.loader_subtitle(ModLoader::NeoForge),
                    #[watch]
                    set_activatable: model.is_loader_compatible(ModLoader::NeoForge),
                    connect_activated[sender] => move |_| {
                        let _ = sender.output(ModifyOutput::OpenLoader(ModLoader::NeoForge));
                    },
                    add_suffix = &gtk::Button {
                        add_css_class: "flat",
                        set_valign: gtk::Align::Center,
                        set_icon_name: "edit-clear-symbolic",
                        #[watch]
                        set_visible: model.selected_loader == ModLoader::NeoForge,
                        #[watch]
                        set_tooltip_text: Some(&t!("instance-modify-clear-loader", "Remove Mod Loader")),
                        connect_clicked => ModifyInput::ClearLoader,
                    },
                    add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                },

                adw::ActionRow {
                    set_title: "Forge",
                    #[watch]
                    set_subtitle: &model.loader_subtitle(ModLoader::Forge),
                    #[watch]
                    set_activatable: model.is_loader_compatible(ModLoader::Forge),
                    connect_activated[sender] => move |_| {
                        let _ = sender.output(ModifyOutput::OpenLoader(ModLoader::Forge));
                    },
                    add_suffix = &gtk::Button {
                        add_css_class: "flat",
                        set_valign: gtk::Align::Center,
                        set_icon_name: "edit-clear-symbolic",
                        #[watch]
                        set_visible: model.selected_loader == ModLoader::Forge,
                        #[watch]
                        set_tooltip_text: Some(&t!("instance-modify-clear-loader", "Remove Mod Loader")),
                        connect_clicked => ModifyInput::ClearLoader,
                    },
                    add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                },

                adw::ActionRow {
                    set_title: "Quilt",
                    #[watch]
                    set_subtitle: &model.loader_subtitle(ModLoader::Quilt),
                    #[watch]
                    set_activatable: model.is_loader_compatible(ModLoader::Quilt),
                    connect_activated[sender] => move |_| {
                        let _ = sender.output(ModifyOutput::OpenLoader(ModLoader::Quilt));
                    },
                    add_suffix = &gtk::Button {
                        add_css_class: "flat",
                        set_valign: gtk::Align::Center,
                        set_icon_name: "edit-clear-symbolic",
                        #[watch]
                        set_visible: model.selected_loader == ModLoader::Quilt,
                        #[watch]
                        set_tooltip_text: Some(&t!("instance-modify-clear-loader", "Remove Mod Loader")),
                        connect_clicked => ModifyInput::ClearLoader,
                    },
                    add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                },

            },

            adw::PreferencesGroup {
                #[watch]
                set_visible: model.is_modpack || model.show_mods_incompat_warning(),

                adw::ActionRow {
                    #[watch]
                    set_visible: model.is_modpack,
                    #[watch]
                    set_title: &t!("instance-modify-warning-modpack-title", "Modpack Instance"),
                    #[watch]
                    set_subtitle: &t!(
                        "instance-modify-warning-modpack-subtitle",
                        "Modifying a modpack's game version or mod loader is not recommended and may break compatibility."
                    ),
                    add_prefix = &gtk::Image {
                        set_icon_name: Some("dialog-warning-symbolic"),
                        add_css_class: "warning",
                    },
                },

                adw::ActionRow {
                    #[watch]
                    set_visible: model.show_mods_incompat_warning(),
                    #[watch]
                    set_title: &t!(
                        "instance-modify-warning-mods-title",
                        "Existing Mods May Be Incompatible"
                    ),
                    #[watch]
                    set_subtitle: &t!(
                        "instance-modify-warning-mods-subtitle",
                        "Installed mods will not be deleted, but switching mod loaders may cause crashes or prevent them from loading."
                    ),
                    add_prefix = &gtk::Image {
                        set_icon_name: Some("dialog-warning-symbolic"),
                        add_css_class: "warning",
                    },
                },
            }


        },
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        init.config
            .subscribe(sender.input_sender(), |_| ModifyInput::Refresh);

        let model = Self {
            instance_id: String::new(),
            game_version: String::new(),
            original_loader: ModLoader::Vanilla,
            original_loader_version: None,
            selected_loader: ModLoader::Vanilla,
            selected_loader_version: None,
            is_modpack: false,
            has_mods: false,
            mods_dir: None,
        };

        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            ModifyInput::Open(instance) => {
                let loader = instance.config.mod_loader;
                let loader_version = match loader {
                    // Normalize on the fly to prevent dirty data pollution
                    ModLoader::Vanilla => None,
                    _ => instance.config.mod_loader_version.clone(),
                };

                self.instance_id = instance.id().to_string();
                self.game_version = instance.config.game_version.clone();
                self.original_loader = loader;
                self.original_loader_version = loader_version.clone();
                self.selected_loader = loader;
                self.selected_loader_version = loader_version;
                self.is_modpack = instance.config.is_modpack;
                self.mods_dir = Some(instance.mods_dir());
                self.has_mods = self.mods_dir.as_deref().is_some_and(|dir| {
                    craftport_core::mods::list_mods(dir).is_ok_and(|m| !m.is_empty())
                });

                let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
            }
            ModifyInput::SetLoader(loader, version) => {
                let version = version.filter(|v| !v.trim().is_empty());
                if loader == ModLoader::Vanilla || version.is_none() {
                    self.selected_loader = ModLoader::Vanilla;
                    self.selected_loader_version = None;
                } else {
                    self.selected_loader = loader;
                    self.selected_loader_version = version;
                }

                let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
            }
            ModifyInput::ClearLoader => {
                self.selected_loader = ModLoader::Vanilla;
                self.selected_loader_version = None;
                let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
            }
            ModifyInput::ApplyClicked => {
                if !self.can_apply() {
                    return;
                }

                let _ = sender.output(ModifyOutput::Apply(ModifyInstanceRequest {
                    instance_id: self.instance_id.clone(),
                    mod_loader: self.selected_loader,
                    mod_loader_version: self.selected_loader_version.clone(),
                }));
            }
            ModifyInput::ReloadMods => {
                self.has_mods = self.mods_dir.as_deref().is_some_and(|dir| {
                    craftport_core::mods::list_mods(dir).is_ok_and(|m| !m.is_empty())
                });
            }
            ModifyInput::SyncInstance(instance) => {
                if instance.id() != self.instance_id {
                    return;
                }

                let new_loader = instance.config.mod_loader;
                let new_version = match new_loader {
                    ModLoader::Vanilla => None,
                    _ => instance.config.mod_loader_version.clone(),
                };

                self.game_version = instance.config.game_version.clone();
                self.is_modpack = instance.config.is_modpack;

                if new_loader != self.original_loader || new_version != self.original_loader_version
                {
                    let had_changes = self.has_changes();
                    self.original_loader = new_loader;
                    self.original_loader_version = new_version.clone();

                    // Indicates the user hasn't made any modifications and is only viewing; update to the latest results.
                    if !had_changes {
                        self.selected_loader = new_loader;
                        self.selected_loader_version = new_version;
                    }

                    let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
                }
            }
            ModifyInput::Refresh => {}
        }
    }
}
