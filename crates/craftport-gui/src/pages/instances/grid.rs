// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use craftport_core::{Instance, InstanceManager, LauncherConfig};

use libadwaita::prelude::*;
use relm4::{SharedState, prelude::*};
use tracing::error;

use crate::{
    pages::instances::{loader_badge_class, show_delete_instance_dialog},
    t,
};

#[derive(Debug, Clone)]
pub struct InstanceCard {
    instance: Instance,
    is_active: bool,
}

#[derive(Debug)]
pub enum InstanceCardInput {
    SetActive(bool),
}

#[derive(Debug)]
pub enum InstanceCardOutput {
    Select(String),
    Remove(String),
    OpenDetail(String),
}

#[relm4::factory(pub)]
impl FactoryComponent for InstanceCard {
    type Init = (Instance, bool);
    type Input = InstanceCardInput;
    type Output = InstanceCardOutput;
    type CommandOutput = ();
    type ParentWidget = gtk::FlowBox;

    view! {
        #[root]
        #[name = "card"]
        gtk::Overlay {
            set_hexpand: true,
            set_size_request: (190, 180),
            #[watch]
            set_css_classes: if self.is_active {
                &["card", "instance-card", "active"]
            } else {
                &["card", "instance-card"]
            },

            #[wrap(Some)]
            set_child = &adw::Bin {
                set_hexpand: true,
                set_vexpand: true,
                // Use Bin here so the whole outer area is clickable,
                // avoiding the Box's Center alignment shrinking the clickable region.
                add_controller = gtk::GestureClick {
                    set_button: gtk::gdk::BUTTON_PRIMARY,
                    connect_released[sender, id = self.instance.id().to_owned()] => move |_, _, _, _| {
                        let _ = sender.output(InstanceCardOutput::Select(id.clone()));
                    },
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_halign: gtk::Align::Center,
                    set_valign: gtk::Align::Center,
                    set_hexpand: true,
                    set_vexpand: true,
                    set_spacing: 8,
                    set_margin_all: 16,

                    gtk::Image {
                        set_pixel_size: 64,
                        set_margin_top: 12,
                        set_icon_name: Some(super::instance_icon(&self.instance)),
                    },

                    gtk::Label {
                        add_css_class: "title-4",
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_max_width_chars: 14,
                        #[watch]
                        set_label: &self.instance.config.name,
                        #[watch]
                        set_tooltip_text: Some(&self.instance.config.name),
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_halign: gtk::Align::Center,
                        set_spacing: 6,

                        gtk::Label {
                            set_css_classes: &["caption", "instance-badge", "version"],
                            #[watch]
                            set_label: &self.instance.config.game_version,
                        },

                        gtk::Label {
                            add_css_class: "caption",
                            add_css_class: "instance-badge",
                            add_css_class?: loader_badge_class(self.instance.config.mod_loader),
                            set_visible: loader_badge_class(self.instance.config.mod_loader).is_some(),
                            set_label: self.instance.config.mod_loader.label(),
                        },
                    }
                },
            },

            // Top-right menu button
            // Use add_overlay to avoid stretching the overlay
            add_overlay = &gtk::MenuButton {
                set_icon_name: "view-more-symbolic",
                set_css_classes: &["flat", "circular"],
                set_halign: gtk::Align::End,
                set_valign: gtk::Align::Start,
                set_margin_top: 6,
                set_margin_end: 6,
                set_popover: Some(&card_menu),
            },

        },

        #[name = "card_menu"]
        gtk::Popover {
            add_css_class: "folder-menu",
            gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
                set_spacing: 4,
                set_margin_all: 6,

                gtk::Button {
                    add_css_class: "flat",
                    connect_clicked[sender, card_menu, id = self.instance.id().to_owned()] => move |_| {
                        card_menu.popdown();
                        let _ = sender.output(InstanceCardOutput::OpenDetail(id.clone()));
                    },
                    adw::ButtonContent {
                        set_halign: gtk::Align::Start,
                        set_icon_name: "emblem-system-symbolic",
                        #[watch]
                        set_label: &t!("list-tooltip-settings", "Instance settings"),
                    },
                },

                gtk::Button {
                    add_css_class: "flat",
                    add_css_class: "error",
                    connect_clicked[
                        card_menu,
                        sender,
                        card,
                        id = self.instance.id().to_owned(),
                        name = self.instance.config.name.clone(),
                    ] => move |_| {
                        card_menu.popdown();
                        let sender = sender.clone();
                        let id = id.clone();
                        show_delete_instance_dialog(&card, &name, move || { let _ = sender.output(InstanceCardOutput::Remove(id.clone())); });
                    },
                    adw::ButtonContent {
                        set_halign: gtk::Align::Start,
                        set_icon_name: "user-trash-symbolic",
                        #[watch]
                        set_label: &t!("list-tooltip-remove", "Remove instance"),
                    },
                },
            },
        },
    }

    fn init_model(
        (instance, is_active): Self::Init,
        _index: &Self::Index,
        _sender: FactorySender<Self>,
    ) -> Self {
        Self {
            instance,
            is_active,
        }
    }

    fn update(&mut self, msg: Self::Input, _sender: FactorySender<Self>) {
        match msg {
            InstanceCardInput::SetActive(active) => {
                self.is_active = active;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridInput {
    SelectInstance(String),
    RemoveInstance(String),
    OpenDetail(String),
    Refresh,
}

/// Management page for installed instances.
pub struct GridPage {
    mgr: Arc<SharedState<InstanceManager>>,
    instance_cards: FactoryVecDeque<InstanceCard>,
}

#[derive(Debug, Clone)]
pub enum GridOutput {
    ShowToast(String),
    OpenDetail(String),
}

impl GridPage {
    fn save_config(&self, sender: &ComponentSender<Self>) {
        if let Err(err) = self.mgr.read().save() {
            let msg = format!("Failed to save instances: {err}");
            error!("{msg}");
            let _ = sender.output(GridOutput::ShowToast(msg));
        }
    }

    fn rebuild_rows(&mut self) {
        let instances = self.mgr.read();
        let active_id = instances.config.active_id.clone();
        let mut guard = self.instance_cards.guard();
        guard.clear();
        for instance in instances.sorted_instances() {
            let is_active = Some(instance.id().to_string()) == active_id;
            guard.push_back((instance.clone(), is_active));
        }
    }
}

pub struct GridPageInit {
    pub mgr: Arc<SharedState<InstanceManager>>,
    pub config: Arc<SharedState<LauncherConfig>>,
}

#[relm4::component(pub)]
impl SimpleComponent for GridPage {
    type Init = GridPageInit;
    type Input = GridInput;
    type Output = GridOutput;

    view! {
        #[root]
        gtk::ScrolledWindow {
            set_hscrollbar_policy: gtk::PolicyType::Never,
            set_vexpand: true,

            adw::Clamp {
                set_maximum_size: 1360,
                set_tightening_threshold: 1200,

                #[local_ref]
                instances_flow -> gtk::FlowBox {
                    add_css_class: "instances-grid",
                    set_homogeneous: true,
                    set_selection_mode: gtk::SelectionMode::None,
                    set_valign: gtk::Align::Start,
                    set_column_spacing: 18,
                    set_row_spacing: 18,
                    set_min_children_per_line: 1,
                    set_max_children_per_line: 6,
                    set_margin_all: 20,
                },
            },
        },
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let instance_cards = FactoryVecDeque::builder()
            .launch(gtk::FlowBox::default())
            .forward(sender.input_sender(), |output| match output {
                InstanceCardOutput::Select(id) => GridInput::SelectInstance(id),
                InstanceCardOutput::Remove(id) => GridInput::RemoveInstance(id),
                InstanceCardOutput::OpenDetail(id) => GridInput::OpenDetail(id),
            });

        init.config
            .subscribe(sender.input_sender(), |_| GridInput::Refresh);
        init.mgr
            .subscribe(sender.input_sender(), |_| GridInput::Refresh);

        let mut model = Self {
            mgr: init.mgr,
            instance_cards,
        };

        model.rebuild_rows();

        let instances_flow = model.instance_cards.widget();
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>) {
        match msg {
            GridInput::SelectInstance(id) => {
                let res = self.mgr.write().set_active_instance(&id).map(|_| ());

                if let Err(err) = res {
                    error!("Failed to select instance: {err}");
                    let msg = t!(
                        "instance-list-error-select-instance",
                        "Failed to select instance: {err}",
                        err = err
                    );
                    let _ = sender.output(GridOutput::ShowToast(msg));
                    return;
                }
                self.save_config(&sender);

                for (i, row) in self.instance_cards.iter().enumerate() {
                    let is_active = row.instance.id() == id;
                    self.instance_cards
                        .send(i, InstanceCardInput::SetActive(is_active));
                }
            }
            GridInput::RemoveInstance(id) => {
                if let Err(err) = self.mgr.write().remove_instance(&id) {
                    error!("Failed to remove instance: {err}");
                    let msg = t!(
                        "instance-list-error-remove-instance",
                        "Failed to remove instance: {err}",
                        err = err
                    );
                    let _ = sender.output(GridOutput::ShowToast(msg));
                    return;
                }
                self.save_config(&sender);
                self.rebuild_rows();
            }
            GridInput::Refresh => {
                self.rebuild_rows();
            }

            GridInput::OpenDetail(id) => {
                let _ = sender.output(GridOutput::OpenDetail(id));
            }
        }
    }
}
