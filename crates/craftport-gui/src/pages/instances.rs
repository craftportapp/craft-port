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
use relm4::{ComponentParts, SimpleComponent};
use relm4::{SharedState, prelude::*};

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

pub struct InstancesPage {
    current_view: InstancesViewMode,
    list_page: Controller<ListPage>,
    grid_page: Controller<GridPage>,
}

#[derive(Debug, Clone)]
pub enum InstancesPageOutput {
    ShowToast(String),
    OpenDetail(String),
}

#[derive(Debug, Clone)]
pub enum InstancesPageInput {
    ChangeView(InstancesViewMode),
    ShowToast(String),
    OpenDetail(String),
    Refresh,
}

pub struct InstancesInit {
    pub mgr: Arc<SharedState<InstanceManager>>,
    pub config: Arc<SharedState<LauncherConfig>>,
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
            });

        let grid_page = GridPage::builder()
            .launch(GridPageInit {
                mgr: Arc::clone(&init.mgr),
                config: Arc::clone(&init.config),
            })
            .forward(sender.input_sender(), |msg| match msg {
                GridOutput::ShowToast(message) => InstancesPageInput::ShowToast(message),
                GridOutput::OpenDetail(id) => InstancesPageInput::OpenDetail(id),
            });

        let model = InstancesPage {
            current_view: init.mgr.read().config.view_mode,
            list_page,
            grid_page,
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
            InstancesPageInput::Refresh => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_instances_view_as_str_and_default() {
        assert_eq!(InstancesViewMode::default(), InstancesViewMode::List);
        assert_eq!(InstancesViewMode::List.as_str(), "list");
    }
}
