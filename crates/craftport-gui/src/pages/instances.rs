// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

mod grid;
mod list;

use std::sync::Arc;

use craftport_core::manager::InstanceManager;
use craftport_core::{Instance, InstancesViewMode, LauncherConfig, ModLoader};
use craftport_minecraft::VersionType;
use gtk::glib::object::IsA;
use libadwaita::prelude::*;
use parking_lot::Mutex;
use relm4::{ComponentParts, SimpleComponent};
use relm4::{SharedState, prelude::*};
use tracing::error;

use crate::i18n::LocalizeError;
use crate::pages::instances::grid::{GridOutput, GridPage, GridPageInit};
use crate::pages::instances::list::{ListOutput, ListPage, ListPageInit};
use crate::t;

fn instance_icon(instance: &Instance) -> &'static str {
    match instance.config.mod_loader {
        ModLoader::Fabric => "craftport-fabric",
        ModLoader::Forge => "craftport-forge",
        ModLoader::NeoForge => "craftport-neoforge",
        ModLoader::Quilt => "craftport-quilt",
        ModLoader::Vanilla => match instance.config.version_type {
            Some(VersionType::OldAlpha)
            | Some(VersionType::OldBeta)
            | Some(VersionType::Snapshot) => "craftport-dirt",
            Some(VersionType::Release) | None => "craftport-grass-block",
        },
    }
}

fn loader_badge_class(loader: ModLoader) -> Option<&'static str> {
    match loader {
        // Vanilla hides the capsule
        ModLoader::Vanilla => None,
        ModLoader::Fabric => Some("fabric"),
        ModLoader::Forge => Some("forge"),
        ModLoader::NeoForge => Some("neoforge"),
        ModLoader::Quilt => Some("quilt"),
    }
}

fn show_delete_instance_dialog(
    parent: &impl IsA<gtk::Widget>,
    instance_name: &str,
    on_confirm: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::builder()
        .heading(t!("delete-dialog-heading", "Delete Instance"))
        .body(t!(
            "delete-dialog-body",
            "Are you sure you want to delete instance \"{name}\"?",
            name = instance_name
        ))
        .default_response("cancel")
        .close_response("cancel")
        .build();

    dialog.add_response("cancel", &t!("delete-dialog-cancel", "Cancel"));
    dialog.add_response("delete", &t!("delete-dialog-delete", "Delete"));
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);

    dialog.connect_response(Some("delete"), move |_, _| on_confirm());
    dialog.present(Some(parent));
}

enum InstanceMenuAction {
    Launch,
    Remove,
    Export,
}

/// Manual build + closures + `'static` everywhere, all in the name of abstraction.
fn build_instance_menu(
    parent: &(impl IsA<gtk::Widget> + Clone + 'static),
    instance_name: String,
    on_action: impl Fn(InstanceMenuAction) + 'static,
) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.add_css_class("folder-menu");

    let menu_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu_box.set_margin_all(6);

    let on_action = std::rc::Rc::new(on_action);

    let launch_btn = gtk::Button::new();
    launch_btn.add_css_class("flat");
    launch_btn.set_child(Some(
        &adw::ButtonContent::builder()
            .halign(gtk::Align::Start)
            .icon_name("media-playback-start-symbolic")
            .label(t!("instances-tooltip-launch", "Launch instance"))
            .build(),
    ));
    launch_btn.connect_clicked({
        let popover_weak = popover.downgrade();
        let on_action = std::rc::Rc::clone(&on_action);
        move |_| {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            on_action(InstanceMenuAction::Launch);
        }
    });

    let export_btn = gtk::Button::new();
    export_btn.add_css_class("flat");
    export_btn.set_child(Some(
        &adw::ButtonContent::builder()
            .halign(gtk::Align::Start)
            .icon_name("package-x-generic-symbolic")
            .label(t!("instances-menu-export", "Export modpack"))
            .build(),
    ));
    export_btn.connect_clicked({
        let popover_weak = popover.downgrade();
        let on_action = std::rc::Rc::clone(&on_action);
        move |_| {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            on_action(InstanceMenuAction::Export);
        }
    });

    let delete_btn = gtk::Button::new();
    delete_btn.add_css_class("flat");
    delete_btn.add_css_class("error");
    delete_btn.set_child(Some(
        &adw::ButtonContent::builder()
            .halign(gtk::Align::Start)
            .icon_name("user-trash-symbolic")
            .label(t!("list-tooltip-remove", "Remove instance"))
            .build(),
    ));

    delete_btn.connect_clicked({
        let popover_weak = popover.downgrade();
        let parent_weak = parent.as_ref().downgrade();
        move |_| {
            if let Some(popover) = popover_weak.upgrade() {
                popover.popdown();
            }
            if let Some(parent) = parent_weak.upgrade() {
                let on_action = std::rc::Rc::clone(&on_action);
                show_delete_instance_dialog(&parent, &instance_name, move || {
                    on_action(InstanceMenuAction::Remove);
                });
            }
        }
    });

    menu_box.append(&launch_btn);
    menu_box.append(&export_btn);
    menu_box.append(&delete_btn);
    popover.set_child(Some(&menu_box));
    popover
}

