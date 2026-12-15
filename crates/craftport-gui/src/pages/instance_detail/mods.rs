// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

// 20 lines of core logic, 200 lines of babysitting the UI. Desktop dev is pure pain.

// I don't want to write Rust anymore. C++ is still better — after writing too much of it, nothing makes sense anymore.

// I'm losing my mind.

// This thing is a total dumpster fire, don't bother reading it—if it works, it works.

pub mod row;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use craftport_common::download::ProgressReporter;
use craftport_core::{
    LauncherConfig, ModLoader,
    manager::InstanceManager,
    mods::{
        BatchModResult, ModEntry,
        lookup::{self, ModRemoteInfo},
        update::{self, BatchModUpdateResult, ModUpdate, ModUpdateDownload, ModUpdateProgress},
    },
    task::TaskManager,
};

use gtk::{gio, prelude::*};

use libadwaita::prelude::*;
use relm4::{
    Component, ComponentParts, ComponentSender, SharedState,
    actions::{RelmAction, RelmActionGroup},
    adw,
    tokio::sync::Notify,
    typed_view::list::TypedListView,
};
use tracing::{error, warn};

use crate::{
    i18n::LocalizeError,
    icon_cache::IconCache,
    pages::{LoadState, instance_detail::mods::row::ModRowItem},
    t,
};

const METADATA_LOOKUP_BATCH_SIZE: usize = 30;

relm4::new_action_group!(ModsActionGroup, "mods");
relm4::new_stateless_action!(UpdateAllAction, ModsActionGroup, "update-all");

/// Archive of updated status
#[derive(Default)]
pub struct InstanceUpdateState {
    updates: HashMap<String, ModUpdate>,
    updating: HashSet<String>,
    /// Progress of batch update
    batch_updating: Option<(usize, usize)>,
    checking_updates: bool,
    check_request_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModStatusFilter {
    #[default]
    All,
    Enabled,
    Disabled,
}

impl ModStatusFilter {
    pub fn from_toggle_name(name: Option<&str>) -> Self {
        match name {
            Some("enabled") => Self::Enabled,
            Some("disabled") => Self::Disabled,
            _ => Self::All,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::All => t!("instance-mods-filter-all", "All"),
            Self::Enabled => t!("instance-mods-filter-enabled", "Enabled"),
            Self::Disabled => t!("instance-mods-filter-disabled", "Disabled"),
        }
    }

    pub fn matches(self, enabled: bool) -> bool {
        match self {
            Self::All => true,
            Self::Enabled => enabled,
            Self::Disabled => !enabled,
        }
    }
}

#[derive(Debug, Default)]
struct ModFilterState {
    query: String,
    status: ModStatusFilter,
}

pub struct ModsInit {
    pub config: Arc<SharedState<LauncherConfig>>,
    pub instances: Arc<SharedState<InstanceManager>>,
    pub client: reqwest::Client,
    pub cache_dir: PathBuf,
    pub icon_cache: Arc<IconCache>,
    pub bulk_client: reqwest::Client,
    pub tasks: Arc<TaskManager>,
}

#[derive(Debug)]
pub enum ModsInput {
    ToggleSelect {
        file_name: String,
        selected: bool,
    },
    ToggleSelectAll,
    DeleteSelected,
    /// Single-row toggle & delete confirmation flow.
    SetModEnabled {
        file_name: String,
        enabled: bool,
    },
    SetSelectedEnabled(bool),
    SelectionModeChanged(bool),
    RequestDelete(Vec<String>),
    ConfirmDelete(Vec<String>),

    /// Switch to another instance (resets search, filter, and selection).
    SetCurrentInstance(String),
    /// Re-scan the current instance's `mods/` directory.
    Reload,
    /// Re-render localized labels after a language change.
    Refresh,

    /// Search & status filter bar.
    SearchChanged(String),
    FilterChanged(ModStatusFilter),
    OpenModDownload(String),
    OpenModDownloadCurrent,
    /// Local `.jar` / `.jar.disabled` import (file dialog or drag-and-drop).
    OpenImportDialog,
    ImportFiles(Vec<PathBuf>),
    CheckUpdates,
    UpdateAll,

    BatchUpdateProgress {
        instance_id: String,
        progress: ModUpdateProgress,
    },
    BatchUpdateFinished {
        instance_id: String,
        result: BatchModUpdateResult,
    },
    BatchUpdateCancelled {
        instance_id: String,
    },

    ActivateUpdate(String),
    ModUpdateFinished {
        instance_id: String,
        old_jar_name: String,
        result: Result<ModEntry, String>,
    },
    ModUpdateCancelled {
        instance_id: String,
        jar_name: String,
    },
}

#[derive(Debug)]
pub enum ModsOutput {
    ShowToast(String),
    OpenModDownload(String),
    CheckingUpdates(bool),
}

#[derive(Debug)]
pub enum ModsCmdOutput {
    ModsLoaded {
        request_id: u64,
        result: Result<Vec<ModEntry>, String>,
    },

    ModToggled {
        request_id: u64,
        file_name: String,
        result: Result<ModEntry, String>,
    },

    BatchToggled {
        request_id: u64,
        enabled: bool,
        result: BatchModResult,
    },

    Deleted {
        request_id: u64,
        result: BatchModResult,
    },

    Imported {
        request_id: u64,
        result: BatchModResult,
    },

    ShowLoading {
        request_id: u64,
    },

    MetadataLoaded {
        lookup_request_id: u64,
        info: HashMap<String, ModRemoteInfo>,
    },

    UpdatesChecked {
        check_request_id: u64,
        instance_id: String,
        resolved_info: HashMap<String, ModRemoteInfo>,
        result: Result<HashMap<String, ModUpdate>, String>,
    },
}

// Yeah, it is a god class.
pub struct ModsPage {
    instances: Arc<SharedState<InstanceManager>>,
    bulk_client: reqwest::Client,
    tasks: Arc<TaskManager>,

    current: Option<String>,
    mod_list: TypedListView<ModRowItem, gtk::NoSelection>,
    filter_state: Rc<RefCell<ModFilterState>>,
    selection_toggle: gtk::ToggleButton,
    selected: Rc<RefCell<HashSet<String>>>,
    state: LoadState,
    /// Indicates a file operation is in progress (not loading).
    busy: bool,
    request_id: u64,

    config: Arc<SharedState<LauncherConfig>>,
    client: reqwest::Client,
    cache_dir: PathBuf,
    icon_cache: Arc<IconCache>,
    // key = jar_name
    remote_info: Rc<RefCell<HashMap<String, ModRemoteInfo>>>,
    lookup_request_id: Arc<AtomicU64>,
    metadata_notify: Rc<Notify>,

    update_states: Rc<RefCell<HashMap<String, InstanceUpdateState>>>,
    update_notify: Rc<Notify>,

    update_all_action: gio::SimpleAction,
}

impl ModsPage {
    fn scroll_to_top(&self) {
        if let Some(adj) = self.mod_list.view.vadjustment() {
            adj.set_value(0.0);
        }
    }

    fn matches_mod_entry(
        entry: &ModEntry,
        query: &str,
        status: ModStatusFilter,
        remote: Option<&ModRemoteInfo>,
    ) -> bool {
        if !status.matches(entry.enabled) {
            return false;
        }

        let query = query.trim();
        if query.is_empty() {
            return true;
        }

        let query = query.to_lowercase();

        entry.display_name.to_lowercase().contains(&query)
            || entry.file_name.to_lowercase().contains(&query)
            || remote.is_some_and(|info| info.title.to_lowercase().contains(&query))
    }

    fn is_busy(&self) -> bool {
        self.busy
            || self.state.is_loading()
            || self
                .current_update_state()
                .is_some_and(|s| !s.updating.is_empty() || s.batch_updating.is_some())
    }

    fn is_vanilla(&self) -> bool {
        let Some(id) = self.current.as_deref() else {
            return false;
        };

        self.instances
            .read()
            .instance(id)
            .is_some_and(|ins| ins.config.mod_loader == ModLoader::Vanilla)
    }

    fn error_message(&self) -> &str {
        self.state.error_message()
    }

    fn content_page(&self) -> &'static str {
        match &self.state {
            // Under 150ms: keep blank for now, don't show the spinner yet
            LoadState::Idle => "idle",
            // Still scanning after 150ms: show the spinner now
            LoadState::Loading => "loading",
            LoadState::Error(_) => "error",
            LoadState::Ready => {
                if self.mod_list.is_empty() {
                    "empty"
                } else if self.mod_list.selection_model.n_items() == 0 {
                    "no-match"
                } else {
                    "list"
                }
            }
        }
    }

    fn visible_file_names(&self) -> Vec<String> {
        let state = self.filter_state.borrow();
        let remote_info = self.remote_info.borrow();
        (0..self.mod_list.len())
            .filter_map(|i| self.mod_list.get(i))
            .filter_map(|item| {
                let item = item.borrow();
                let remote = remote_info.get(&item.entry.jar_name);
                Self::matches_mod_entry(&item.entry, &state.query, state.status, remote)
                    .then(|| item.entry.file_name.clone())
            })
            .collect()
    }

    fn has_visible_mods(&self) -> bool {
        self.mod_list.selection_model.n_items() > 0
    }

    fn has_selection(&self) -> bool {
        !self.selected.borrow().is_empty()
    }

