// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craftport_core::{Instance, LauncherConfig, ModLoader};
use craftport_minecraft::VersionEntry;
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
    SetGameVersion(Box<VersionEntry>),
    OpenLoaderClicked(ModLoader),
    ClearLoader,
    ApplyClicked,
    ReloadFiles,
    Refresh,
}

#[derive(Debug, Clone)]
pub enum ModifyOutput {
    OpenLoader {
        loader: ModLoader,
        game_version: String,
    },
    OpenVersionSelect,
    Apply(ModifyInstanceRequest),
    CanApplyChanged(bool),
}

pub struct ModifyPage {
    instance_id: String,
    original_game_version: String,
    selected_version_entry: Option<VersionEntry>,
    original_loader: ModLoader,
    original_loader_version: Option<String>,
    selected_loader: ModLoader,
    selected_loader_version: Option<String>,
    is_modpack: bool,
    has_mods: bool,
    has_saves: bool,
    saves_dir: Option<PathBuf>,
    mods_dir: Option<PathBuf>,
}

impl ModifyPage {
    fn has_changes(&self) -> bool {
        self.game_version_changed()
            || self.selected_loader != self.original_loader
            || self.selected_loader_version != self.original_loader_version
    }

    fn can_apply(&self) -> bool {
        !self.instance_id.is_empty()
            && self.has_changes()
            && (self.selected_loader == ModLoader::Vanilla
                || self.selected_loader_version.is_some())
    }

