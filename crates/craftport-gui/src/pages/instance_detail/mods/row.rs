// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use craftport_common::string::format_bytes;
use craftport_core::mods::{
    ModEntry,
    lookup::ModRemoteInfo,
    update::{ModUpdate, ModUpdateDownload},
};
use gtk::{
    glib::{self},
    pango,
    prelude::*,
};

use relm4::{ComponentSender, adw, tokio::sync::Notify, typed_view::list::RelmListItem};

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

    actions_box: gtk::Box,
    update_btn: gtk::Button,
    update_spinner: adw::Spinner,
    bound_jar: Rc<RefCell<Option<String>>>,
    update_task: Option<glib::JoinHandle<()>>,
}

fn format_update_badge(update: &ModUpdate) -> String {
    if update.current_version.trim().is_empty() {
        update.latest_version.clone()
    } else {
        format!("{} → {}", update.current_version, update.latest_version)
    }
}

fn apply_update_ui(
    update: Option<&ModUpdate>,
    is_updating: bool,
    remote_version: Option<&str>,
    version_badge: &gtk::Label,
    update_btn: &gtk::Button,
    update_spinner: &adw::Spinner,
) {
    if let Some(upd) = update {
        let label = format_update_badge(upd);
        version_badge.set_label(&label);
        version_badge.set_visible(true);
    } else if let Some(ver) = remote_version {
        version_badge.set_label(ver);
        version_badge.set_visible(true);
    } else {
        version_badge.set_visible(false);
    }

    if is_updating {
        update_btn.set_visible(false);
        update_spinner.set_visible(true);
    } else if let Some(upd) = update {
        update_spinner.set_visible(false);
        update_btn.set_visible(true);
        match &upd.download {
            ModUpdateDownload::Direct(_) => {
                update_btn.set_icon_name("software-update-available-symbolic");
                update_btn.add_css_class("accent");
                update_btn.set_tooltip_text(Some(&t!(
                    "instance-mods-tooltip-update",
                    "Update to {version}",
                    version = upd.latest_version.clone()
                )));
            }
            ModUpdateDownload::Manual { .. } => {
                update_btn.set_icon_name("external-link-symbolic");
                update_btn.remove_css_class("accent");
                update_btn.set_tooltip_text(Some(&t!(
                    "instance-mods-tooltip-manual-update",
                    "Open download page ({version})",
                    version = upd.latest_version.clone()
                )));
            }
        }
    } else {
        update_btn.set_visible(false);
        update_spinner.set_visible(false);
    }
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
                            set_max_width_chars: 32,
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

                #[name = "actions_box"]
                gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 12,
                    set_valign: gtk::Align::Center,

                    #[name = "update_btn"]
                    gtk::Button {
                        set_valign: gtk::Align::Center,
                        set_visible: false,
                        add_css_class: "flat",
                    },

                    #[name = "update_spinner"]
                    adw::Spinner {
                        set_width_request: 16,
                        set_height_request: 16,
                        set_valign: gtk::Align::Center,
                        set_visible: false,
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
                actions_box,
                update_btn,
                update_spinner,
                bound_jar: Rc::new(RefCell::new(None)),
                update_task: None,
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
                .bind_property("active", &widgets.actions_box, "visible")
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

            widgets.update_btn.connect_clicked({
                let sender = self.sender.clone();
                let bound_jar = Rc::clone(&widgets.bound_jar);
                move |_| {
                    if let Some(jar_name) = bound_jar.borrow().clone() {
                        sender.input(ModsInput::ActivateUpdate(jar_name));
                    }
                }
            });
        }

        if let Some(handle) = widgets.async_task.take() {
            handle.abort();
        }
        if let Some(handle) = widgets.update_task.take() {
            handle.abort();
        }

        widgets.is_binding.set(true);
        *widgets.bound_file.borrow_mut() = Some(self.entry.file_name.clone());
        *widgets.bound_jar.borrow_mut() = Some(self.entry.jar_name.clone());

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

        if let Some(info) = &remote {
            // Metadata already resolved: apply immediately and fetch the icon if not in cache.
            if let Some(url) = apply_remote_ui(
                info,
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
            let update_states = Rc::clone(&self.update_states);
            let instance_id = self.instance_id.clone();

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
                                let url = apply_remote_ui(&info, &cache, &title, &badge, &icon);
                                // If an update is detected, show an update-available version badge instead of only displaying the old version.
                                if let Some(upd) = update_states
                                    .borrow()
                                    .get(&instance_id)
                                    .and_then(|s| s.updates.get(&jar_name))
                                {
                                    badge.set_label(&format_update_badge(upd));
                                    badge.set_visible(true);
                                }
                                url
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

        {
            let remote_ver = remote.as_ref().and_then(|r| r.version_number.as_deref());
            let states = self.update_states.borrow();
            let state = states.get(&self.instance_id);
            let update = state.and_then(|s| s.updates.get(&self.entry.jar_name));
            let is_updating = state.is_some_and(|s| s.updating.contains(&self.entry.jar_name));
            apply_update_ui(
                update,
                is_updating,
                remote_ver,
                &widgets.version_badge,
                &widgets.update_btn,
                &widgets.update_spinner,
            );
        };

        let update_notify = Rc::clone(&self.update_notify);
        let update_states = Rc::clone(&self.update_states);
        let instance_id = self.instance_id.clone();
        let remote_map = Rc::clone(&self.remote);

        let jar_name = self.entry.jar_name.clone();
        let badge_weak = widgets.version_badge.downgrade();
        let btn_weak = widgets.update_btn.downgrade();
        let spinner_weak = widgets.update_spinner.downgrade();

        widgets.update_task = Some(glib::spawn_future_local(async move {
            loop {
                update_notify.notified().await;

                let (Some(badge), Some(btn), Some(spinner)) = (
                    badge_weak.upgrade(),
                    btn_weak.upgrade(),
                    spinner_weak.upgrade(),
                ) else {
                    break;
                };

                let states = update_states.borrow();
                let state = states.get(&instance_id);
                let update = state.and_then(|s| s.updates.get(&jar_name));
                let is_updating = state.is_some_and(|s| s.updating.contains(&jar_name));
                let remotes = remote_map.borrow();
                let remote_ver = remotes
                    .get(&jar_name)
                    .and_then(|r| r.version_number.as_deref());

                apply_update_ui(update, is_updating, remote_ver, &badge, &btn, &spinner);
            }
        }));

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
        if let Some(handle) = widgets.update_task.take() {
            handle.abort();
        }
        widgets.icon.set_icon_name(Some(PLACEHOLDER_ICON));

        *widgets.bound_file.borrow_mut() = None;
        *widgets.bound_jar.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use craftport_minecraft::{ProjectHost, ReleaseType};

    use super::*;

    fn sample_update(current_version: &str, latest_version: &str) -> ModUpdate {
        ModUpdate {
            entry: ModEntry {
                file_name: "sodium-1.0.jar".to_string(),
                display_name: "sodium-1.0".to_string(),
                path: PathBuf::from("/mods/sodium-1.0.jar"),
                enabled: true,
                size: 1024,
                jar_name: "sodium-1.0.jar".to_string(),
            },
            host: ProjectHost::Modrinth,
            project_id: "proj-1".to_string(),
            title: "Sodium".to_string(),
            current_version: current_version.to_string(),
            latest_version: latest_version.to_string(),
            latest_release_type: ReleaseType::Release,
            download: ModUpdateDownload::Manual {
                page_url: "https://example.com".to_string(),
                filename: "sodium-2.0.jar".to_string(),
            },
        }
    }

    #[test]
    fn test_format_update_badge() {
        assert_eq!(
            format_update_badge(&sample_update("1.0.0", "2.0.0")),
            "1.0.0 → 2.0.0"
        );
        assert_eq!(format_update_badge(&sample_update("", "2.0.0")), "2.0.0");
        assert_eq!(format_update_badge(&sample_update("   ", "2.0.0")), "2.0.0");
    }
}