    fn all_visible_selected(&self) -> bool {
        let visible = self.visible_file_names();
        if visible.is_empty() {
            return false;
        }
        let selected = self.selected.borrow();
        visible.iter().all(|name| selected.contains(name))
    }

    fn select_all_label(&self) -> String {
        if self.all_visible_selected() {
            t!("instance-mods-action-deselect-all", "Deselect All")
        } else {
            t!("instance-mods-action-select-all", "Select All")
        }
    }

    fn selected_count_label(&self) -> String {
        let count = self.selected.borrow().len();
        t!(
            "instance-mods-selected-count",
            "{count} selected",
            count = count
        )
    }

    fn mods_dir(&self) -> Option<PathBuf> {
        let id = self.current.as_deref()?;
        self.instances.read().instance(id).map(|ins| ins.mods_dir())
    }

    fn set_entries(&mut self, entries: Vec<ModEntry>, sender: &ComponentSender<Self>) {
        self.mod_list.clear();
        for entry in entries {
            self.mod_list.append(self.make_row_item(entry, sender));
        }
    }

    fn rebuild_list(&mut self, sender: &ComponentSender<Self>) {
        let entries: Vec<ModEntry> = (0..self.mod_list.len())
            .filter_map(|i| self.mod_list.get(i).map(|item| item.borrow().entry.clone()))
            .collect();
        self.set_entries(entries, sender);
    }

    fn spawn_load(&mut self, sender: &ComponentSender<Self>) {
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.busy = true;

        sender.oneshot_command(async move {
            let result = relm4::tokio::task::spawn_blocking(move || {
                craftport_core::mods::list_mods(&mods_dir).map_err(|err| err.to_i18n())
            })
            .await;

            let result = match result {
                Ok(res) => res,
                Err(err) => Err(err.to_string()),
            };

            ModsCmdOutput::ModsLoaded { request_id, result }
        });
        // Only show the loading spinner if loading takes over 150ms, to avoid flickering when mods load too fast.
        if self.state != LoadState::Ready {
            sender.oneshot_command(async move {
                relm4::tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                ModsCmdOutput::ShowLoading { request_id }
            });
        }
    }

    fn spawn_toggle_mod(
        &mut self,
        sender: &ComponentSender<Self>,
        file_name: String,
        enabled: bool,
    ) {
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.busy = true;

        sender.oneshot_command(async move {
            let target_name = file_name.clone();
            let result = relm4::tokio::task::spawn_blocking(move || {
                craftport_core::mods::set_mod_enabled(&mods_dir, &target_name, enabled)
                    .map_err(|err| err.to_i18n())
            })
            .await;

            let result = match result {
                Ok(res) => res,
                Err(err) => Err(err.to_string()),
            };

            ModsCmdOutput::ModToggled {
                request_id,
                file_name,
                result,
            }
        });
    }

    fn spawn_batch_toggle(
        &mut self,
        sender: &ComponentSender<Self>,
        file_names: Vec<String>,
        enabled: bool,
    ) {
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.busy = true;

        sender.oneshot_command(async move {
            let result = relm4::tokio::task::spawn_blocking(move || {
                craftport_core::mods::set_mods_enabled(&mods_dir, &file_names, enabled)
            })
            .await
            .unwrap_or_else(|err| {
                error!("Background batch mod toggle task failed: {err}");
                BatchModResult {
                    succeeded: Vec::new(),
                    skipped: Vec::new(),
                    failed: Vec::new(),
                }
            });

            ModsCmdOutput::BatchToggled {
                request_id,
                enabled,
                result,
            }
        });
    }

    fn spawn_delete(&mut self, sender: &ComponentSender<Self>, file_names: Vec<String>) {
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.busy = true;

        sender.oneshot_command(async move {
            let result = relm4::tokio::task::spawn_blocking(move || {
                craftport_core::mods::delete_mods(&mods_dir, &file_names)
            })
            .await
            .unwrap_or_else(|err| {
                error!("Background mod delete task failed: {err}");
                BatchModResult {
                    succeeded: Vec::new(),
                    skipped: Vec::new(),
                    failed: Vec::new(),
                }
            });

            ModsCmdOutput::Deleted { request_id, result }
        });
    }

    fn spawn_import(&mut self, sender: &ComponentSender<Self>, paths: Vec<PathBuf>) {
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.busy = true;

        sender.oneshot_command(async move {
            let result = relm4::tokio::task::spawn_blocking(move || {
                craftport_core::mods::import_mods(&mods_dir, &paths)
            })
            .await
            .unwrap_or_else(|err| {
                error!("Background mod import task failed: {err}");
                BatchModResult {
                    succeeded: Vec::new(),
                    skipped: Vec::new(),
                    failed: Vec::new(),
                }
            });

            ModsCmdOutput::Imported { request_id, result }
        });
    }

    fn present_delete_dialog(
        &self,
        names: Vec<String>,
        sender: &ComponentSender<Self>,
        root: &gtk::Stack,
    ) {
        let body = if names.len() == 1 {
            t!(
                "instance-mods-delete-dialog-body-single",
                "Are you sure you want to delete \"{name}\"?",
                name = names[0]
            )
        } else {
            t!(
                "instance-mods-delete-dialog-body-multiple",
                "Are you sure you want to delete {count} selected mods?",
                count = names.len()
            )
        };

        let dialog = adw::AlertDialog::builder()
            .heading(t!("instance-mods-delete-dialog-heading", "Delete Mods"))
            .body(body)
            .default_response("cancel")
            .close_response("cancel")
            .build();

        dialog.add_response(
            "cancel",
            &t!("instance-mods-delete-dialog-cancel", "Cancel"),
        );
        dialog.add_response(
            "delete",
            &t!("instance-mods-delete-dialog-confirm", "Delete"),
        );
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);

        let sender = sender.clone();
        dialog.connect_response(Some("delete"), move |_, _| {
            sender.input(ModsInput::ConfirmDelete(names.clone()));
        });

