// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use craftport_common::string::format_bytes;
use craftport_core::mods::{ModEntry, lookup::ModRemoteInfo};
use gtk::{
    glib::{self},
    pango,
    prelude::*,
};

use relm4::{ComponentSender, tokio::sync::Notify, typed_view::list::RelmListItem};

use crate::{
    icon_cache::{CacheLookup, IconCache},
    pages::instance_detail::mods::{InstanceUpdateState, ModsInput, ModsPage},
    t,
};

const PLACEHOLDER_ICON: &str = "application-x-addon-symbolic";

#[derive(Clone)]
pub struct ModRowItem {
    pub entry: ModEntry,
    pub sender: ComponentSender<ModsPage>,
    pub selection_toggle: gtk::ToggleButton,
    pub selected: Rc<RefCell<HashSet<String>>>,
    pub remote: Rc<RefCell<HashMap<String, ModRemoteInfo>>>,
    pub icon_cache: Arc<IconCache>,
    pub metadata_notify: Rc<Notify>,

    pub instance_id: String,
    pub update_states: Rc<RefCell<HashMap<String, InstanceUpdateState>>>,
    pub update_notify: Rc<Notify>,
}

pub struct ModRowWidgets {
    /// Checkbox for multi-select mode (hidden in single-select mode).
    check: gtk::CheckButton,
    title: gtk::Label,
    subtitle: gtk::Label,

    /// Switch to enable or disable the mod.
    switch: gtk::Switch,
    delete_btn: gtk::Button,

    /// File name currently bound to this recycled row widget.
    /// Use Rc to share ownership across closures.
    bound_file: Rc<RefCell<Option<String>>>,

    /// Suppresses signal callbacks while `bind()` is synchronizing widget state.
    is_binding: Rc<Cell<bool>>,

    /// Ensures signals and property bindings are connected only once per widget slot.
    initialized: bool,

    icon: gtk::Image,
    async_task: Option<glib::JoinHandle<()>>,
    version_badge: gtk::Label,
}

async fn load_icon_into(
    icon_cache: Arc<IconCache>,
    url: String,
    icon_weak: glib::WeakRef<gtk::Image>,
) {
    let texture = relm4::spawn(async move { icon_cache.load(&url).await })
        .await
        .ok()
        .flatten();

    if let (Some(icon), Some(tex)) = (icon_weak.upgrade(), texture) {
        icon.set_paintable(Some(&tex));
    }
}

/// Applies resolved remote metadata to row widgets.
/// Returns `Some(url)` when the icon is not cached yet and needs an async download.
fn apply_remote_ui(
    info: &ModRemoteInfo,
    icon_cache: &IconCache,
    title: &gtk::Label,
    version_badge: &gtk::Label,
    icon: &gtk::Image,
) -> Option<String> {
    title.set_label(&info.title);

    if let Some(version) = info.version_number.as_deref() {
        version_badge.set_label(version);
        version_badge.set_visible(true);
    } else {
        version_badge.set_visible(false);
    }

    // Reset to placeholder when the project has no icon URL so recycled rows do not show stale icons.
    let Some(url) = info.icon_url.as_deref().filter(|u| !u.is_empty()) else {
        icon.set_icon_name(Some(PLACEHOLDER_ICON));
        return None;
    };

    match icon_cache.get(url) {
        CacheLookup::Hit(tex) => {
            icon.set_paintable(Some(&tex));
            None
        }
        CacheLookup::Failed => {
            icon.set_icon_name(Some(PLACEHOLDER_ICON));
            None
        }
        CacheLookup::Miss => {
            icon.set_icon_name(Some(PLACEHOLDER_ICON));
            Some(url.to_string())
        }
    }
}

impl RelmListItem for ModRowItem {
    type Root = gtk::Box;
    type Widgets = ModRowWidgets;

