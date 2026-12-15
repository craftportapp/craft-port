// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

mod grid;
mod list;

use std::sync::Arc;

use craftport_core::manager::InstanceManager;
use craftport_core::{InstancesViewMode, LauncherConfig};
use relm4::{ComponentParts, SimpleComponent};
use relm4::{SharedState, prelude::*};

use crate::pages::instances::list::{ListOutput, ListPage, ListPageInit};

pub struct InstancesPage {
    current_view: InstancesViewMode,
    list_page: Controller<ListPage>,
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
            set_transition_type: gtk::StackTransitionType::SlideLeftRight,

            add_named[Some(InstancesViewMode::List.as_str())] = model.list_page.widget(),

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

        let model = InstancesPage {
            current_view: init.mgr.read().config.view_mode,
            list_page,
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