        dialog.present(Some(root));
    }

    fn open_import_dialog(&self, sender: &ComponentSender<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&t!(
            "instance-mods-import-filter",
            "Mod Files (*.jar, *.jar.disabled)"
        )));
        filter.add_pattern("*.jar");
        filter.add_pattern("*.JAR");
        filter.add_pattern("*.jar.disabled");
        filter.add_pattern("*.JAR.DISABLED");

        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);

        let dialog = gtk::FileDialog::builder()
            .title(t!("instance-mods-import-dialog-title", "Import Mods"))
            .filters(&filters)
            .default_filter(&filter)
            .build();

        let window = relm4::main_application().active_window();
        let sender = sender.clone();

        dialog.open_multiple(window.as_ref(), gtk::gio::Cancellable::NONE, move |res| {
            let Ok(files) = res else {
                return;
            };

            let mut paths = Vec::new();
            for i in 0..files.n_items() {
                if let Some(path) = files
                    .item(i)
                    .and_then(|obj| obj.downcast::<gtk::gio::File>().ok())
                    .and_then(|file| file.path())
                {
                    paths.push(path);
                }
            }

            if !paths.is_empty() {
                sender.input(ModsInput::ImportFiles(paths));
            }
        });
    }

    fn find_mod_index(&self, file_name: &str) -> Option<u32> {
        (0..self.mod_list.len()).find(|&i| {
            self.mod_list
                .get(i)
                .is_some_and(|item| item.borrow().entry.file_name == file_name)
        })
    }
    /// Search based on jar name, ignore .disabled
    fn find_mod_index_by_jar(&self, jar_name: &str) -> Option<u32> {
        (0..self.mod_list.len()).find(|&i| {
            self.mod_list
                .get(i)
                .is_some_and(|item| item.borrow().entry.jar_name == jar_name)
        })
    }

    fn replace_row(&mut self, pos: u32, entry: ModEntry, sender: &ComponentSender<Self>) {
        self.mod_list.remove(pos);

        self.mod_list.insert(pos, self.make_row_item(entry, sender));
    }

    fn format_batch_toggle_toast(enabled: bool, result: &BatchModResult) -> String {
        let succeeded = result.succeeded.len();
        let failed = result.failed.len();

        if failed == 0 && succeeded == 0 {
            return if enabled {
                t!(
                    "instance-mods-toast-already-enabled",
                    "Selected mods are already enabled"
                )
            } else {
                t!(
                    "instance-mods-toast-already-disabled",
                    "Selected mods are already disabled"
                )
            };
        }

        if failed == 0 {
            if enabled {
                t!(
                    "instance-mods-toast-enabled-count",
                    "Enabled {count} mods",
                    count = succeeded
                )
            } else {
                t!(
                    "instance-mods-toast-disabled-count",
                    "Disabled {count} mods",
                    count = succeeded
                )
            }
        } else if enabled {
            t!(
                "instance-mods-toast-enabled-partial",
                "Enabled {succeeded} mods, {failed} failed",
                succeeded = succeeded,
                failed = failed
            )
        } else {
            t!(
                "instance-mods-toast-disabled-partial",
                "Disabled {succeeded} mods, {failed} failed",
                succeeded = succeeded,
                failed = failed
            )
        }
    }

    fn format_delete_toast(result: &BatchModResult) -> String {
        let succeeded = result.succeeded.len();
        let failed = result.failed.len();

        if failed == 0 {
            t!(
                "instance-mods-toast-deleted-count",
                "Deleted {count} mods",
                count = succeeded
            )
        } else if succeeded == 0 {
            if let Some((_, err)) = result.failed.first() {
                err.to_i18n()
            } else {
                t!("instance-mods-toast-delete-failed", "Failed to delete mods")
            }
        } else {
            t!(
                "instance-mods-toast-deleted-partial",
                "Deleted {succeeded} mods, {failed} failed",
                succeeded = succeeded,
                failed = failed
            )
        }
    }

    fn format_import_toast(result: &BatchModResult) -> String {
        let succeeded = result.succeeded.len();
        let skipped = result.skipped.len();
        let failed = result.failed.len();

        if failed == 0 && succeeded == 0 && skipped > 0 {
            t!(
                "instance-mods-toast-import-skipped",
                "Skipped {count} mods already in this instance",
                count = skipped
            )
        } else if failed == 0 {
            t!(
                "instance-mods-toast-imported-count",
                "Imported {count} mods",
                count = succeeded
            )
        } else if succeeded == 0 {
            if let Some((_, err)) = result.failed.first() {
                err.to_i18n()
            } else {
                t!("instance-mods-toast-import-failed", "Failed to import mods")
            }
        } else {
            t!(
                "instance-mods-toast-imported-partial",
                "Imported {succeeded} mods, {failed} failed",
                succeeded = succeeded,
                failed = failed
            )
        }
    }

    fn format_batch_update_toast(result: &BatchModUpdateResult) -> String {
        let succeeded = result.succeeded.len();
        let failed = result.failed.len();

        if failed == 0 {
            t!(
                "instance-mods-toast-updated-count",
                "Updated {count} mods",
                count = succeeded
            )
        } else if succeeded == 0 {
            if failed == 1
                && let Some((_, err)) = result.failed.first()
            {
                err.to_i18n()
            } else if failed > 1 {
                t!(
                    "instance-mods-toast-update-failed-count",
                    "{count} mod updates failed",
                    count = failed
                )
            } else {
                t!("instance-mods-toast-update-failed", "Failed to update mods")
            }
        } else {
            t!(
                "instance-mods-toast-updated-partial",
                "Updated {succeeded} mods, {failed} failed",
                succeeded = succeeded,
                failed = failed
            )
        }
    }

    fn finish_batch(
        &mut self,
        action: &str,
        toast: String,
        clear_selection: bool,
        result: &BatchModResult,
        sender: &ComponentSender<Self>,
    ) {
        self.busy = false;
        for (name, err) in &result.failed {
            warn!("Failed to {action} mod '{name}': {err}");
        }
        let _ = sender.output(ModsOutput::ShowToast(toast));

        if clear_selection {
            self.selected.borrow_mut().clear();
            self.selection_toggle.set_active(false);
        }
        if !result.succeeded.is_empty() {
            self.spawn_load(sender);
        } else if clear_selection {
            self.rebuild_list(sender);
        }
    }

    /// Remove hidden entries to prevent accidental actions on hidden entries.
    fn prune_hidden_selection(&self) {
        if self.selected.borrow().is_empty() {
            return;
        }

        let visible: HashSet<String> = self.visible_file_names().into_iter().collect();
        self.selected
            .borrow_mut()
            .retain(|name| visible.contains(name));
    }

    fn spawn_metadata_lookup(
        &mut self,
        sender: &ComponentSender<Self>,
        entries: Vec<ModEntry>,
        force_refresh: bool,
    ) {
        let lookup_request_id = self
            .lookup_request_id
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        if entries.is_empty() {
            return;
        }

        let active_id = Arc::clone(&self.lookup_request_id);
        let client = self.client.clone();
        let cache_dir = self.cache_dir.clone();
        let download_source = self.config.read().download_source;

        sender.command(move |out, shutdown| {
            shutdown
                .register(async move {
                    for batch in entries.chunks(METADATA_LOOKUP_BATCH_SIZE) {
                        if active_id.load(Ordering::Acquire) != lookup_request_id {
                            break;
                        }

                        let info = lookup::resolve_mods_metadata(
                            &client,
                            batch,
                            &cache_dir,
                            download_source,
                            force_refresh,
                        )
                        .await;

                        if active_id.load(Ordering::Acquire) != lookup_request_id {
                            break;
                        }

                        if !info.is_empty()
                            && out
                                .send(ModsCmdOutput::MetadataLoaded {
                                    lookup_request_id,
                                    info,
                                })
                                .is_err()
                        {
                            break;
                        }
                    }
                })
                .drop_on_shutdown()
        });
    }

    fn current_update_state(&self) -> Option<std::cell::Ref<'_, InstanceUpdateState>> {
        let id = self.current.as_deref()?;
        std::cell::Ref::filter_map(self.update_states.borrow(), |states| states.get(id)).ok()
    }

    fn spawn_check_updates(&mut self, sender: &ComponentSender<Self>) {
        let Some(instance_id) = self.current.clone() else {
            return;
        };
        let Some((game_version, mod_loader)) = self
            .instances
            .read()
            .instance(&instance_id)
            .map(|ins| (ins.config.game_version.clone(), ins.config.mod_loader))
        else {
            return;
        };

        let entries: Vec<ModEntry> = (0..self.mod_list.len())
            .filter_map(|i| self.mod_list.get(i).map(|item| item.borrow().entry.clone()))
            .collect();
        if entries.is_empty() {
            return;
        }

        let check_request_id = {
            let mut states = self.update_states.borrow_mut();
            let state = states.entry(instance_id.clone()).or_default();
            state.checking_updates = true;
            state.check_request_id = state.check_request_id.wrapping_add(1);
            state.check_request_id
        };
        let _ = sender.output(ModsOutput::CheckingUpdates(true));

        let mut known_remote = self.remote_info.borrow().clone();
        let client = self.client.clone();
        let cache_dir = self.cache_dir.clone();
        let download_source = self.config.read().download_source;

        sender.oneshot_command(async move {
            let missing: Vec<ModEntry> = entries
                .iter()
                .filter(|e| !known_remote.contains_key(&e.jar_name))
                .cloned()
                .collect();
            // Try querying first here, to prevent the user from clicking "Check Updates" immediately after entering.
            let resolved_info = if missing.is_empty() {
                HashMap::new()
            } else {
                let resolved = lookup::resolve_mods_metadata(
                    &client,
                    &missing,
                    &cache_dir,
                    download_source,
                    false,
                )
                .await;
                known_remote.extend(resolved.clone());
                resolved
            };

            let result = update::check_mod_updates(
                &client,
                &entries,
                &known_remote,
                &game_version,
                mod_loader,
                &cache_dir,
                download_source,
            )
            .await
            .map_err(|err| err.to_i18n());

            ModsCmdOutput::UpdatesChecked {
                check_request_id,
                instance_id,
                resolved_info,
                result,
            }
        });
    }

    fn merge_remote_info(&self, info: HashMap<String, ModRemoteInfo>) {
        let mut changed = false;
        {
            let mut remote_info = self.remote_info.borrow_mut();
            for (jar_name, remote) in info {
                if remote_info.get(&jar_name) != Some(&remote) {
                    remote_info.insert(jar_name, remote);
                    changed = true;
                }
            }
        }

        if changed {
            // Wake visible rows so they can update themselves in place.
            self.metadata_notify.notify_waiters();

            // Re-run search filter so newly resolved titles can match the current query.
            if !self.filter_state.borrow().query.trim().is_empty() {
                self.mod_list.notify_filter_changed(0);
            }
        }
    }

    fn is_checking_updates(&self) -> bool {
        self.current_update_state()
            .is_some_and(|s| s.checking_updates)
    }

    fn banner_revealed(&self) -> bool {
        self.current_update_state()
            .is_some_and(|s| !s.updates.is_empty() || s.batch_updating.is_some())
    }
    fn banner_title(&self) -> String {
        let Some(state) = self.current_update_state() else {
            return String::new();
        };

        if let Some((done, total)) = state.batch_updating {
            return t!(
                "instance-mods-banner-updating",
                "Updating mods ({done}/{total})...",
                done = done,
                total = total
            );
        }

        let total = state.updates.len();
        let has_direct = state
            .updates
            .values()
            .any(|u| matches!(u.download, ModUpdateDownload::Direct(_)));

        if has_direct {
            t!(
                "instance-mods-banner-updates-available",
                "{count} mod updates available",
                count = total
            )
        } else {
            t!(
                "instance-mods-banner-manual-updates",
                "{count} mod updates require manual download",
                count = total
            )
        }
    }

    fn banner_button_label(&self) -> Option<String> {
        let state = self.current_update_state()?;
        if state.batch_updating.is_some() {
            return None;
        }

        let has_direct = state
            .updates
            .values()
            .any(|u| matches!(u.download, ModUpdateDownload::Direct(_)));

        has_direct.then(|| t!("instance-mods-banner-update-all", "Update All"))
    }

    fn spawn_update_all(&mut self, sender: &ComponentSender<Self>) {
        let Some(instance_id) = self.current.clone() else {
            return;
        };
        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        let updates: Vec<ModUpdate> = {
            let mut states = self.update_states.borrow_mut();
            let Some(state) = states.get_mut(&instance_id) else {
                return;
            };
            if state.batch_updating.is_some() {
                return;
            }

            let list: Vec<ModUpdate> = state
                .updates
                .values()
                .filter(|u| {
                    matches!(u.download, ModUpdateDownload::Direct(_))
                        && !state.updating.contains(&u.entry.jar_name)
                })
                .cloned()
                .collect();

            if list.is_empty() {
                return;
            }

            for u in &list {
                state.updating.insert(u.entry.jar_name.clone());
            }
            state.batch_updating = Some((0, list.len()));
            list
        };
        let total = updates.len();

        self.update_notify.notify_waiters();

        let client = self.bulk_client.clone();
        let cfg = self.config.read().clone();
        let ui_sender = sender.input_sender().clone();

        let stage_labels = vec![t!("tasks-stage-updating-mods", "Updating mods")];
        let title = t!(
            "tasks-update-mods",
            "Update mods ({instance})",
            instance = instance_id.clone()
        );

        struct CancelGuard {
            finished: bool,
            instance_id: String,
            ui_sender: relm4::Sender<ModsInput>,
        }
        impl Drop for CancelGuard {
            fn drop(&mut self) {
                if !self.finished {
                    let _ = self.ui_sender.send(ModsInput::BatchUpdateCancelled {
                        instance_id: std::mem::take(&mut self.instance_id),
                    });
                }
            }
        }

        self.tasks
            .submit_once(title, stage_labels, move |task_id, task_mgr| {
                let client = client.clone();
                let mods_dir = mods_dir.clone();
                let updates = updates.clone();
                let ui_sender = ui_sender.clone();
                let instance_id = instance_id.clone();
                let download_source = cfg.download_source;
                let max_concurrent = cfg.max_concurrent_downloads;

                async move {
                    let mut guard = CancelGuard {
                        finished: false,
                        instance_id: instance_id.clone(),
                        ui_sender: ui_sender.clone(),
                    };

                    task_mgr.start_stage(task_id, 0);
                    task_mgr.update_stage(task_id, 0, 0, total as u64, None);

                    let result = update::apply_mod_updates(
                        &client,
                        &mods_dir,
                        &updates,
                        download_source,
                        max_concurrent,
                        |prog| {
                            task_mgr.update_stage(
                                task_id,
                                0,
                                prog.completed as u64,
                                prog.total as u64,
                                None,
                            );
                            let _ = ui_sender.send(ModsInput::BatchUpdateProgress {
                                instance_id: instance_id.clone(),
                                progress: prog,
                            });
                        },
                    )
                    .await;

                    guard.finished = true;

                    let err_msg = (!result.failed.is_empty()).then(|| {
                        t!(
                            "instance-mods-toast-update-failed-count",
                            "{count} mod updates failed",
                            count = result.failed.len()
                        )
                    });
                    let _ = ui_sender.send(ModsInput::BatchUpdateFinished {
                        instance_id,
                        result,
                    });

                    match err_msg {
                        Some(msg) => Err(msg),
                        None => Ok(()),
                    }
                }
            });
    }

    fn make_row_item(&self, entry: ModEntry, sender: &ComponentSender<Self>) -> ModRowItem {
        ModRowItem {
            entry,
            sender: sender.clone(),
            selection_toggle: self.selection_toggle.clone(),
            selected: Rc::clone(&self.selected),
            remote: Rc::clone(&self.remote_info),
            icon_cache: Arc::clone(&self.icon_cache),
            metadata_notify: Rc::clone(&self.metadata_notify),
            instance_id: self.current.clone().unwrap_or_default(),
            update_states: Rc::clone(&self.update_states),
            update_notify: Rc::clone(&self.update_notify),
        }
    }

    fn activate_update(&mut self, jar_name: String, sender: &ComponentSender<Self>) {
        let Some(instance_id) = self.current.clone() else {
            return;
        };
        let Some(update) = self
            .update_states
            .borrow()
            .get(&instance_id)
            .and_then(|s| s.updates.get(&jar_name).cloned())
        else {
            return;
        };

        let file = match update.download {
            ModUpdateDownload::Direct(file) => file,
            ModUpdateDownload::Manual { page_url, filename } => {
                if let Err(err) = gtk::gio::AppInfo::launch_default_for_uri(
                    &page_url,
                    gtk::gio::AppLaunchContext::NONE,
                ) {
                    error!("Failed to open CurseForge download page '{page_url}': {err}");
                    let _ = sender.output(ModsOutput::ShowToast(t!(
                        "instance-mods-toast-open-url-failed",
                        "Failed to open browser: {err}",
                        err = err
                    )));
                } else {
                    let _ = sender.output(ModsOutput::ShowToast(t!(
                        "instance-mods-toast-manual-update",
                        "Opened download page for {file}. Drop the downloaded .jar here to update.",
                        file = filename
                    )));
                }
                return;
            }
        };

        let Some(mods_dir) = self.mods_dir() else {
            return;
        };

        {
            let mut states = self.update_states.borrow_mut();
            let Some(state) = states.get_mut(&instance_id) else {
                return;
            };
            if state.batch_updating.is_some() || !state.updating.insert(jar_name.clone()) {
                return;
            }
        }
        self.update_notify.notify_waiters();

        struct CancelGuard {
            finished: bool,
            instance_id: String,
            jar_name: String,
            ui_sender: relm4::Sender<ModsInput>,
        }
        impl Drop for CancelGuard {
            fn drop(&mut self) {
                if !self.finished {
                    let _ = self.ui_sender.send(ModsInput::ModUpdateCancelled {
                        instance_id: std::mem::take(&mut self.instance_id),
                        jar_name: std::mem::take(&mut self.jar_name),
                    });
                }
            }
        }

        let client = self.bulk_client.clone();
        let download_source = self.config.read().download_source;
        let ui_sender = sender.input_sender().clone();
        let stage_labels = vec![t!("tasks-stage-downloading-mod", "Downloading mod")];
        let title = t!("tasks-update-mod", "Update {name}", name = update.title);

        self.tasks
            .submit_once(title, stage_labels, move |task_id, task_mgr| {
                let client = client.clone();
                let mods_dir = mods_dir.clone();
                let entry = update.entry.clone();
                let file = file.clone();
                let instance_id = instance_id.clone();
                let jar_name = jar_name.clone();
                let ui_sender = ui_sender.clone();

                async move {
                    let mut guard = CancelGuard {
                        finished: false,
                        instance_id: instance_id.clone(),
                        jar_name: jar_name.clone(),
                        ui_sender: ui_sender.clone(),
                    };

                    task_mgr.start_stage(task_id, 0);
                    let reporter = task_mgr.stage_reporter(task_id, 0);

                    let result = update::apply_mod_update(
                        &client,
                        &mods_dir,
                        &entry,
                        &file,
                        download_source,
                        |done, total| reporter.report(done, total),
                    )
                    .await
                    .map_err(|err| err.to_i18n());

                    guard.finished = true;
                    let task_res = result.as_ref().map(|_| ()).map_err(Clone::clone);

                    let _ = ui_sender.send(ModsInput::ModUpdateFinished {
                        instance_id,
                        old_jar_name: jar_name,
                        result,
                    });

                    task_res
                }
            });
    }
}