    fn setup(_list_item: &gtk::ListItem) -> (Self::Root, Self::Widgets) {
        relm4::view! {
            root = gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 12,
                add_css_class: "mod-row",

                #[name = "check"]
                gtk::CheckButton {
                    set_valign: gtk::Align::Center,
                    set_visible: false,
                    set_can_focus: false,
                    set_can_target: false,
                },

                #[name = "icon"]
                gtk::Image {
                    set_icon_name: Some(PLACEHOLDER_ICON),
                    set_pixel_size: 40,
                    set_valign: gtk::Align::Center,
                    set_overflow: gtk::Overflow::Hidden,
                    add_css_class: "mod-icon",
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 2,
                    set_hexpand: true,
                    set_valign: gtk::Align::Center,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 8,

                        #[name = "title"]
                        gtk::Label {
                            set_halign: gtk::Align::Start,
                            set_ellipsize: pango::EllipsizeMode::End,
                        },

                        #[name = "version_badge"]
                        gtk::Label {
                            set_valign: gtk::Align::Center,
                            set_visible: false,
                            set_ellipsize: pango::EllipsizeMode::End,
                            set_max_width_chars: 24,
                            add_css_class: "mod-version-badge",
                            add_css_class: "caption",
                            add_css_class: "numeric",
                        }

                    },

                    #[name = "subtitle"]
                    gtk::Label {
                        set_halign: gtk::Align::Start,
                        set_ellipsize: pango::EllipsizeMode::End,
                        add_css_class: "dim-label",
                        add_css_class: "caption",
                    },
                },

                #[name = "switch"]
                gtk::Switch {
                    set_valign: gtk::Align::Center,
                },

                #[name = "delete_btn"]
                gtk::Button {
                    set_icon_name: "user-trash-symbolic",
                    set_valign: gtk::Align::Center,
                    add_css_class: "flat",
                },

            },
        }

        (
            root,
            ModRowWidgets {
                check,
                title,
                subtitle,
                switch,
                delete_btn,
                bound_file: Rc::new(RefCell::new(None)),
                is_binding: Rc::new(Cell::new(false)),
                initialized: false,
                icon,
                async_task: None,
                version_badge,
            },
        )
    }

    fn bind(&mut self, widgets: &mut Self::Widgets, root: &mut Self::Root) {
        if !widgets.initialized {
            widgets.initialized = true;

            let click = gtk::GestureClick::new();
            click.set_button(gtk::gdk::BUTTON_PRIMARY);
            click.connect_pressed({
                let selection_toggle = self.selection_toggle.clone();
                let check = widgets.check.clone();
                move |gesture, _, _, _| {
                    if selection_toggle.is_active() {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        check.set_active(!check.is_active());
                    }
                }
            });
            root.add_controller(click);

            // Toggle checkbox vs switch/delete visibility automatically with selection mode.
            self.selection_toggle
                .bind_property("active", &widgets.check, "visible")
                .sync_create()
                .build();
            self.selection_toggle
                .bind_property("active", &widgets.switch, "visible")
                .invert_boolean()
                .sync_create()
                .build();
            self.selection_toggle
                .bind_property("active", &widgets.delete_btn, "visible")
                .invert_boolean()
                .sync_create()
                .build();

            widgets.check.connect_toggled({
                let sender = self.sender.clone();
                let bound_file = Rc::clone(&widgets.bound_file);
                let is_binding = Rc::clone(&widgets.is_binding);

                move |btn| {
                    if is_binding.get() {
                        return;
                    }

                    if let Some(file_name) = bound_file.borrow().clone() {
                        sender.input(ModsInput::ToggleSelect {
                            file_name,
                            selected: btn.is_active(),
                        });
                    }
                }
            });

            // Don't update the UI directly here. Let the binding phase handle all UI updates
            // so an error won't leave the UI in a wrong state.
            widgets.switch.connect_state_set({
                let sender = self.sender.clone();
                let bound_file = Rc::clone(&widgets.bound_file);
                let is_binding = Rc::clone(&widgets.is_binding);

                move |_, enabled| {
                    if is_binding.get() {
                        return glib::Propagation::Proceed;
                    }

                    if let Some(file_name) = bound_file.borrow().clone() {
                        sender.input(ModsInput::SetModEnabled { file_name, enabled });
                    }

                    glib::Propagation::Stop
                }
            });

            widgets.delete_btn.connect_clicked({
                let sender = self.sender.clone();
                let bound_file = Rc::clone(&widgets.bound_file);
                move |_| {
                    if let Some(file_name) = bound_file.borrow().clone() {
                        sender.input(ModsInput::RequestDelete(vec![file_name]));
                    }
                }
            });
        }

        if let Some(handle) = widgets.async_task.take() {
            handle.abort();
        }

        widgets.is_binding.set(true);
        *widgets.bound_file.borrow_mut() = Some(self.entry.file_name.clone());

        if self.entry.enabled {
            widgets.title.remove_css_class("dim-label");
            widgets.version_badge.remove_css_class("dim-label");
            widgets.icon.set_opacity(1.0);
        } else {
            widgets.title.add_css_class("dim-label");
            widgets.version_badge.add_css_class("dim-label");
            widgets.icon.set_opacity(0.5);
        }

        widgets.subtitle.set_label(&format!(
            "{} · {}",
            self.entry.file_name,
            format_bytes(self.entry.size)
        ));

        let remote = self.remote.borrow().get(&self.entry.jar_name).cloned();

        if let Some(info) = remote {
            // Metadata already resolved: apply immediately and fetch the icon if not in cache.
            if let Some(url) = apply_remote_ui(
                &info,
                &self.icon_cache,
                &widgets.title,
                &widgets.version_badge,
                &widgets.icon,
            ) {
                let cache = Arc::clone(&self.icon_cache);
                let icon_weak = widgets.icon.downgrade();
                widgets.async_task = Some(glib::spawn_future_local(async move {
                    load_icon_into(cache, url, icon_weak).await;
                }));
            }
        } else {
            // Metadata not yet resolved: show local filename and wait for background batches to update in place.
            widgets.title.set_label(&self.entry.display_name);
            widgets.version_badge.set_visible(false);
            widgets.icon.set_icon_name(Some(PLACEHOLDER_ICON));

            let notify = Rc::clone(&self.metadata_notify);
            let remote = Rc::clone(&self.remote);
            let jar_name = self.entry.jar_name.clone();
            let cache = Arc::clone(&self.icon_cache);
            let title_weak = widgets.title.downgrade();
            let badge_weak = widgets.version_badge.downgrade();
            let icon_weak = widgets.icon.downgrade();

            // Wait for metadata and update this row in place instead of replacing it, so scrolling won't jump.
            widgets.async_task = Some(glib::spawn_future_local(async move {
                loop {
                    let info = remote.borrow().get(&jar_name).cloned();
                    if let Some(info) = info {
                        // Upgrade widgets only for the synchronous update so strong refs are not held across await.
                        let icon_url = match (
                            title_weak.upgrade(),
                            badge_weak.upgrade(),
                            icon_weak.upgrade(),
                        ) {
                            (Some(title), Some(badge), Some(icon)) => {
                                apply_remote_ui(&info, &cache, &title, &badge, &icon)
                            }
                            _ => break,
                        };

                        if let Some(url) = icon_url {
                            load_icon_into(cache, url, icon_weak).await;
                        }
                        break;
                    };
                    notify.notified().await;
                }
            }));
        }

        let is_selected = self.selected.borrow().contains(&self.entry.file_name);
        widgets.check.set_active(is_selected);

        widgets.switch.set_active(self.entry.enabled);
        widgets.switch.set_state(self.entry.enabled);

        widgets
            .delete_btn
            .set_tooltip_text(Some(&t!("instance-mods-tooltip-delete", "Delete mod")));

        widgets.is_binding.set(false);
    }

    fn unbind(&mut self, widgets: &mut Self::Widgets, _root: &mut Self::Root) {
        if let Some(handle) = widgets.async_task.take() {
            handle.abort();
        }
        widgets.icon.set_icon_name(Some(PLACEHOLDER_ICON));

        *widgets.bound_file.borrow_mut() = None;
    }
}
