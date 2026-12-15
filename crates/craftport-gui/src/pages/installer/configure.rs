// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use craftport_core::manager::InstanceManager;
use libadwaita::prelude::*;

use craftport_core::{InstanceConfig, LauncherConfig, ModLoader};
use relm4::SimpleComponent;
use relm4::{ComponentParts, ComponentSender, SharedState, adw};

use crate::t;

#[derive(Debug, Clone)]
pub enum ConfigureInput {
    SetGameVersion(String),
    SetLoader(ModLoader, Option<String>),
    NameChanged(String),
    IdChanged(String),
    BackClicked,
    CreateClicked,
    Refresh,
}

#[derive(Debug, Clone)]
pub enum ConfigureOutput {
    Back,
    OpenLoader(ModLoader),
    Create {
        id: String,
        name: String,
        loader: ModLoader,
        loader_version: Option<String>,
    },
}

#[derive(Debug, Clone)]

pub struct ConfigureInit {
    pub config: Arc<SharedState<LauncherConfig>>,
    pub mgr: Arc<SharedState<InstanceManager>>,
}

pub struct ConfigurePage {
    mgr: Arc<SharedState<InstanceManager>>,
    game_version: String,
    instance_name: String,
    instance_id: String,
    selected_loader: ModLoader,
    selected_loader_version: Option<String>,
    name_entry: adw::EntryRow,
    id_entry: adw::EntryRow,
}

impl ConfigurePage {
    fn default_name(&self) -> String {
        if self.selected_loader == ModLoader::Vanilla {
            self.game_version.clone()
        } else {
            format!("{}-{}", self.game_version, self.selected_loader.label())
        }
    }

    fn effective_name(&self) -> String {
        let trimmed = self.instance_name.trim();
        if !trimmed.is_empty() {
            trimmed.to_string()
        } else {
            self.default_name()
        }
    }

    fn can_create(&self) -> bool {
        if self.game_version.is_empty() {
            return false;
        }
        if InstanceConfig::validate_instance_name(&self.effective_name()).is_err() {
            return false;
        }
        let id = self.instance_id.trim();
        id.is_empty()
            || InstanceConfig::validate_instance_id(id).is_ok() && !self.mgr.read().is_id_taken(id)
    }

    fn loader_subtitle(&self, loader: ModLoader) -> String {
        if self.selected_loader == loader {
            self.selected_loader_version
                .clone()
                .unwrap_or_else(|| t!("instances-create-none", "None"))
        } else {
            if self.is_loader_compatible(loader) {
                t!("instances-create-none", "None")
            } else {
                t!(
                    "instances-create-loader-incompatible",
                    "{candidate} is incompatible with {selected}",
                    candidate = loader.label(),
                    selected = &self.selected_loader.label()
                )
            }
        }
    }

    fn update_id_entry_style(&self) {
        let id = self.instance_id.trim();
        let is_invalid = !id.is_empty()
            && (InstanceConfig::validate_instance_id(id).is_err()
                || self.mgr.read().is_id_taken(id));

        if is_invalid {
            self.id_entry.add_css_class("error");
        } else {
            self.id_entry.remove_css_class("error");
        }
    }

    fn is_loader_compatible(&self, loader: ModLoader) -> bool {
        (self.selected_loader == loader) || (self.selected_loader == ModLoader::Vanilla)
    }
}

#[relm4::component(pub)]
impl SimpleComponent for ConfigurePage {
    type Init = ConfigureInit;
    type Input = ConfigureInput;
    type Output = ConfigureOutput;