#[relm4::component(pub)]
impl Component for ModsPage {
    type Init = ModsInit;
    type Input = ModsInput;
    type Output = ModsOutput;
    type CommandOutput = ModsCmdOutput;

    view! {
        #[root]
        gtk::Stack {
            set_transition_type: gtk::StackTransitionType::Crossfade,
            set_transition_duration: 150,

            add_named[Some("unsupported")] = &adw::StatusPage {
                add_css_class: "compact",
                set_icon_name: Some("action-unavailable-symbolic"),
                #[watch]
                set_title: &t!("instance-mods-unsupported-title", "Mods Not Supported"),
                #[watch]
                set_description: Some(&t!(
                    "instance-mods-unsupported-description",
                    "Vanilla instances do not support mods. Use Fabric, Quilt, Forge, or NeoForge instead."
                )),
            },

            add_named[Some("supported")] = &gtk::Box {
                set_orientation: gtk::Orientation::Vertical,

                // Support batch drag-and-drop mod import
                add_controller = gtk::DropTarget::new(
                    gtk::glib::Type::INVALID,
                    gtk::gdk::DragAction::COPY,
                ) {
                    set_types: &[
                        gtk::gdk::FileList::static_type(),
                        gtk::gio::File::static_type(),
                    ],

                    connect_drop[sender] => move |_, value, _, _| {
                        let mut paths = Vec::new();
                        if let Ok(files) = value.get::<gtk::gdk::FileList>() {
                            for file in files.files() {
                                if let Some(path) = file.path() {
                                    paths.push(path);
                                }
                            }
                        } else if let Ok(file) = value.get::<gtk::gio::File>()
                            && let Some(path) = file.path()
                        {
                            paths.push(path);
                        }

                        if paths.is_empty() {
                            false
                        } else {
                            sender.input(ModsInput::ImportFiles(paths));
                            true
                        }
                    },
                },

                // Update banner
                adw::Banner {
                    add_css_class: "update-banner",
                    set_action_name: Some("mods.update-all"),
                    #[watch]
                    set_revealed: model.banner_revealed(),
                    #[watch]
                    set_title: &model.banner_title(),
                    #[watch]
                    set_button_label: model.banner_button_label().as_deref(),
                    set_button_style: adw::BannerButtonStyle::Suggested,
                },


                // Top search, filter, refresh, and selection-mode toolbar
                adw::Clamp {
                    set_maximum_size: 720,
                    set_margin_top: 24,
                    set_margin_start: 12,
                    set_margin_end: 12,

                    gtk::Box {
                        set_spacing: 8,

                        #[name = "search_entry"]
                        gtk::SearchEntry {
                            set_hexpand: true,
                            #[watch]
                            set_placeholder_text: Some(&t!("instance-mods-search-placeholder", "Search mods...")),
                            connect_search_changed[sender] => move |entry| {
                                sender.input(ModsInput::SearchChanged(entry.text().to_string()));
                            },
                        },

                        #[name = "filter_group"]
                        adw::ToggleGroup {
                            connect_active_name_notify[sender] => move |group| {
                                let filter = ModStatusFilter::from_toggle_name(group.active_name().as_deref());
                                sender.input(ModsInput::FilterChanged(filter));
                            },

                            #[wrap(Clone::clone)]
                            add = &adw::Toggle {
                                set_name: Some(ModStatusFilter::All.as_str()),
                                #[watch]
                                set_label: Some(&ModStatusFilter::All.title()),
                            },

                            #[wrap(Clone::clone)]
                            add = &adw::Toggle {
                                set_name: Some(ModStatusFilter::Enabled.as_str()),
                                #[watch]
                                set_label: Some(&ModStatusFilter::Enabled.title()),
                            },

                            #[wrap(Clone::clone)]
                            add = &adw::Toggle {
                                  set_name: Some(ModStatusFilter::Disabled.as_str()),
                                  #[watch]
                                set_label: Some(&ModStatusFilter::Disabled.title()),
                            },

                            set_active_name: Some(ModStatusFilter::All.as_str()),
                        },

                        gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            #[watch]
                            set_tooltip_text: Some(&t!("instance-mods-refresh-tooltip", "Refresh mod list")),
                            #[watch]
                            set_sensitive: !model.is_busy(),
                            connect_clicked => ModsInput::Reload,
                        },

                        #[local_ref]
                        selection_toggle -> gtk::ToggleButton {
                            set_icon_name: "selection-mode-symbolic",
                            #[watch]
                            set_tooltip_text: Some(&t!("instance-mods-select-tooltip", "Select mods")),
                            #[watch]
                            set_sensitive: !model.mod_list.is_empty() && !model.is_busy(),

                            connect_toggled[sender] => move |btn| {
                                sender.input(ModsInput::SelectionModeChanged(btn.is_active()));
                            },

                        },

                    },

                },

                // Main content stack
                gtk::Stack {
                    set_vexpand: true,
                    set_transition_type: gtk::StackTransitionType::Crossfade,
                    set_transition_duration: 150,

                    add_named[Some("loading")] = &gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_halign: gtk::Align::Center,
                        set_valign: gtk::Align::Center,
                        set_spacing: 12,

                        adw::Spinner {
                            set_width_request: 32,
                            set_height_request: 32,
                        },

                        gtk::Label {
                            add_css_class: "dim-label",
                            #[watch]
                            set_label: &t!("instance-mods-loading", "Loading mods..."),
                        },

                    },

                    add_named[Some("idle")] = &gtk::Box {},

                    add_named[Some("empty")] = &adw::StatusPage {
                        add_css_class: "compact",
                        set_icon_name: Some("application-x-addon-symbolic"),

                        #[watch]
                        set_title: &t!("instance-mods-empty-title", "No Mods Installed"),
                        #[watch]
                        set_description: Some(&t!(
                            "instance-mods-empty-description",
                            "Import .jar files or drag and drop them here to install mods"
                        )),

                        #[wrap(Some)]
                        set_child = &gtk::Box {
                            set_orientation: gtk::Orientation::Horizontal,
                            set_halign: gtk::Align::Center,
                            set_spacing: 12,

                            gtk::Button {
                                add_css_class: "pill",
                                add_css_class: "suggested-action",
                                #[watch]
                                set_label: &t!("instance-mods-download", "Get Mods"),
                                connect_clicked => ModsInput::OpenModDownload(String::new()),
                            },

                            gtk::Button {
                                add_css_class: "pill",
                                #[watch]
                                set_sensitive: !model.is_busy(),
                                #[watch]
                                set_label: &t!("instance-mods-button-import", "Import Mods"),
                                connect_clicked => ModsInput::OpenImportDialog,
                            },
                        },

                    },

                    add_named[Some("no-match")] = &adw::StatusPage {
                        add_css_class: "compact",
                        set_icon_name: Some("edit-find-symbolic"),
                        #[watch]
                        set_title: &t!("instance-mods-no-match-title", "No Matching Mods"),
                        #[watch]
                        set_description: Some(&t!(
                            "instance-mods-no-match-description",
                            "Try adjusting your search or filter"
                        )),

                        #[wrap(Some)]
                            set_child = &gtk::Button {
                            set_halign: gtk::Align::Center,
                            add_css_class: "pill",
                            add_css_class: "suggested-action",
                            #[watch]
                            set_label: &t!("instance-mods-download", "Get Mods"),
                            connect_clicked => ModsInput::OpenModDownloadCurrent,
                        },

                    },

                    add_named[Some("error")] = &adw::StatusPage {
                        add_css_class: "compact",
                        set_icon_name: Some("dialog-error-symbolic"),
                        #[watch]
                        set_title: &t!("instance-mods-error-title", "Failed to Load Mods"),
                        #[watch]
                        set_description: Some(&gtk::glib::markup_escape_text(model.error_message())),

                        #[wrap(Some)]
                        set_child = &gtk::Button {
                            set_halign: gtk::Align::Center,
                            add_css_class: "pill",
                            add_css_class: "suggested-action",
                            #[watch]
                            set_sensitive: !model.is_busy(),
                            #[watch]
                            set_label: &t!("instance-mods-button-retry", "Retry"),
                            connect_clicked => ModsInput::Reload,
                        },
                    },

                    add_named[Some("list")] = &gtk::ScrolledWindow {
                        set_vexpand: true,
                        set_hscrollbar_policy: gtk::PolicyType::Never,
                        set_margin_top: 12,
                        set_margin_bottom: 12,

                        #[name = "list_clamp"]
                        adw::ClampScrollable {
                            set_maximum_size: 720,
                            set_margin_start: 12,
                            set_margin_end: 12,

                            #[watch]
                            set_sensitive: !model.is_busy(),
                        },
                    } ,

                    #[watch]
                    set_visible_child_name: model.content_page(),

                },

                // Bottom batch action bar (revealed only in selection mode)
                gtk::ActionBar {
                    #[watch]
                    set_revealed: model.selection_toggle.is_active() && !model.mod_list.is_empty(),

                    pack_start = &gtk::Button {
                        #[watch]
                        set_label: &model.select_all_label(),
                        #[watch]
                        set_sensitive: model.has_visible_mods() && !model.is_busy(),
                        connect_clicked => ModsInput::ToggleSelectAll,
                    },

                    pack_start = &gtk::Label {
                        add_css_class: "dim-label",
                        add_css_class: "caption",
                        #[watch]
                        set_label: &model.selected_count_label(),
                    },

                    pack_end = &gtk::Button {
                        add_css_class: "destructive-action",
                        #[watch]
                        set_label: &t!("instance-mods-action-delete", "Delete"),
                        #[watch]
                        set_sensitive: model.has_selection() && !model.is_busy(),
                        connect_clicked => ModsInput::DeleteSelected,
                    },

                    pack_end = &gtk::Button {
                        #[watch]
                        set_label: &t!("instance-mods-action-disable", "Disable"),
                        #[watch]
                        set_sensitive: model.has_selection() && !model.is_busy(),
                        connect_clicked => ModsInput::SetSelectedEnabled(false),
                    },

                    pack_end = &gtk::Button {
                        #[watch]
                        set_label: &t!("instance-mods-action-enable", "Enable"),
                        #[watch]
                        set_sensitive: model.has_selection() && !model.is_busy(),
                        connect_clicked => ModsInput::SetSelectedEnabled(true),
                    },

                },

            },