    fn show_mods_incompat_warning(&self) -> bool {
        self.has_mods
            && (self.game_version_changed() || self.selected_loader != self.original_loader)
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

    fn effective_game_version(&self) -> &str {
        self.selected_version_entry
            .as_ref()
            .map_or(self.original_game_version.as_str(), |e| e.id.as_str())
    }

    fn game_version_changed(&self) -> bool {
        self.selected_version_entry
            .as_ref()
            .is_some_and(|e| e.id != self.original_game_version)
    }

    fn has_saves_in(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_dir()))
    }

    fn show_saves_warning(&self) -> bool {
        self.has_saves && self.game_version_changed()
    }

    fn show_loader_cleared_warning(&self) -> bool {
        self.game_version_changed()
            && self.original_loader != ModLoader::Vanilla
            && self.selected_loader == ModLoader::Vanilla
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
                    set_activatable: true,
                    #[watch]
                    set_title: &t!("instances-create-settings-game-version", "Game Version"),
                    #[watch]
                    set_subtitle: model.effective_game_version(),
                    connect_activated[sender] => move |_| {
                        let _ = sender.output(ModifyOutput::OpenVersionSelect);
                    },
                    add_suffix = &gtk::Image::from_icon_name("go-next-symbolic"),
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
                    connect_activated => ModifyInput::OpenLoaderClicked(ModLoader::Fabric),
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
                    connect_activated => ModifyInput::OpenLoaderClicked(ModLoader::NeoForge),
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
                    connect_activated => ModifyInput::OpenLoaderClicked(ModLoader::Forge),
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
                    connect_activated => ModifyInput::OpenLoaderClicked(ModLoader::Quilt),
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
                set_visible: model.is_modpack
                    || model.show_mods_incompat_warning()
                    || model.show_saves_warning()
                    || model.show_loader_cleared_warning(),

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
                        "Installed mods will not be deleted, but changing the game version or mod loader may cause crashes or prevent them from loading."
                    ),
                    add_prefix = &gtk::Image {
                        set_icon_name: Some("dialog-warning-symbolic"),
                        add_css_class: "warning",
                    },
                },

                adw::ActionRow {
                    #[watch]
                    set_visible: model.show_saves_warning(),
                    #[watch]
                    set_title: &t!(
                        "instance-modify-warning-saves-title",
                        "Existing Worlds May Be Affected"
                    ),
                    #[watch]
                    set_subtitle: &t!(
                        "instance-modify-warning-saves-subtitle",
                        "Changing the game version, especially downgrading, can corrupt existing worlds. Back up your saves before applying."
                    ),
                    add_prefix = &gtk::Image {
                        set_icon_name: Some("dialog-warning-symbolic"),
                        add_css_class: "warning",
                    },
                },

                adw::ActionRow {
                    #[watch]
                    set_visible: model.show_loader_cleared_warning(),
                    #[watch]
                    set_title: &t!(
                        "instance-modify-warning-loader-cleared-title",
                        "Mod Loader Cleared"
                    ),
                    #[watch]
                    set_subtitle: &t!(
                        "instance-modify-warning-loader-cleared-subtitle",
                        "Changing the game version cleared the previous mod loader. Select a compatible loader for the new version if needed."
                    ),
                    add_prefix = &gtk::Image {
                        set_icon_name: Some("dialog-information-symbolic"),
                        add_css_class: "accent",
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
            original_game_version: String::new(),
            selected_version_entry: None,
            original_loader: ModLoader::Vanilla,
            original_loader_version: None,
            selected_loader: ModLoader::Vanilla,
            selected_loader_version: None,
            is_modpack: false,
            has_mods: false,
            has_saves: false,
            saves_dir: None,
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
                self.original_game_version = instance.config.game_version.clone();
                self.selected_version_entry = None;
                self.original_loader = loader;
                self.original_loader_version = loader_version.clone();
                self.selected_loader = loader;
                self.selected_loader_version = loader_version;
                self.is_modpack = instance.config.is_modpack;
                self.mods_dir = Some(instance.mods_dir());
                self.saves_dir = Some(instance.saves_dir());
                self.has_mods = self.mods_dir.as_deref().is_some_and(|dir| {
                    craftport_core::mods::list_mods(dir).is_ok_and(|m| !m.is_empty())
                });
                self.has_saves = self.saves_dir.as_deref().is_some_and(Self::has_saves_in);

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
                    game_version: self
                        .selected_version_entry
                        .clone()
                        .filter(|e| e.id != self.original_game_version),
                    mod_loader: self.selected_loader,
                    mod_loader_version: self.selected_loader_version.clone(),
                }));
            }
            ModifyInput::ReloadFiles => {
                self.has_mods = self.mods_dir.as_deref().is_some_and(|dir| {
                    craftport_core::mods::list_mods(dir).is_ok_and(|m| !m.is_empty())
                });
                self.has_saves = self.saves_dir.as_deref().is_some_and(Self::has_saves_in);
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
                let new_game_version = instance.config.game_version.clone();

                self.is_modpack = instance.config.is_modpack;

                if new_loader != self.original_loader
                    || new_version != self.original_loader_version
                    || new_game_version != self.original_game_version
                {
                    let had_changes = self.has_changes();
                    self.original_game_version = new_game_version;
                    self.original_loader = new_loader;
                    self.original_loader_version = new_version.clone();

                    // Indicates the user hasn't made any modifications and is only viewing; update to the latest results.
                    if !had_changes {
                        self.selected_version_entry = None;
                        self.selected_loader = new_loader;
                        self.selected_loader_version = new_version;
                    } else if !self.game_version_changed() {
                        self.selected_version_entry = None;
                    }

                    let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
                }
            }
            ModifyInput::OpenLoaderClicked(loader) => {
                let _ = sender.output(ModifyOutput::OpenLoader {
                    loader,
                    game_version: self.effective_game_version().to_string(),
                });
            }
            ModifyInput::SetGameVersion(entry) => {
                if entry.id == self.effective_game_version() {
                    return;
                }
                if entry.id == self.original_game_version {
                    self.selected_version_entry = None;
                    self.selected_loader = self.original_loader;
                    self.selected_loader_version = self.original_loader_version.clone();
                } else {
                    self.selected_version_entry = Some(*entry);
                    // Remove mod loader directly to prevent incompatibility
                    self.selected_loader = ModLoader::Vanilla;
                    self.selected_loader_version = None;
                }
                let _ = sender.output(ModifyOutput::CanApplyChanged(self.can_apply()));
            }
            ModifyInput::Refresh => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::fs::TempDirGuard;
    use parking_lot::Mutex;

    fn make_page() -> ModifyPage {
        ModifyPage {
            instance_id: "inst-1".to_string(),
            original_game_version: "1.21.1".to_string(),
            selected_version_entry: None,
            original_loader: ModLoader::Fabric,
            original_loader_version: Some("0.16.10".to_string()),
            selected_loader: ModLoader::Fabric,
            selected_loader_version: Some("0.16.10".to_string()),
            is_modpack: false,
            has_mods: false,
            has_saves: false,
            saves_dir: None,
            mods_dir: None,
        }
    }

    #[test]
    fn test_modify_page_state_helpers() {
        let mut page = make_page();

        // No change initially -> cannot apply, no incompat warning
        assert!(!page.has_changes());
        assert!(!page.can_apply());
        assert!(!page.show_mods_incompat_warning());

        // Same loader, different version -> can apply, no incompat warning even with mods
        page.has_mods = true;
        page.selected_loader_version = Some("0.16.11".to_string());
        assert!(page.has_changes());
        assert!(page.can_apply());
        assert!(!page.show_mods_incompat_warning());

        // Non-vanilla loader with missing version -> cannot apply
        page.selected_loader_version = None;
        assert!(page.has_changes());
        assert!(!page.can_apply());

        // Switching to Vanilla (clearing loader) -> can apply, shows mods incompat warning
        page.selected_loader = ModLoader::Vanilla;
        page.selected_loader_version = None;
        assert!(page.has_changes());
        assert!(page.can_apply());
        assert!(page.show_mods_incompat_warning());

        // Switching to another loader without mods -> can apply, no mods incompat warning
        page.has_mods = false;
        page.selected_loader = ModLoader::NeoForge;
        page.selected_loader_version = Some("21.1.72".to_string());
        assert!(page.has_changes());
        assert!(page.can_apply());
        assert!(!page.show_mods_incompat_warning());

        // Empty instance_id -> cannot apply even with valid changes
        page.instance_id.clear();
        assert!(!page.can_apply());

        // Loader compatibility & subtitle delegation
        assert!(page.is_loader_compatible(ModLoader::NeoForge));
        assert!(!page.is_loader_compatible(ModLoader::Fabric));
        assert_eq!(page.loader_subtitle(ModLoader::NeoForge), "21.1.72");
        assert!(page.loader_subtitle(ModLoader::Fabric).contains("Fabric"));
        assert!(page.loader_subtitle(ModLoader::Fabric).contains("NeoForge"));
    }

    fn make_version_entry(id: &str) -> VersionEntry {
        VersionEntry {
            id: id.to_string(),
            version_type: craftport_minecraft::VersionType::Release,
            url: format!("https://example.com/{id}.json"),
            time: String::new(),
            release_time: String::new(),
            sha1: String::new(),
            compliance_level: 1,
        }
    }

    #[test]
    fn test_modify_page_game_version_and_warning_helpers() {
        let mut page = make_page();

        // Initially unchanged
        assert_eq!(page.effective_game_version(), "1.21.1");
        assert!(!page.game_version_changed());
        assert!(!page.show_saves_warning());
        assert!(!page.show_loader_cleared_warning());

        // Selecting an entry matching original_game_version does not count as changed
        page.selected_version_entry = Some(make_version_entry("1.21.1"));
        assert_eq!(page.effective_game_version(), "1.21.1");
        assert!(!page.game_version_changed());
        assert!(!page.has_changes());
        assert!(!page.can_apply());

        // Selecting a different game version with loader cleared to Vanilla
        page.selected_version_entry = Some(make_version_entry("1.20.4"));
        page.selected_loader = ModLoader::Vanilla;
        page.selected_loader_version = None;
        page.has_mods = true;
        page.has_saves = true;
        assert_eq!(page.effective_game_version(), "1.20.4");
        assert!(page.game_version_changed());
        assert!(page.has_changes());
        assert!(page.can_apply());
        assert!(page.show_mods_incompat_warning());
        assert!(page.show_saves_warning());
        assert!(page.show_loader_cleared_warning());

        // Selecting a compatible loader for the new version dismisses loader-cleared warning
        // while keeping saves and mods incompatibility warnings active
        page.selected_loader = ModLoader::Fabric;
        page.selected_loader_version = Some("0.15.11".to_string());
        assert!(page.can_apply());
        assert!(!page.show_loader_cleared_warning());
        assert!(page.show_saves_warning());
        assert!(page.show_mods_incompat_warning());

        // Vanilla instance changing game version never shows loader-cleared warning,
        // but still shows mods warning if mods exist
        page.original_loader = ModLoader::Vanilla;
        page.original_loader_version = None;
        page.selected_loader = ModLoader::Vanilla;
        page.selected_loader_version = None;
        assert!(!page.show_loader_cleared_warning());
        assert!(page.show_mods_incompat_warning());
        assert!(page.show_saves_warning());

        // Without saves or mods, those warnings stay hidden
        page.has_mods = false;
        page.has_saves = false;
        assert!(!page.show_mods_incompat_warning());
        assert!(!page.show_saves_warning());

        // has_saves_in checks nonexistent dir, empty dir, regular files, world dirs, and symlinked world dirs
        let temp = TempDirGuard::create_in_temp("modify_has_saves_in")
            .expect("failed to create temp test dir");
        let saves_dir = temp.path().join("saves");
        assert!(!ModifyPage::has_saves_in(&saves_dir));

        std::fs::create_dir_all(&saves_dir).expect("create empty saves dir");
        assert!(!ModifyPage::has_saves_in(&saves_dir));

        std::fs::write(saves_dir.join("readme.txt"), b"not a world").expect("write regular file");
        assert!(!ModifyPage::has_saves_in(&saves_dir));

        let world_dir = saves_dir.join("My World");
        std::fs::create_dir_all(&world_dir).expect("create world dir");
        assert!(ModifyPage::has_saves_in(&saves_dir));

        std::fs::remove_dir_all(&world_dir).expect("remove world dir");
        assert!(!ModifyPage::has_saves_in(&saves_dir));

        let external_world = temp.path().join("external_world");
        std::fs::create_dir_all(&external_world).expect("create external world dir");
        std::os::unix::fs::symlink(&external_world, saves_dir.join("Linked World"))
            .expect("create symlink to external world dir");
        assert!(ModifyPage::has_saves_in(&saves_dir));
    }

    fn run_in_gtk_subprocess(test_name: &str, guard_env: &str) -> bool {
        if std::env::var_os(guard_env).is_some() {
            return false;
        }

        let _gtk_lock = craftport_common::test_util::GTK_LOCK.lock();
        let exe = std::env::current_exe().expect("failed to resolve current test executable");
        let output = std::process::Command::new(exe)
            .env(guard_env, "1")
            .args(["--exact", test_name, "--test-threads=1", "--nocapture"])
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
            "expected isolated subprocess to execute '{test_name}', got stdout:\n{stdout}",
        );

        true
    }

    fn pump_main_context() {
        let ctx = gtk::glib::MainContext::default();
        while ctx.pending() {
            ctx.iteration(false);
        }
    }

    #[test]
    fn test_modify_page_update_lifecycle() {
        if run_in_gtk_subprocess(
            "pages::instance_detail::modify::tests::test_modify_page_update_lifecycle",
            "CRAFTPORT_MODIFY_GTK_TEST_CHILD",
        ) {
            return;
        }

        gtk::init().expect("gtk::init failed in isolated test subprocess");
        adw::init().expect("adw::init failed in isolated test subprocess");

        let temp = TempDirGuard::create_in_temp("modify_page_update")
            .expect("failed to create temp test dir");
        let config = Arc::new(SharedState::new());
        let outputs: Arc<Mutex<Vec<ModifyOutput>>> = Arc::new(Mutex::new(Vec::new()));
        let outputs_cb = Arc::clone(&outputs);
        let (sink_tx, _sink_rx) = relm4::channel::<()>();

        let controller =
            ModifyPage::builder()
                .launch(ModifyInit { config })
                .forward(&sink_tx, move |msg| {
                    outputs_cb.lock().push(msg);
                });

        // 1. Open normalizes dirty Vanilla mod_loader_version and scans mods/
        let mut inst = Instance::new("inst_alpha", "Alpha", "1.21.1", temp.path())
            .expect("should construct instance");
        inst.config.mod_loader = ModLoader::Vanilla;
        inst.config.mod_loader_version = Some("stale-version".to_string());
        inst.config.is_modpack = true;
        std::fs::create_dir_all(inst.mods_dir()).expect("create mods dir");

        controller.emit(ModifyInput::Open(Box::new(inst.clone())));
        pump_main_context();

        {
            let model = controller.model();
            assert_eq!(model.instance_id, "inst_alpha");
            assert_eq!(model.original_loader, ModLoader::Vanilla);
            assert_eq!(model.original_loader_version, None);
            assert_eq!(model.selected_loader, ModLoader::Vanilla);
            assert_eq!(model.selected_loader_version, None);
            assert!(model.is_modpack);
            assert!(!model.has_mods);
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // ApplyClicked while can_apply == false emits nothing
        controller.emit(ModifyInput::ApplyClicked);
        pump_main_context();
        assert!(outputs.lock().is_empty());

        // 2. SetLoader with whitespace-only version normalizes to Vanilla
        controller.emit(ModifyInput::SetLoader(
            ModLoader::Fabric,
            Some("   ".to_string()),
        ));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.selected_loader, ModLoader::Vanilla);
            assert_eq!(model.selected_loader_version, None);
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // 3. SetLoader with valid version enables Apply and ApplyClicked emits ModifyInstanceRequest
        controller.emit(ModifyInput::SetLoader(
            ModLoader::Fabric,
            Some("0.16.10".to_string()),
        ));
        pump_main_context();
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(true)]
        ));

        controller.emit(ModifyInput::ApplyClicked);
        pump_main_context();
        let emitted = outputs.lock().drain(..).collect::<Vec<_>>();
        assert_eq!(emitted.len(), 1);
        match &emitted[0] {
            ModifyOutput::Apply(req) => {
                assert_eq!(req.instance_id, "inst_alpha");
                assert!(req.game_version.is_none());
                assert_eq!(req.mod_loader, ModLoader::Fabric);
                assert_eq!(req.mod_loader_version.as_deref(), Some("0.16.10"));
            }
            other => panic!("expected ModifyOutput::Apply, got {other:?}"),
        }

        // 4. ReloadFiles updates has_mods and has_saves without clobbering user draft
        let mod_file = inst.mods_dir().join("example.jar");
        std::fs::write(&mod_file, b"fake jar").expect("write mod jar");
        std::fs::create_dir_all(inst.saves_dir()).expect("create saves dir");
        std::fs::write(inst.saves_dir().join("notes.txt"), b"not a world")
            .expect("write non-dir file in saves");
        controller.emit(ModifyInput::ReloadFiles);
        pump_main_context();
        {
            let model = controller.model();
            assert!(model.has_mods);
            assert!(!model.has_saves);
            assert_eq!(model.selected_loader, ModLoader::Fabric);
            assert_eq!(model.selected_loader_version.as_deref(), Some("0.16.10"));
        }

        let world_dir = inst.saves_dir().join("Survival");
        std::fs::create_dir_all(&world_dir).expect("create world dir");
        std::fs::remove_file(&mod_file).expect("remove mod jar");
        controller.emit(ModifyInput::ReloadFiles);
        pump_main_context();
        {
            let model = controller.model();
            assert!(!model.has_mods);
            assert!(model.has_saves);
        }

        std::fs::remove_dir_all(&world_dir).expect("remove world dir");
        controller.emit(ModifyInput::ReloadFiles);
        pump_main_context();
        assert!(!controller.model().has_saves);

        // 5. SyncInstance ignores unrelated instances
        let mut other = Instance::new("inst_beta", "Beta", "1.20.4", temp.path())
            .expect("should construct other instance");
        other.config.mod_loader = ModLoader::Forge;
        other.config.mod_loader_version = Some("1.20.4-49.0.0".to_string());
        controller.emit(ModifyInput::SyncInstance(Box::new(other)));
        pump_main_context();
        assert_eq!(controller.model().original_loader, ModLoader::Vanilla);
        assert!(outputs.lock().is_empty());

        // 6. SyncInstance with unchanged loader preserves draft and emits nothing
        inst.config.name = "Renamed Alpha".to_string();
        controller.emit(ModifyInput::SyncInstance(Box::new(inst.clone())));
        pump_main_context();
        assert_eq!(controller.model().selected_loader, ModLoader::Fabric);
        assert!(outputs.lock().is_empty());

        // 7. SyncInstance when background modify matches user's draft updates original and disables Apply
        inst.config.mod_loader = ModLoader::Fabric;
        inst.config.mod_loader_version = Some("0.16.10".to_string());
        controller.emit(ModifyInput::SyncInstance(Box::new(inst.clone())));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.original_loader, ModLoader::Fabric);
            assert_eq!(model.original_loader_version.as_deref(), Some("0.16.10"));
            assert_eq!(model.selected_loader, ModLoader::Fabric);
            assert_eq!(model.selected_loader_version.as_deref(), Some("0.16.10"));
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // 8. SyncInstance when user has NO draft advances both original and selected to new loader
        inst.config.mod_loader = ModLoader::Quilt;
        inst.config.mod_loader_version = Some("0.26.4".to_string());
        controller.emit(ModifyInput::SyncInstance(Box::new(inst.clone())));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.original_loader, ModLoader::Quilt);
            assert_eq!(model.original_loader_version.as_deref(), Some("0.26.4"));
            assert_eq!(model.selected_loader, ModLoader::Quilt);
            assert_eq!(model.selected_loader_version.as_deref(), Some("0.26.4"));
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // 9. ClearLoader sets Vanilla + None and enables Apply; SyncInstance while draft exists keeps draft
        controller.emit(ModifyInput::ClearLoader);
        pump_main_context();
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(true)]
        ));

        inst.config.mod_loader = ModLoader::NeoForge;
        inst.config.mod_loader_version = Some("21.1.72".to_string());
        controller.emit(ModifyInput::SyncInstance(Box::new(inst.clone())));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.original_loader, ModLoader::NeoForge);
            assert_eq!(model.original_loader_version.as_deref(), Some("21.1.72"));
            assert_eq!(model.selected_loader, ModLoader::Vanilla);
            assert_eq!(model.selected_loader_version, None);
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(true)]
        ));

        // 10. SetGameVersion switches game version, clears loader, forwards new game_version on
        // OpenLoaderClicked & ApplyClicked, and ignores duplicate selection of the same version
        let entry_1204 = make_version_entry("1.20.4");
        controller.emit(ModifyInput::SetGameVersion(Box::new(entry_1204.clone())));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.effective_game_version(), "1.20.4");
            assert!(model.game_version_changed());
            assert_eq!(model.selected_loader, ModLoader::Vanilla);
            assert_eq!(model.selected_loader_version, None);
            assert!(model.show_loader_cleared_warning());
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(true)]
        ));

        // Selecting the already-effective version is a no-op
        controller.emit(ModifyInput::SetGameVersion(Box::new(entry_1204.clone())));
        pump_main_context();
        assert!(outputs.lock().is_empty());

        // OpenLoaderClicked forwards the newly selected effective game version
        controller.emit(ModifyInput::OpenLoaderClicked(ModLoader::Fabric));
        pump_main_context();
        let emitted = outputs.lock().drain(..).collect::<Vec<_>>();
        assert_eq!(emitted.len(), 1);
        match &emitted[0] {
            ModifyOutput::OpenLoader {
                loader,
                game_version,
            } => {
                assert_eq!(*loader, ModLoader::Fabric);
                assert_eq!(game_version, "1.20.4");
            }
            other => panic!("expected ModifyOutput::OpenLoader, got {other:?}"),
        }

        // ApplyClicked carries the new VersionEntry in ModifyInstanceRequest
        controller.emit(ModifyInput::ApplyClicked);
        pump_main_context();
        let emitted = outputs.lock().drain(..).collect::<Vec<_>>();
        assert_eq!(emitted.len(), 1);
        match &emitted[0] {
            ModifyOutput::Apply(req) => {
                assert_eq!(req.instance_id, "inst_alpha");
                assert_eq!(
                    req.game_version.as_ref().map(|e| e.id.as_str()),
                    Some("1.20.4")
                );
                assert_eq!(req.mod_loader, ModLoader::Vanilla);
                assert_eq!(req.mod_loader_version, None);
            }
            other => panic!("expected ModifyOutput::Apply, got {other:?}"),
        }

        // 11. Selecting a loader on 1.20.4 then switching back to original 1.21.1 restores
        // original_loader and original_loader_version and disables Apply
        controller.emit(ModifyInput::SetLoader(
            ModLoader::Fabric,
            Some("0.15.11".to_string()),
        ));
        pump_main_context();
        let _ = outputs.lock().drain(..);

        controller.emit(ModifyInput::SetGameVersion(Box::new(make_version_entry(
            "1.21.1",
        ))));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.effective_game_version(), "1.21.1");
            assert!(!model.game_version_changed());
            assert!(model.selected_version_entry.is_none());
            assert_eq!(model.selected_loader, ModLoader::NeoForge);
            assert_eq!(model.selected_loader_version.as_deref(), Some("21.1.72"));
            assert!(!model.show_loader_cleared_warning());
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // 12. SyncInstance updates original_game_version when no draft exists
        inst.config.game_version = "1.21.4".to_string();
        inst.config.mod_loader = ModLoader::Vanilla;
        inst.config.mod_loader_version = None;
        controller.emit(ModifyInput::SyncInstance(Box::new(inst.clone())));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.original_game_version, "1.21.4");
            assert_eq!(model.effective_game_version(), "1.21.4");
            assert!(model.selected_version_entry.is_none());
            assert_eq!(model.selected_loader, ModLoader::Vanilla);
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));

        // 13. SyncInstance clears selected_version_entry once background modify catches up to draft
        controller.emit(ModifyInput::SetGameVersion(Box::new(make_version_entry(
            "1.20.4",
        ))));
        pump_main_context();
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(true)]
        ));

        inst.config.game_version = "1.20.4".to_string();
        controller.emit(ModifyInput::SyncInstance(Box::new(inst)));
        pump_main_context();
        {
            let model = controller.model();
            assert_eq!(model.original_game_version, "1.20.4");
            assert!(model.selected_version_entry.is_none());
            assert!(!model.game_version_changed());
        }
        assert!(matches!(
            outputs.lock().drain(..).collect::<Vec<_>>().as_slice(),
            [ModifyOutput::CanApplyChanged(false)]
        ));
    }
}