    view! {
        #[root]
        adw::ToolbarView {

            add_top_bar = &adw::HeaderBar {

                #[wrap(Some)]
                set_title_widget = &adw::WindowTitle {
                    #[watch]
                    set_title: &t!("installer-toolbar-title", "Installer"),
                },

                pack_start = &gtk::Button {
                    connect_clicked => ConfigureInput::BackClicked,
                    adw::ButtonContent {
                        set_icon_name: "go-previous-symbolic",
                        #[watch]
                        set_label: &t!("instances-create-button-back", "Back"),
                    },
                },

                pack_end = &gtk::Button {
                    add_css_class: "suggested-action",
                    #[watch]
                    set_sensitive: model.can_create(),
                    connect_clicked => ConfigureInput::CreateClicked,
                    #[watch]
                    set_label: &t!("instances-create-button-create", "Start Install"),

                },
            },
            #[wrap(Some)]
            set_content =  &adw::PreferencesPage {
                // Base settings group
                adw::PreferencesGroup {
                    #[watch]
                    set_title: &t!("instances-create-settings-title", "Instance Settings"),

                    #[local_ref]
                    name_entry -> adw::EntryRow {
                        #[watch]
                        set_title: &t!("instances-create-settings-instance-name", "Instance Name"),
                        connect_changed[sender] => move |entry| {
                            sender.input(ConfigureInput::NameChanged(entry.text().to_string()));
                        },
                    },

                    adw::ActionRow {
                        #[watch]
                        set_title: &t!("instances-create-settings-game-version", "Game Version"),
                        #[watch]
                        set_subtitle: &model.game_version,
                    },
                },

                // Mod Loader settings group
                adw::PreferencesGroup {
                    #[watch]
                    set_title: &t!("instances-create-settings-loader-title","Mod Loader"),

                    adw::ActionRow {
                        // No translation needed
                        set_title: "Fabric",

                        #[watch]
                        set_subtitle: &model.loader_subtitle(ModLoader::Fabric),
                        #[watch]
                        set_activatable: model.is_loader_compatible(ModLoader::Fabric),

                        connect_activated[sender] => move |_| {
                            let _ = sender.output(ConfigureOutput::OpenLoader(ModLoader::Fabric));
                        },
                        add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),

                    },

                    adw::ActionRow {
                        // No translation needed
                        set_title: "NeoForge",

                        #[watch]
                        set_subtitle: &model.loader_subtitle(ModLoader::NeoForge),
                        #[watch]
                        set_activatable: model.is_loader_compatible(ModLoader::NeoForge),

                        connect_activated[sender] => move |_| {
                            let _ = sender.output(ConfigureOutput::OpenLoader(ModLoader::NeoForge));
                        },
                        add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                    },

                    adw::ActionRow {
                        // No translation needed
                        set_title: "Forge",

                        #[watch]
                        set_subtitle: &model.loader_subtitle(ModLoader::Forge),
                        #[watch]
                        set_activatable: model.is_loader_compatible(ModLoader::Forge),

                        connect_activated[sender] => move |_| {
                            let _ = sender.output(ConfigureOutput::OpenLoader(ModLoader::Forge));
                        },
                        add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
                    },

                    adw::ActionRow {
                        // No translation needed
                        set_title: "Quilt",

                        #[watch]
                        set_subtitle: &model.loader_subtitle(ModLoader::Quilt),
                        #[watch]
                        set_activatable: model.is_loader_compatible(ModLoader::Quilt),

                        connect_activated[sender] => move |_| {
                            let _ = sender.output(ConfigureOutput::OpenLoader(ModLoader::Quilt));
                        },
                        add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),

                    },

                },

               adw::PreferencesGroup {
                    adw::ExpanderRow {
                        #[watch]
                        set_title: &t!("instances-create-settings-advanced", "Advanced"),

                        #[local_ref]
                        add_row = id_entry -> adw::EntryRow {
                            #[watch]
                            set_title: &t!(
                                "instances-create-settings-instance-id",
                                "Instance ID (leave blank to auto-generate)"
                            ),
                            connect_changed[sender] => move |entry| {
                                sender.input(ConfigureInput::IdChanged(entry.text().to_string()));
                            },
                        },
                    },
                },
            }
        },
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: relm4::prelude::ComponentSender<Self>,
    ) -> relm4::prelude::ComponentParts<Self> {
        init.config
            .subscribe(sender.input_sender(), |_| ConfigureInput::Refresh);

        let model = ConfigurePage {
            mgr: init.mgr,
            game_version: String::new(),
            instance_name: String::new(),
            instance_id: String::new(),
            selected_loader: ModLoader::Vanilla,
            selected_loader_version: None,
            name_entry: adw::EntryRow::new(),
            id_entry: adw::EntryRow::new(),
        };

        let name_entry = &model.name_entry;

        let id_entry = &model.id_entry;

        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            ConfigureInput::BackClicked => {
                let _ = sender.output(ConfigureOutput::Back);
            }
            ConfigureInput::CreateClicked => {
                let name = self.effective_name();
                let id = if self.instance_id.trim().is_empty() {
                    let mgr = self.mgr.read();
                    InstanceConfig::generate_instance_id(&name, &self.default_name(), |candidate| {
                        mgr.is_id_taken(candidate)
                    })
                } else {
                    self.instance_id.trim().to_string()
                };

                let _ = sender.output(ConfigureOutput::Create {
                    id,
                    name,
                    loader: self.selected_loader,
                    loader_version: self.selected_loader_version.clone(),
                });
            }
            ConfigureInput::NameChanged(name) => {
                self.instance_name = name;
            }
            ConfigureInput::IdChanged(id) => {
                self.instance_id = id;
                self.update_id_entry_style();
            }
            ConfigureInput::Refresh => {}
            ConfigureInput::SetGameVersion(version) => {
                self.game_version = version;
                self.instance_name.clear();
                self.instance_id.clear();
                self.selected_loader = ModLoader::Vanilla;
                self.selected_loader_version = None;
                self.name_entry.set_text(&self.default_name());
                self.id_entry.set_text("");
                self.update_id_entry_style();
            }
            ConfigureInput::SetLoader(loader, version) => {
                let prev_default = self.default_name();
                let should_sync_name =
                    self.instance_name.trim().is_empty() || self.instance_name == prev_default;

                self.selected_loader = loader;
                self.selected_loader_version = version;

                if should_sync_name {
                    let next_default = self.default_name();
                    self.instance_name = next_default.clone();
                    self.name_entry.set_text(&next_default);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn test_configure_page_logic() {
        // Isolate GTK initialization in a single-test subprocess so it does not
        // collide with other tests calling `gtk::init()` on different libtest threads.
        if std::env::var_os("CRAFTPORT_CONFIGURE_GTK_TEST_CHILD").is_none() {
            let exe = std::env::current_exe().expect("failed to resolve current test executable");
            let output = std::process::Command::new(exe)
                .env("CRAFTPORT_CONFIGURE_GTK_TEST_CHILD", "1")
                .args([
                    "--exact",
                    "pages::installer::configure::tests::test_configure_page_logic",
                    "--test-threads=1",
                    "--nocapture",
                ])
                .output()
                .expect("failed to spawn isolated GTK test subprocess");

            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "isolated GTK test subprocess failed (status: {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status,
            );
            assert!(
                stdout.contains("1 passed;"),
                "expected isolated subprocess to execute test_configure_page_logic, got stdout:\n{stdout}",
            );
            return;
        }

        gtk::init().expect("gtk::init failed in isolated test subprocess");

        let mgr = Arc::new(SharedState::<InstanceManager>::new());
        {
            let mut guard = mgr.write();
            guard.versions_dir = PathBuf::from("/nonexistent/craftport-configure-test");
            guard.instances.push(
                craftport_core::Instance::new(
                    "taken-id",
                    "Taken",
                    "1.21.1",
                    Path::new("/nonexistent/craftport-configure-test"),
                )
                .expect("failed to create test instance"),
            );
        }

        let mut page = ConfigurePage {
            mgr,
            game_version: String::new(),
            instance_name: String::new(),
            instance_id: String::new(),
            selected_loader: ModLoader::Vanilla,
            selected_loader_version: None,
            name_entry: adw::EntryRow::new(),
            id_entry: adw::EntryRow::new(),
        };

        // 1. effective_name tests
        page.game_version = "1.21.1".to_string();

        page.instance_name = "  My Custom Instance  ".to_string();
        assert_eq!(page.effective_name(), "My Custom Instance");

        page.instance_name = "   ".to_string();
        page.selected_loader = ModLoader::Vanilla;
        assert_eq!(page.effective_name(), "1.21.1");

        page.selected_loader = ModLoader::Fabric;
        assert_eq!(page.effective_name(), "1.21.1-Fabric");

        page.selected_loader = ModLoader::Quilt;
        assert_eq!(page.effective_name(), "1.21.1-Quilt");

        page.selected_loader = ModLoader::Forge;
        assert_eq!(page.effective_name(), "1.21.1-Forge");

        page.selected_loader = ModLoader::NeoForge;
        assert_eq!(page.effective_name(), "1.21.1-NeoForge");

        // 2. can_create tests (display name rules)
        page.game_version = "".to_string();
        page.instance_name = "valid-name".to_string();
        assert!(!page.can_create());

        page.game_version = "1.21.1".to_string();
        assert!(page.can_create());

        page.instance_name = "   ".to_string();
        assert!(page.can_create());

        page.instance_name = "invalid/name".to_string();
        assert!(page.can_create());

        page.instance_name = "..".to_string();
        assert!(page.can_create());

        page.instance_name = "我的世界".to_string();
        assert!(page.can_create());

        page.instance_name = "bad\nname".to_string();
        assert!(!page.can_create());

        page.instance_name = "a".repeat(181);
        assert!(!page.can_create());

        // 3. custom instance_id validation and entry styling
        page.instance_name = "My Pack".to_string();
        page.instance_id = "   ".to_string();
        page.update_id_entry_style();
        assert!(page.can_create());
        assert!(!page.id_entry.has_css_class("error"));

        page.instance_id = "custom-id_1.21".to_string();
        page.update_id_entry_style();
        assert!(page.can_create());
        assert!(!page.id_entry.has_css_class("error"));

        page.instance_id = "bad/id".to_string();
        page.update_id_entry_style();
        assert!(!page.can_create());
        assert!(page.id_entry.has_css_class("error"));

        page.instance_id = "中文id".to_string();
        page.update_id_entry_style();
        assert!(!page.can_create());
        assert!(page.id_entry.has_css_class("error"));

        page.instance_id = "taken-id".to_string();
        page.update_id_entry_style();
        assert!(!page.can_create());
        assert!(page.id_entry.has_css_class("error"));

        page.instance_id.clear();
        page.update_id_entry_style();
        assert!(page.can_create());
        assert!(!page.id_entry.has_css_class("error"));

        // 4. loader compatibility and subtitle tests
        page.selected_loader = ModLoader::Vanilla;
        assert!(page.is_loader_compatible(ModLoader::Fabric));
        assert!(page.is_loader_compatible(ModLoader::Quilt));
        assert!(page.is_loader_compatible(ModLoader::Vanilla));
        assert_eq!(page.loader_subtitle(ModLoader::Fabric), "None");
        assert_eq!(page.loader_subtitle(ModLoader::Quilt), "None");

        page.selected_loader = ModLoader::Fabric;
        page.selected_loader_version = Some("0.16.10".to_string());
        assert!(page.is_loader_compatible(ModLoader::Fabric));
        assert_eq!(page.loader_subtitle(ModLoader::Fabric), "0.16.10");

        assert!(!page.is_loader_compatible(ModLoader::Forge));
        assert!(page.loader_subtitle(ModLoader::Forge).contains("Forge"));
        assert!(page.loader_subtitle(ModLoader::Forge).contains("Fabric"));

        assert!(!page.is_loader_compatible(ModLoader::NeoForge));
        assert!(
            page.loader_subtitle(ModLoader::NeoForge)
                .contains("NeoForge")
        );
        assert!(page.loader_subtitle(ModLoader::NeoForge).contains("Fabric"));

        assert!(!page.is_loader_compatible(ModLoader::Quilt));
        assert!(page.loader_subtitle(ModLoader::Quilt).contains("Quilt"));
        assert!(page.loader_subtitle(ModLoader::Quilt).contains("Fabric"));

        page.selected_loader = ModLoader::NeoForge;
        page.selected_loader_version = Some("21.1.72".to_string());
        assert!(page.is_loader_compatible(ModLoader::NeoForge));
        assert_eq!(page.loader_subtitle(ModLoader::NeoForge), "21.1.72");
        assert!(!page.is_loader_compatible(ModLoader::Forge));

        page.selected_loader = ModLoader::Quilt;
        page.selected_loader_version = Some("0.26.4".to_string());
        assert!(page.is_loader_compatible(ModLoader::Quilt));
        assert_eq!(page.loader_subtitle(ModLoader::Quilt), "0.26.4");
        assert!(!page.is_loader_compatible(ModLoader::Fabric));
        assert!(page.loader_subtitle(ModLoader::Fabric).contains("Fabric"));
        assert!(page.loader_subtitle(ModLoader::Fabric).contains("Quilt"));
    }
}