            #[watch]
            set_visible_child_name: if model.is_vanilla() { "unsupported" } else { "supported" },

        },
    }

    fn post_view() {
        model.update_all_action.set_enabled(
            !model.is_busy() && !model.is_checking_updates() && !model.selection_toggle.is_active(),
        );
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let filter_state = Rc::new(RefCell::new(ModFilterState::default()));

        let mut mod_list: TypedListView<ModRowItem, gtk::NoSelection> = TypedListView::new();
        mod_list.view.add_css_class("navigation-sidebar");
        mod_list.view.add_css_class("mod-list");

        mod_list.add_filter({
            let state = Rc::clone(&filter_state);
            move |item| match state.try_borrow() {
                Ok(state) => {
                    let remote_map = item.remote.try_borrow().ok();
                    let remote = remote_map
                        .as_deref()
                        .and_then(|map| map.get(&item.entry.jar_name));

                    Self::matches_mod_entry(&item.entry, &state.query, state.status, remote)
                }
                Err(_) => true,
            }
        });

        init.config
            .subscribe(sender.input_sender(), |_| ModsInput::Refresh);

        let update_all = {
            let sender = sender.clone();
            RelmAction::<UpdateAllAction>::new_stateless(move |_| {
                sender.input(ModsInput::UpdateAll);
            })
        };
        let update_all_action = update_all.gio_action().clone();
        let mut group = RelmActionGroup::<ModsActionGroup>::new();
        group.add_action(update_all);
        group.register_for_widget(&root);

        let model = Self {
            instances: init.instances,
            bulk_client: init.bulk_client,
            tasks: init.tasks,
            current: None,
            mod_list,
            filter_state,
            selection_toggle: gtk::ToggleButton::new(),
            selected: Rc::new(RefCell::new(HashSet::new())),
            state: LoadState::Idle,
            busy: false,
            request_id: 0,
            config: init.config,
            client: init.client,
            cache_dir: init.cache_dir,
            icon_cache: init.icon_cache,
            remote_info: Rc::new(RefCell::new(HashMap::new())),
            lookup_request_id: Arc::new(AtomicU64::new(0)),
            metadata_notify: Rc::new(Notify::new()),
            update_states: Rc::new(RefCell::new(HashMap::new())),
            update_notify: Rc::new(Notify::new()),
            update_all_action,
        };

        let selection_toggle = &model.selection_toggle;
        let widgets = view_output!();

        widgets.list_clamp.set_child(Some(&model.mod_list.view));

        ComponentParts { model, widgets }
    }

    // Don't return early
    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            ModsInput::SetCurrentInstance(id) => {
                self.current = Some(id);

                let _ = sender.output(ModsOutput::CheckingUpdates(self.is_checking_updates()));
                self.request_id = self.request_id.wrapping_add(1);
                self.busy = false;
                self.selected.borrow_mut().clear();
                self.selection_toggle.set_active(false);
                self.lookup_request_id.fetch_add(1, Ordering::AcqRel);
                self.remote_info.borrow_mut().clear();
                self.scroll_to_top();

                if let Ok(mut state) = self.filter_state.try_borrow_mut() {
                    state.query.clear();
                    state.status = ModStatusFilter::All;
                }

                widgets.search_entry.set_text("");
                widgets
                    .filter_group
                    .set_active_name(Some(ModStatusFilter::All.as_str()));

                self.mod_list.clear();

                self.state = LoadState::Idle;

                // No need to spawn a list-loading task here, since one already runs on enter.
            }
            ModsInput::Reload => {
                // Do not call the is busy function directly
                if !self.is_vanilla()
                    && !self.busy
                    && (self.state == LoadState::Idle || !self.is_busy())
                {
                    self.spawn_load(&sender);
                }
            }
            ModsInput::Refresh => {
                // Re-bind rows so localized tooltips (e.g. Delete) update on language change.
                if !self.mod_list.is_empty() {
                    self.rebuild_list(&sender);
                }
            }
            ModsInput::SearchChanged(query) => {
                if let Ok(mut state) = self.filter_state.try_borrow_mut() {
                    state.query = query;
                }
                self.mod_list.notify_filter_changed(0);
                self.prune_hidden_selection();
            }

            ModsInput::FilterChanged(status) => {
                if let Ok(mut state) = self.filter_state.try_borrow_mut() {
                    state.status = status;
                }
                self.mod_list.notify_filter_changed(0);
                self.prune_hidden_selection();
            }
            ModsInput::OpenModDownload(query) => {
                let _ = sender.output(ModsOutput::OpenModDownload(query));
            }
            ModsInput::OpenModDownloadCurrent => {
                let query = self
                    .filter_state
                    .try_borrow()
                    .map(|s| s.query.clone())
                    .unwrap_or_default();
                let _ = sender.output(ModsOutput::OpenModDownload(query));
            }
            ModsInput::SelectionModeChanged(active) => {
                if !active {
                    let had_selection = !self.selected.borrow().is_empty();
                    self.selected.borrow_mut().clear();
                    // Reset visible CheckButtons so stale checkmarks won't reappear next time.
                    if had_selection {
                        self.rebuild_list(&sender);
                    }
                }
            }

            ModsInput::ToggleSelect {
                file_name,
                selected,
            } => {
                if selected {
                    self.selected.borrow_mut().insert(file_name);
                } else {
                    self.selected.borrow_mut().remove(&file_name);
                }
            }

            ModsInput::ToggleSelectAll => {
                let visible = self.visible_file_names();
                let all_selected = self.all_visible_selected();
                {
                    let mut selected = self.selected.borrow_mut();
                    if all_selected {
                        for name in &visible {
                            selected.remove(name);
                        }
                    } else {
                        selected.extend(visible);
                    }
                }
                self.rebuild_list(&sender);
            }

            ModsInput::SetModEnabled { file_name, enabled } => {
                if !self.is_busy() {
                    self.spawn_toggle_mod(&sender, file_name, enabled);
                }
            }

            ModsInput::SetSelectedEnabled(enabled) => {
                if !self.is_busy() {
                    let names: Vec<String> = self.selected.borrow().iter().cloned().collect();
                    if !names.is_empty() {
                        self.spawn_batch_toggle(&sender, names, enabled);
                    }
                }
            }
            ModsInput::DeleteSelected => {
                if !self.is_busy() {
                    let names: Vec<String> = self.selected.borrow().iter().cloned().collect();
                    if !names.is_empty() {
                        self.present_delete_dialog(names, &sender, root);
                    }
                }
            }

            ModsInput::RequestDelete(names) => {
                if !names.is_empty() && !self.is_busy() {
                    self.present_delete_dialog(names, &sender, root);
                }
            }

            ModsInput::ConfirmDelete(names) => {
                if !names.is_empty() && !self.is_busy() {
                    self.spawn_delete(&sender, names);
                }
            }

            ModsInput::OpenImportDialog => {
                if !self.is_vanilla() && !self.is_busy() {
                    self.open_import_dialog(&sender);
                }
            }

            ModsInput::ImportFiles(paths) => {
                if !self.is_vanilla() && !self.is_busy() && !paths.is_empty() {
                    self.spawn_import(&sender, paths);
                }
            }

            ModsInput::CheckUpdates => {
                if !self.is_vanilla() && !self.is_busy() && !self.is_checking_updates() {
                    self.spawn_check_updates(&sender);
                }
            }

            ModsInput::UpdateAll => {
                if !self.is_busy() && !self.is_checking_updates() {
                    self.spawn_update_all(&sender);
                }
            }

            ModsInput::BatchUpdateProgress {
                instance_id,
                progress,
            } => {
                let mut has_updated_entry = false;
                if let Some(state) = self.update_states.borrow_mut().get_mut(&instance_id) {
                    state.updating.remove(&progress.jar_name);
                    state.batch_updating = Some((progress.completed, progress.total));
                    if progress.entry.is_some() {
                        state.updates.remove(&progress.jar_name);
                        has_updated_entry = true;
                    }
                }

                if self.current.as_deref() == Some(instance_id.as_str()) {
                    if has_updated_entry
                        && let Some(new_entry) = progress.entry
                        && let Some(pos) = self.find_mod_index_by_jar(&progress.jar_name)
                    {
                        // Guard against mods with the same name but different versions.
                        {
                            let mut remote_info = self.remote_info.borrow_mut();
                            remote_info.remove(&progress.jar_name);
                            remote_info.remove(&new_entry.jar_name);
                        }
                        // The local name is temporarily displayed here after the update completes.
                        self.replace_row(pos, new_entry, &sender);
                    }
                    self.update_notify.notify_waiters();
                }
            }

            ModsInput::BatchUpdateFinished {
                instance_id,
                result,
            } => {
                if let Some(state) = self.update_states.borrow_mut().get_mut(&instance_id) {
                    state.batch_updating = None;
                    for (old_jar, _) in &result.succeeded {
                        state.updates.remove(old_jar);
                        state.updating.remove(old_jar);
                    }
                    for (jar, _) in &result.failed {
                        state.updating.remove(jar);
                    }
                }

                for (name, err) in &result.failed {
                    warn!("Failed to update mod '{name}': {err}");
                }

                let succeeded = result.succeeded.len();
                let failed = result.failed.len();
                if succeeded > 0 || failed > 0 {
                    let toast = Self::format_batch_update_toast(&result);
                    let _ = sender.output(ModsOutput::ShowToast(toast));
                }

                if self.current.as_deref() == Some(instance_id.as_str()) {
                    self.update_notify.notify_waiters();
                    if !result.succeeded.is_empty() {
                        let mut remote_info = self.remote_info.borrow_mut();
                        for (old_jar, _) in &result.succeeded {
                            remote_info.remove(old_jar);
                        }
                        drop(remote_info);

                        let entries: Vec<ModEntry> =
                            result.succeeded.into_iter().map(|(_, e)| e).collect();
                        self.spawn_metadata_lookup(&sender, entries, false);
                    }
                }
            }

            ModsInput::BatchUpdateCancelled { instance_id } => {
                if let Some(state) = self.update_states.borrow_mut().get_mut(&instance_id) {
                    state.batch_updating = None;
                    state.updating.clear();
                }
                if self.current.as_deref() == Some(instance_id.as_str()) {
                    self.update_notify.notify_waiters();
                    // Refresh the metadata that has already been downloaded.
                    let missing: Vec<ModEntry> = {
                        let remote_info = self.remote_info.borrow();
                        (0..self.mod_list.len())
                            .filter_map(|i| self.mod_list.get(i))
                            .map(|item| item.borrow().entry.clone())
                            .filter(|e| !remote_info.contains_key(&e.jar_name))
                            .collect()
                    };
                    if !missing.is_empty() {
                        self.spawn_metadata_lookup(&sender, missing, false);
                    }
                }
            }

            ModsInput::ActivateUpdate(jar_name) => {
                if !self.is_busy() && !self.is_checking_updates() {
                    self.activate_update(jar_name, &sender);
                }
            }

            ModsInput::ModUpdateFinished {
                instance_id,
                old_jar_name,
                result,
            } => {
                if let Some(state) = self.update_states.borrow_mut().get_mut(&instance_id) {
                    state.updating.remove(&old_jar_name);
                    if result.is_ok() {
                        state.updates.remove(&old_jar_name);
                    }
                }

                let is_current = self.current.as_deref() == Some(instance_id.as_str());
                match result {
                    Ok(new_entry) => {
                        let _ = sender.output(ModsOutput::ShowToast(t!(
                            "instance-mods-toast-updated-single",
                            "Updated {name}",
                            name = new_entry.display_name.clone()
                        )));

                        if is_current {
                            {
                                let mut remote_info = self.remote_info.borrow_mut();
                                remote_info.remove(&old_jar_name);
                                remote_info.remove(&new_entry.jar_name);
                            }
                            if let Some(pos) = self.find_mod_index_by_jar(&old_jar_name) {
                                self.replace_row(pos, new_entry.clone(), &sender);
                            }
                            self.update_notify.notify_waiters();
                            self.spawn_metadata_lookup(&sender, vec![new_entry], false);
                        }
                    }
                    Err(err) => {
                        warn!("Failed to update mod '{old_jar_name}': {err}");
                        let _ = sender.output(ModsOutput::ShowToast(err));
                        if is_current {
                            self.update_notify.notify_waiters();
                        }
                    }
                }
            }

            ModsInput::ModUpdateCancelled {
                instance_id,
                jar_name,
            } => {
                if let Some(state) = self.update_states.borrow_mut().get_mut(&instance_id) {
                    state.updating.remove(&jar_name);
                }
                if self.current.as_deref() == Some(instance_id.as_str()) {
                    self.update_notify.notify_waiters();
                }
            }
        }

        self.update_view(widgets, sender);
    }

    fn update_cmd(
        &mut self,
        msg: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            ModsCmdOutput::ModsLoaded { request_id, result } if request_id == self.request_id => {
                self.busy = false;
                match result {
                    Ok(entries) => {
                        let unchanged = self.state == LoadState::Ready
                            && usize::try_from(self.mod_list.len())
                                .is_ok_and(|len| len == entries.len())
                            && (0..self.mod_list.len()).zip(&entries).all(|(i, e)| {
                                self.mod_list
                                    .get(i)
                                    .is_some_and(|item| item.borrow().entry == *e)
                            });

                        if unchanged {
                            return;
                        }

                        // Drop any selected file names that no longer exist on disk.
                        let existing: HashSet<&str> =
                            entries.iter().map(|m| m.file_name.as_str()).collect();

                        self.selected
                            .borrow_mut()
                            .retain(|name| existing.contains(name.as_str()));

                        let existing_jars: HashSet<&str> =
                            entries.iter().map(|m| m.jar_name.as_str()).collect();

                        // Keep some items instead of deleting all to prevent flickering
                        self.remote_info
                            .borrow_mut()
                            .retain(|jar, _| existing_jars.contains(jar.as_str()));

                        if let Some(id) = self.current.as_deref()
                            && let Some(state) = self.update_states.borrow_mut().get_mut(id)
                        {
                            state
                                .updates
                                .retain(|jar, _| existing_jars.contains(jar.as_str()));
                        }

                        let lookup_entries = entries.clone();

                        let was_ready = self.state == LoadState::Ready;

                        let is_empty = entries.is_empty();
                        self.set_entries(entries, &sender);

                        if is_empty {
                            self.selection_toggle.set_active(false);
                        }

                        self.state = LoadState::Ready;

                        if !was_ready {
                            self.scroll_to_top();
                        }

                        self.spawn_metadata_lookup(&sender, lookup_entries, false);
                    }
                    Err(err) => {
                        self.mod_list.clear();
                        self.selected.borrow_mut().clear();
                        self.selection_toggle.set_active(false);
                        self.lookup_request_id.fetch_add(1, Ordering::AcqRel);
                        self.remote_info.borrow_mut().clear();
                        self.state = LoadState::Error(err);
                    }
                }
            }
            ModsCmdOutput::ModToggled {
                request_id,
                file_name,
                result,
            } if request_id == self.request_id => {
                self.busy = false;

                match result {
                    Ok(updated) => {
                        if let Some(pos) = self.find_mod_index(&file_name) {
                            self.replace_row(pos, updated, &sender);
                            self.mod_list.notify_filter_changed(0);
                        }
                    }
                    Err(err) => {
                        let _ = sender.output(ModsOutput::ShowToast(err));
                        // Re-bind the unchanged entry so the switch snaps back to its real state.
                        if let Some(pos) = self.find_mod_index(&file_name)
                            && let Some(unchanged) = self
                                .mod_list
                                .get(pos)
                                .map(|item| item.borrow().entry.clone())
                        {
                            self.replace_row(pos, unchanged, &sender);
                        }
                    }
                }
            }
            ModsCmdOutput::BatchToggled {
                request_id,
                enabled,
                result,
            } if request_id == self.request_id => {
                let toast = Self::format_batch_toggle_toast(enabled, &result);
                self.finish_batch("toggle", toast, true, &result, &sender);
            }

            ModsCmdOutput::Deleted { request_id, result } if request_id == self.request_id => {
                let toast: String = Self::format_delete_toast(&result);
                self.finish_batch("delete", toast, true, &result, &sender);
            }
            ModsCmdOutput::Imported { request_id, result } if request_id == self.request_id => {
                let toast = Self::format_import_toast(&result);
                self.finish_batch("import", toast, false, &result, &sender);
            }
            ModsCmdOutput::ShowLoading { request_id }
                if request_id == self.request_id && self.busy =>
            {
                self.state = LoadState::Loading;
            }
            ModsCmdOutput::MetadataLoaded {
                lookup_request_id,
                info,
            } if lookup_request_id == self.lookup_request_id.load(Ordering::Acquire) => {
                self.merge_remote_info(info);
            }
            ModsCmdOutput::UpdatesChecked {
                check_request_id,
                instance_id,
                resolved_info,
                result,
            } => {
                // Update the result regardless of whether it belongs to the corresponding instance.
                let outcome = {
                    let mut states = self.update_states.borrow_mut();
                    match states.get_mut(&instance_id) {
                        Some(state) if state.check_request_id == check_request_id => {
                            state.checking_updates = false;
                            match result {
                                Ok(updates) => {
                                    let toast = updates.is_empty().then(|| {
                                        t!(
                                            "instance-mods-toast-up-to-date",
                                            "All mods are up to date"
                                        )
                                    });
                                    state.updates = updates;
                                    Some((true, toast))
                                }
                                Err(err) => Some((false, Some(err))),
                            }
                        }
                        _ => None,
                    }
                };

                if let Some((notify, toast)) = outcome
                    && self.current.as_deref() == Some(instance_id.as_str())
                {
                    let _ = sender.output(ModsOutput::CheckingUpdates(false));

                    if !resolved_info.is_empty() {
                        self.merge_remote_info(resolved_info);
                    }
                    if notify {
                        self.update_notify.notify_waiters();
                    }
                    if let Some(msg) = toast {
                        let _ = sender.output(ModsOutput::ShowToast(msg));
                    }
                }
            }
            _ => {} // Silently ignore expired request_id branches
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_core::CoreError;
    use craftport_minecraft::{ProjectHost, ReleaseType};

    fn strip_bidi_isolates(text: &str) -> String {
        text.chars()
            .filter(|&c| c != '\u{2068}' && c != '\u{2069}')
            .collect()
    }

    fn sample_entry(file_name: &str, display_name: &str, enabled: bool) -> ModEntry {
        let jar_name = if file_name.to_ascii_lowercase().ends_with(".disabled") {
            file_name[..file_name.len() - ".disabled".len()].to_string()
        } else {
            file_name.to_string()
        };
        ModEntry {
            file_name: file_name.to_string(),
            display_name: display_name.to_string(),
            path: PathBuf::from(format!("/mods/{file_name}")),
            enabled,
            size: 2048,
            jar_name,
        }
    }

    fn sample_remote_info(title: &str) -> ModRemoteInfo {
        ModRemoteInfo {
            host: ProjectHost::Modrinth,
            project_id: "proj-1".to_string(),
            version_id: "ver-1".to_string(),
            title: title.to_string(),
            description: Some("Sample description".to_string()),
            version_number: Some("1.0.0".to_string()),
            icon_url: Some("https://example.com/icon.png".to_string()),
            website_url: Some("https://example.com/mod".to_string()),
            release_type: ReleaseType::Release,
            date_published: "0".to_string(),
            sha1: "13123".to_string(),
        }
    }

    #[test]
    fn test_mod_status_filter() {
        assert_eq!(ModStatusFilter::default(), ModStatusFilter::All);

        assert_eq!(
            ModStatusFilter::from_toggle_name(Some("all")),
            ModStatusFilter::All
        );
        assert_eq!(
            ModStatusFilter::from_toggle_name(Some("enabled")),
            ModStatusFilter::Enabled
        );
        assert_eq!(
            ModStatusFilter::from_toggle_name(Some("disabled")),
            ModStatusFilter::Disabled
        );
        assert_eq!(
            ModStatusFilter::from_toggle_name(None),
            ModStatusFilter::All
        );
        assert_eq!(
            ModStatusFilter::from_toggle_name(Some("other")),
            ModStatusFilter::All
        );

        assert_eq!(ModStatusFilter::All.as_str(), "all");
        assert_eq!(ModStatusFilter::Enabled.as_str(), "enabled");
        assert_eq!(ModStatusFilter::Disabled.as_str(), "disabled");

        assert!(ModStatusFilter::All.matches(true));
        assert!(ModStatusFilter::All.matches(false));
        assert!(ModStatusFilter::Enabled.matches(true));
        assert!(!ModStatusFilter::Enabled.matches(false));
        assert!(!ModStatusFilter::Disabled.matches(true));
        assert!(ModStatusFilter::Disabled.matches(false));
    }

    #[test]
    fn test_matches_mod_entry() {
        let enabled_mod = sample_entry("sodium-fabric-0.6.jar", "Sodium", true);
        let disabled_mod = sample_entry("iris-1.8.jar.disabled", "Iris", false);

        // Status filtering with empty/whitespace query
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "",
            ModStatusFilter::All,
            None,
        ));
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "   ",
            ModStatusFilter::Enabled,
            None,
        ));
        assert!(!ModsPage::matches_mod_entry(
            &enabled_mod,
            "",
            ModStatusFilter::Disabled,
            None,
        ));
        assert!(ModsPage::matches_mod_entry(
            &disabled_mod,
            "",
            ModStatusFilter::Disabled,
            None,
        ));
        assert!(!ModsPage::matches_mod_entry(
            &disabled_mod,
            "",
            ModStatusFilter::Enabled,
            None,
        ));

        // Case-insensitive match against display_name and file_name
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "  SODIUM ",
            ModStatusFilter::All,
            None,
        ));
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "fabric-0.6",
            ModStatusFilter::Enabled,
            None,
        ));
        assert!(ModsPage::matches_mod_entry(
            &disabled_mod,
            "DISABLED",
            ModStatusFilter::Disabled,
            None,
        ));
        assert!(!ModsPage::matches_mod_entry(
            &enabled_mod,
            "lithium",
            ModStatusFilter::All,
            None,
        ));
    }

    #[test]
    fn test_matches_mod_entry_with_remote_info() {
        let enabled_mod = sample_entry("jei-1.21.1-19.21.0.jar", "jei-1.21.1-19.21.0", true);
        let disabled_mod = sample_entry("opt-mod-0.6.jar.disabled", "opt-mod-0.6", false);
        let jei_remote = sample_remote_info("Just Enough Items");
        let sodium_remote = sample_remote_info("Sodium Extra");

        // Matches resolved remote title case-insensitively with trimmed query
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "  enough ITEMS ",
            ModStatusFilter::All,
            Some(&jei_remote),
        ));
        assert!(ModsPage::matches_mod_entry(
            &disabled_mod,
            "SODIUM",
            ModStatusFilter::Disabled,
            Some(&sodium_remote),
        ));

        // Non-matching query returns false even with remote metadata
        assert!(!ModsPage::matches_mod_entry(
            &enabled_mod,
            "lithium",
            ModStatusFilter::All,
            Some(&jei_remote),
        ));

        // Local file_name / display_name still match when remote title does not
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "19.21.0",
            ModStatusFilter::Enabled,
            Some(&jei_remote),
        ));

        // Status filter takes precedence even when remote title matches
        assert!(!ModsPage::matches_mod_entry(
            &enabled_mod,
            "Just Enough",
            ModStatusFilter::Disabled,
            Some(&jei_remote),
        ));
        assert!(!ModsPage::matches_mod_entry(
            &disabled_mod,
            "Sodium Extra",
            ModStatusFilter::Enabled,
            Some(&sodium_remote),
        ));

        // Empty and whitespace queries still respect status filter with remote metadata
        assert!(ModsPage::matches_mod_entry(
            &enabled_mod,
            "   ",
            ModStatusFilter::Enabled,
            Some(&jei_remote),
        ));
        assert!(!ModsPage::matches_mod_entry(
            &disabled_mod,
            "",
            ModStatusFilter::Enabled,
            Some(&sodium_remote),
        ));
    }

    #[test]
    fn test_format_batch_toggle_toast() {
        let skipped_only = BatchModResult {
            succeeded: Vec::new(),
            skipped: vec!["a.jar".to_string()],
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(true, &skipped_only)),
            "Selected mods are already enabled"
        );
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(false, &skipped_only)),
            "Selected mods are already disabled"
        );

        let all_ok = BatchModResult {
            succeeded: vec!["a.jar".to_string(), "b.jar".to_string()],
            skipped: Vec::new(),
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(true, &all_ok)),
            "Enabled 2 mods"
        );
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(false, &all_ok)),
            "Disabled 2 mods"
        );

        let partial = BatchModResult {
            succeeded: vec!["a.jar".to_string()],
            skipped: Vec::new(),
            failed: vec![(
                "b.jar".to_string(),
                CoreError::ModNotFound {
                    name: "b.jar".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(true, &partial)),
            "Enabled 1 mods, 1 failed"
        );
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_toggle_toast(false, &partial)),
            "Disabled 1 mods, 1 failed"
        );
    }

    #[test]
    fn test_format_delete_toast() {
        let all_ok = BatchModResult {
            succeeded: vec!["a.jar".to_string(), "b.jar".to_string()],
            skipped: Vec::new(),
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_delete_toast(&all_ok)),
            "Deleted 2 mods"
        );

        let all_failed = BatchModResult {
            succeeded: Vec::new(),
            skipped: Vec::new(),
            failed: vec![(
                "missing.jar".to_string(),
                CoreError::ModNotFound {
                    name: "missing.jar".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_delete_toast(&all_failed)),
            "Failed to find mod missing.jar"
        );

        let partial = BatchModResult {
            succeeded: vec!["a.jar".to_string()],
            skipped: Vec::new(),
            failed: vec![(
                "missing.jar".to_string(),
                CoreError::ModNotFound {
                    name: "missing.jar".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_delete_toast(&partial)),
            "Deleted 1 mods, 1 failed"
        );
    }

    #[test]
    fn test_format_import_toast() {
        let skipped_only = BatchModResult {
            succeeded: Vec::new(),
            skipped: vec!["a.jar".to_string(), "b.jar".to_string()],
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_import_toast(&skipped_only)),
            "Skipped 2 mods already in this instance"
        );

        let all_ok = BatchModResult {
            succeeded: vec![
                "a.jar".to_string(),
                "b.jar".to_string(),
                "c.jar".to_string(),
            ],
            skipped: Vec::new(),
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_import_toast(&all_ok)),
            "Imported 3 mods"
        );

        let all_failed = BatchModResult {
            succeeded: Vec::new(),
            skipped: Vec::new(),
            failed: vec![(
                "notes.txt".to_string(),
                CoreError::InvalidFileName {
                    name: "notes.txt".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_import_toast(&all_failed)),
            "Invalid filename: notes.txt"
        );

        let partial = BatchModResult {
            succeeded: vec!["a.jar".to_string()],
            skipped: Vec::new(),
            failed: vec![(
                "notes.txt".to_string(),
                CoreError::InvalidFileName {
                    name: "notes.txt".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_import_toast(&partial)),
            "Imported 1 mods, 1 failed"
        );
    }

    #[test]
    fn test_format_batch_update_toast() {
        let all_ok = BatchModUpdateResult {
            succeeded: vec![
                ("a.jar".to_string(), sample_entry("a-2.jar", "a-2", true)),
                ("b.jar".to_string(), sample_entry("b-2.jar", "b-2", true)),
            ],
            manual: Vec::new(),
            failed: Vec::new(),
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_update_toast(&all_ok)),
            "Updated 2 mods"
        );

        let single_failed = BatchModUpdateResult {
            succeeded: Vec::new(),
            manual: Vec::new(),
            failed: vec![(
                "missing.jar".to_string(),
                CoreError::ModNotFound {
                    name: "missing.jar".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_update_toast(&single_failed)),
            "Failed to find mod missing.jar"
        );

        let multi_failed = BatchModUpdateResult {
            succeeded: Vec::new(),
            manual: Vec::new(),
            failed: vec![
                (
                    "a.jar".to_string(),
                    CoreError::ModNotFound {
                        name: "a.jar".to_string(),
                    },
                ),
                (
                    "b.jar".to_string(),
                    CoreError::ModNotFound {
                        name: "b.jar".to_string(),
                    },
                ),
            ],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_update_toast(&multi_failed)),
            "2 mod updates failed"
        );

        let partial = BatchModUpdateResult {
            succeeded: vec![("a.jar".to_string(), sample_entry("a-2.jar", "a-2", true))],
            manual: Vec::new(),
            failed: vec![(
                "b.jar".to_string(),
                CoreError::ModNotFound {
                    name: "b.jar".to_string(),
                },
            )],
        };
        assert_eq!(
            strip_bidi_isolates(&ModsPage::format_batch_update_toast(&partial)),
            "Updated 1 mods, 1 failed"
        );
    }
}