pub struct InstancesPage {
    current_view: InstancesViewMode,
    list_page: Controller<ListPage>,
    grid_page: Controller<GridPage>,
    mgr: Arc<SharedState<InstanceManager>>,
    active_install: Arc<Mutex<Option<String>>>,
}

#[derive(Debug, Clone)]
pub enum InstancesPageOutput {
    ShowToast(String),
    OpenDetail(String),
    Launch(String),
    Export(String),
}

#[derive(Debug, Clone)]
pub enum InstancesPageInput {
    ChangeView(InstancesViewMode),
    ShowToast(String),
    OpenDetail(String),
    Launch(String),
    Export(String),
    RemoveInstance(String),
    Refresh,
}

pub struct InstancesInit {
    pub mgr: Arc<SharedState<InstanceManager>>,
    pub config: Arc<SharedState<LauncherConfig>>,
    pub active_install: Arc<Mutex<Option<String>>>,
}

#[relm4::component(pub)]
impl SimpleComponent for InstancesPage {
    type Init = InstancesInit;
    type Output = InstancesPageOutput;
    type Input = InstancesPageInput;

    view! {
        #[root]
        gtk::Stack {
            set_transition_type: gtk::StackTransitionType::Crossfade,

            add_named[Some(InstancesViewMode::List.as_str())] = model.list_page.widget(),
            add_named[Some(InstancesViewMode::Grid.as_str())] = model.grid_page.widget(),

            #[watch]
            set_visible_child_name: model.current_view.as_str(),

        }
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: relm4::prelude::ComponentSender<Self>,
    ) -> relm4::prelude::ComponentParts<Self> {
        let list_page = ListPage::builder()
            .launch(ListPageInit {
                mgr: Arc::clone(&init.mgr),
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                ListOutput::ShowToast(message) => InstancesPageInput::ShowToast(message),
                ListOutput::OpenDetail(id) => InstancesPageInput::OpenDetail(id),
                ListOutput::Launch(id) => InstancesPageInput::Launch(id),
                ListOutput::Export(id) => InstancesPageInput::Export(id),
                ListOutput::Remove(id) => InstancesPageInput::RemoveInstance(id),
            });

        let grid_page = GridPage::builder()
            .launch(GridPageInit {
                mgr: Arc::clone(&init.mgr),
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                GridOutput::ShowToast(message) => InstancesPageInput::ShowToast(message),
                GridOutput::OpenDetail(id) => InstancesPageInput::OpenDetail(id),
                GridOutput::Launch(id) => InstancesPageInput::Launch(id),
                GridOutput::Export(id) => InstancesPageInput::Export(id),
                GridOutput::Remove(id) => InstancesPageInput::RemoveInstance(id),
            });

        let model = InstancesPage {
            current_view: init.mgr.read().config.view_mode,
            list_page,
            grid_page,
            mgr: Arc::clone(&init.mgr),
            active_install: init.active_install,
        };

        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            InstancesPageInput::ChangeView(view) => {
                self.current_view = view;
            }
            InstancesPageInput::ShowToast(message) => {
                let _ = sender.output(InstancesPageOutput::ShowToast(message));
            }
            InstancesPageInput::OpenDetail(id) => {
                let _ = sender.output(InstancesPageOutput::OpenDetail(id));
            }
            InstancesPageInput::Launch(id) => {
                let _ = sender.output(InstancesPageOutput::Launch(id));
            }
            InstancesPageInput::Export(id) => {
                let _ = sender.output(InstancesPageOutput::Export(id));
            }
            InstancesPageInput::RemoveInstance(id) => {
                if self.active_install.lock().as_deref() == Some(id.as_str()) {
                    let _ = sender.output(InstancesPageOutput::ShowToast(t!(
                        "instance-action-error-modifying",
                        "This instance is currently being modified. Please wait until it finishes."
                    )));
                    return;
                }

                let mut mgr = self.mgr.write();
                if let Err(err) = mgr.remove_instance(&id) {
                    error!("Failed to remove instance: {err}");
                    let msg = t!(
                        "instance-list-error-remove-instance",
                        "Failed to remove instance: {err}",
                        err = err
                    );
                    let _ = sender.output(InstancesPageOutput::ShowToast(msg));
                    return;
                }

                if let Err(err) = mgr.save() {
                    error!("Failed to save instances configuration: {err}");
                    let _ = sender.output(InstancesPageOutput::ShowToast(err.to_i18n()));
                }
            }
            InstancesPageInput::Refresh => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn make_instance(mod_loader: ModLoader, version_type: Option<VersionType>) -> Instance {
        let mut instance = craftport_core::test_util::make_test_instance(
            "test-inst",
            "Test",
            "1.21.1",
            Path::new("/versions"),
        );
        instance.config.mod_loader = mod_loader;
        instance.config.version_type = version_type;
        instance
    }

    #[test]
    fn test_instances_view_as_str_and_default() {
        assert_eq!(InstancesViewMode::default(), InstancesViewMode::List);
        assert_eq!(InstancesViewMode::List.as_str(), "list");
        assert_eq!(InstancesViewMode::Grid.as_str(), "grid");
    }

    #[test]
    fn test_instance_icon_vanilla_version_types() {
        assert_eq!(
            instance_icon(&make_instance(
                ModLoader::Vanilla,
                Some(VersionType::Release)
            )),
            "craftport-grass-block"
        );
        assert_eq!(
            instance_icon(&make_instance(ModLoader::Vanilla, None)),
            "craftport-grass-block"
        );
        assert_eq!(
            instance_icon(&make_instance(
                ModLoader::Vanilla,
                Some(VersionType::Snapshot)
            )),
            "craftport-dirt"
        );
        assert_eq!(
            instance_icon(&make_instance(
                ModLoader::Vanilla,
                Some(VersionType::OldBeta)
            )),
            "craftport-dirt"
        );
        assert_eq!(
            instance_icon(&make_instance(
                ModLoader::Vanilla,
                Some(VersionType::OldAlpha)
            )),
            "craftport-dirt"
        );
    }

    #[test]
    fn test_instance_icon_mod_loaders_take_precedence() {
        let loaders = [
            (ModLoader::Fabric, "craftport-fabric"),
            (ModLoader::Forge, "craftport-forge"),
            (ModLoader::NeoForge, "craftport-neoforge"),
            (ModLoader::Quilt, "craftport-quilt"),
        ];
        let version_types = [
            None,
            Some(VersionType::Release),
            Some(VersionType::Snapshot),
            Some(VersionType::OldBeta),
            Some(VersionType::OldAlpha),
        ];

        for (loader, expected_icon) in loaders {
            for version_type in version_types {
                assert_eq!(
                    instance_icon(&make_instance(loader, version_type)),
                    expected_icon
                );
            }
        }
    }

    #[test]
    fn test_loader_badge_class() {
        assert_eq!(loader_badge_class(ModLoader::Vanilla), None);
        assert_eq!(loader_badge_class(ModLoader::Fabric), Some("fabric"));
        assert_eq!(loader_badge_class(ModLoader::Forge), Some("forge"));
        assert_eq!(loader_badge_class(ModLoader::NeoForge), Some("neoforge"));
        assert_eq!(loader_badge_class(ModLoader::Quilt), Some("quilt"));
    }
}
