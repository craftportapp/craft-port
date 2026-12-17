// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::{path::PathBuf, sync::Arc};

use craftport_common::platform::is_flatpak;
use craftport_common::string::format_bytes;
use craftport_core::ModLoader;
use craftport_core::export::scan_instance_files;
use craftport_core::{Instance, InstanceManager, LauncherConfig, export::ExportEntry};
use gtk::prelude::*;
use libadwaita::prelude::*;
use relm4::{ComponentParts, tokio};
use relm4::{SharedState, prelude::*};
use tracing::error;

use crate::export::ExportRequest;
use crate::i18n::LocalizeError;
use crate::t;

pub struct ExportInit {
    pub config: Arc<SharedState<LauncherConfig>>,
    pub mgr: Arc<SharedState<InstanceManager>>,
}

#[derive(Debug)]
pub enum ExportInput {
    Open(String),
    NameChanged(String),
    VersionChanged(String),
    SummaryChanged(String),
    ToggleEntry(String, bool),
    SelectAll,
    ResetDefaults,
    ConfirmExport,
    SavePathChosen(PathBuf),
    BackClicked,
    Refresh,
}

#[derive(Debug)]
pub enum ExportOutput {
    Back,
    StartExport(Box<ExportRequest>),
    ShowToast(String),
}

#[derive(Debug)]
pub enum ExportCmdOutput {
    ScanFinished {
        request_id: u64,
        result: Result<Vec<ExportEntry>, String>,
    },
}

pub struct ExportPage {
    mgr: Arc<SharedState<InstanceManager>>,
    instance: Option<Instance>,

    pack_name: String,
    version_id: String,
    summary: String,

    name_entry: adw::EntryRow,
    version_entry: adw::EntryRow,
    summary_entry: adw::EntryRow,
    files_list: gtk::ListBox,

    entries: Vec<ExportEntry>,
    selected: HashSet<String>,
    rows: Vec<(String, adw::SwitchRow)>,

    is_loading: bool,
    request_id: u64,
}

impl ExportPage {
    fn instance_name(&self) -> &str {
        self.instance
            .as_ref()
            .map(|ins| ins.config.name.as_str())
            .unwrap_or("")
    }

    fn can_export(&self) -> bool {
        self.instance.is_some()
            && !self.is_loading
            && !self.pack_name.trim().is_empty()
            && !self.version_id.trim().is_empty()
    }

    fn game_version_text(&self) -> &str {
        self.instance
            .as_ref()
            .map(|ins| ins.config.game_version.as_str())
            .unwrap_or("")
    }

    fn loader_text(&self) -> String {
        let Some(ins) = &self.instance else {
            return String::new();
        };

        if ins.config.mod_loader == ModLoader::Vanilla {
            return ins.config.mod_loader.label().to_string();
        }

        match ins
            .config
            .mod_loader_version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            Some(ver) => format!("{} {ver}", ins.config.mod_loader.label()),
            None => ins.config.mod_loader.label().to_string(),
        }
    }

    fn files_description(&self) -> String {
        if self.is_loading || self.entries.is_empty() {
            return t!(
                "export-group-files-desc",
                "Choose which files and folders to include in the modpack."
            );
        }

        t!(
            "export-group-files-desc-count",
            "{selected} of {total} items selected",
            selected = self.selected.len(),
            total = self.entries.len()
        )
    }

    fn files_page_name(&self) -> &'static str {
        if self.is_loading {
            "loading"
        } else if self.entries.is_empty() {
            "empty"
        } else {
            "list"
        }
    }

    fn update_entry_styles(&self) {
        if self.pack_name.trim().is_empty() {
            self.name_entry.add_css_class("error");
        } else {
            self.name_entry.remove_css_class("error");
        }

        if self.version_id.trim().is_empty() {
            self.version_entry.add_css_class("error");
        } else {
            self.version_entry.remove_css_class("error");
        }
    }

    fn rebuild_file_rows(&mut self, sender: &ComponentSender<Self>) {
        while let Some(child) = self.files_list.first_child() {
            self.files_list.remove(&child);
        }
        self.rows.clear();

        let folder_label = t!("export-entry-folder", "Folder");

        for entry in &self.entries {
            let icon_name = if entry.is_dir {
                "folder-symbolic"
            } else {
                "text-x-generic-symbolic"
            };

            let subtitle = if entry.is_dir {
                folder_label.clone()
            } else {
                entry.size.map(format_bytes).unwrap_or_default()
            };

            let row = adw::SwitchRow::builder()
                .title(&entry.name)
                .subtitle(&subtitle)
                .use_markup(false)
                .active(self.selected.contains(&entry.name))
                .build();
            row.add_prefix(&gtk::Image::from_icon_name(icon_name));

            let name = entry.name.clone();
            let input_sender = sender.input_sender().clone();
            row.connect_active_notify(move |r| {
                let _ = input_sender.send(ExportInput::ToggleEntry(name.clone(), r.is_active()));
            });

            self.files_list.append(&row);
            self.rows.push((entry.name.clone(), row));
        }
    }

    fn open_save_dialog(&self, root: &adw::ToolbarView, sender: &ComponentSender<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&t!(
            "export-file-filter-mrpack",
            "Modrinth Modpack (*.mrpack)"
        )));
        filter.add_pattern("*.mrpack");
        filter.add_suffix("mrpack");

        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);

        let raw_stem = format!("{}-{}", self.pack_name.trim(), self.version_id.trim());
        let stem: String = raw_stem
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                    || c.is_control()
                {
                    '-'
                } else {
                    c
                }
            })
            .collect();

        let stem = stem.trim_matches(|c: char| c.is_whitespace() || c == '.');
        let initial_name = if stem.is_empty() {
            "modpack.mrpack".to_string()
        } else {
            format!("{stem}.mrpack")
        };

        let dialog = gtk::FileDialog::builder()
            .title(t!("export-save-dialog-title", "Save Modpack"))
            .initial_name(initial_name)
            .filters(&filters)
            .default_filter(&filter)
            .build();

        let window = root.root().and_then(|r| r.downcast::<gtk::Window>().ok());
        let input_sender = sender.input_sender().clone();

        dialog.save(window.as_ref(), gtk::gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else {
                return;
            };
            let Some(mut dest) = file.path() else {
                return;
            };

            let has_mrpack_ext = dest
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mrpack"));
            if !has_mrpack_ext && !is_flatpak() {
                dest.as_mut_os_string().push(".mrpack");
            }

            let _ = input_sender.send(ExportInput::SavePathChosen(dest));
        });
    }
}

#[relm4::component(pub)]
impl Component for ExportPage {
    type Init = ExportInit;
    type Input = ExportInput;
    type Output = ExportOutput;
    type CommandOutput = ExportCmdOutput;

    view! {
        #[root]
        adw::ToolbarView {
            add_top_bar = &adw::HeaderBar {
                #[wrap(Some)]
                set_title_widget = &adw::WindowTitle {
                    #[watch]
                    set_title: &t!("export-page-title", "Export Modpack"),
                    #[watch]
                    set_subtitle: model.instance_name(),
                },

                pack_start = &gtk::Button {
                    connect_clicked => ExportInput::BackClicked,
                    adw::ButtonContent {
                        set_icon_name: "go-previous-symbolic",
                        #[watch]
                        set_label: &t!("export-button-back", "Back"),
                    },
                },

                pack_end = &gtk::Button {
                    add_css_class: "suggested-action",
                    #[watch]
                    set_sensitive: model.can_export(),
                    connect_clicked => ExportInput::ConfirmExport,
                    #[watch]
                    set_label: &t!("export-button-confirm", "Export"),
                },
            },

            #[wrap(Some)]
            set_content = &adw::PreferencesPage {
                adw::PreferencesGroup {
                    #[watch]
                    set_title: &t!("export-group-info-title", "Modpack Information"),

                    #[local_ref]
                    name_entry -> adw::EntryRow {
                        #[watch]
                        set_title: &t!("export-field-name", "Name"),
                        connect_changed[sender] => move |entry| {
                            sender.input(ExportInput::NameChanged(entry.text().to_string()));
                        },
                    },

                    #[local_ref]
                    version_entry -> adw::EntryRow {
                        #[watch]
                        set_title: &t!("export-field-version", "Version"),
                        connect_changed[sender] => move |entry| {
                            sender.input(ExportInput::VersionChanged(entry.text().to_string()));
                        },
                    },

                    #[local_ref]
                    summary_entry -> adw::EntryRow {
                        #[watch]
                        set_title: &t!("export-field-summary", "Summary (Optional)"),
                        connect_changed[sender] => move |entry| {
                            sender.input(ExportInput::SummaryChanged(entry.text().to_string()));
                        },
                    },

                },

                adw::PreferencesGroup {
                    #[watch]
                    set_title: &t!("export-group-instance-title", "Instance Environment"),

                    adw::ActionRow {
                        #[watch]
                        set_title: &t!("export-info-game-version", "Game Version"),
                        #[watch]
                        set_subtitle: model.game_version_text(),
                    },

                    adw::ActionRow {
                        #[watch]
                        set_title: &t!("export-info-loader", "Mod Loader"),
                        #[watch]
                        set_subtitle: &model.loader_text(),
                    },

                },

                 adw::PreferencesGroup {
                    #[watch]
                    set_title: &t!("export-group-files-title", "Files to Include"),
                    #[watch]
                    set_description: Some(&model.files_description()),

                    #[wrap(Some)]
                    set_header_suffix = &gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 4,
                        set_valign: gtk::Align::Center,

                        gtk::Button {
                            add_css_class: "flat",
                            #[watch]
                            set_sensitive: !model.is_loading && !model.entries.is_empty(),
                            #[watch]
                            set_label: &t!("export-files-select-all", "Select All"),
                            connect_clicked => ExportInput::SelectAll,
                        },

                        gtk::Button {
                            add_css_class: "flat",
                            #[watch]
                            set_sensitive: !model.is_loading && !model.entries.is_empty(),
                            #[watch]
                            set_label: &t!("export-files-reset", "Reset"),
                            connect_clicked => ExportInput::ResetDefaults,
                        },
                    },


                    gtk::Stack {
                        // Do not align to avoid loading / empty stretching to the height of the list.
                        set_vhomogeneous: false,
                        set_transition_type: gtk::StackTransitionType::Crossfade,
                        set_transition_duration: 150,

                        add_named[Some("loading")] = &gtk::Box {
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_margin_top: 24,
                            set_margin_bottom: 24,
                            adw::Spinner {},
                        },

                        add_named[Some("empty")] = &adw::ActionRow {
                            #[watch]
                            set_title: &t!("export-files-empty", "No exportable files found"),
                        },

                        #[local_ref]
                        add_named[Some("list")] = files_list -> gtk::ListBox {},

                        #[watch]
                        set_visible_child_name: model.files_page_name(),
                    },

                },


            },


        }
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        init.config
            .subscribe(sender.input_sender(), |_| ExportInput::Refresh);

        let files_list = gtk::ListBox::new();
        files_list.set_selection_mode(gtk::SelectionMode::None);
        files_list.add_css_class("boxed-list");

        let model = Self {
            mgr: init.mgr,
            instance: None,
            pack_name: String::new(),
            version_id: String::new(),
            summary: String::new(),
            name_entry: adw::EntryRow::new(),
            version_entry: adw::EntryRow::new(),
            summary_entry: adw::EntryRow::new(),
            files_list,
            entries: Vec::new(),
            selected: HashSet::new(),
            rows: Vec::new(),
            is_loading: false,
            request_id: 0,
        };

        let name_entry = &model.name_entry;
        let version_entry = &model.version_entry;
        let summary_entry = &model.summary_entry;
        let files_list = &model.files_list;
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, sender: ComponentSender<Self>, root: &Self::Root) {
        match msg {
            ExportInput::Open(id) => {
                let Some(instance) = self.mgr.read().instance(&id).cloned() else {
                    let _ = sender.output(ExportOutput::Back);
                    return;
                };

                self.pack_name = instance.config.name.clone();
                self.version_id = "1.0.0".to_string();
                self.summary.clear();

                self.name_entry.set_text(&self.pack_name);
                self.version_entry.set_text(&self.version_id);
                self.summary_entry.set_text("");
                self.update_entry_styles();

                while let Some(child) = self.files_list.first_child() {
                    self.files_list.remove(&child);
                }
                self.rows.clear();
                self.entries.clear();
                self.selected.clear();

                self.instance = Some(instance.clone());
                self.is_loading = true;
                self.request_id = self.request_id.wrapping_add(1);
                let request_id = self.request_id;

                sender.oneshot_command(async move {
                    let result =
                        tokio::task::spawn_blocking(move || scan_instance_files(&instance))
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|res| res.map_err(|e| e.to_i18n()));

                    ExportCmdOutput::ScanFinished { request_id, result }
                });
            }

            ExportInput::NameChanged(name) => {
                self.pack_name = name;
                self.update_entry_styles();
            }
            ExportInput::VersionChanged(version) => {
                self.version_id = version;
                self.update_entry_styles();
            }
            ExportInput::SummaryChanged(summary) => {
                self.summary = summary;
            }

            ExportInput::ToggleEntry(name, active) => {
                // SwitchRow will check it first and then send a callback. There is no need to update it manually.
                if active {
                    self.selected.insert(name);
                } else {
                    self.selected.remove(&name);
                }
            }

            ExportInput::SelectAll => {
                self.selected = self.entries.iter().map(|e| e.name.clone()).collect();
                for (_, row) in &self.rows {
                    row.set_active(true);
                }
            }
            ExportInput::ResetDefaults => {
                self.selected = self
                    .entries
                    .iter()
                    .filter(|e| e.default_selected)
                    .map(|e| e.name.clone())
                    .collect();
                for (name, row) in &self.rows {
                    row.set_active(self.selected.contains(name));
                }
            }

            ExportInput::ConfirmExport => {
                if self.can_export() {
                    self.open_save_dialog(root, &sender);
                }
            }

            ExportInput::SavePathChosen(output_path) => {
                let Some(instance) = self.instance.clone() else {
                    return;
                };
                if !self.can_export() {
                    return;
                }

                let selected = self
                    .entries
                    .iter()
                    .filter(|e| self.selected.contains(&e.name))
                    .map(|e| e.name.clone())
                    .collect();

                let summary = {
                    let trimmed = self.summary.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                };

                let req = ExportRequest {
                    instance,
                    name: self.pack_name.trim().to_string(),
                    version_id: self.version_id.trim().to_string(),
                    summary,
                    selected,
                    output_path,
                };

                let _ = sender.output(ExportOutput::StartExport(Box::new(req)));
            }
            ExportInput::BackClicked => {
                let _ = sender.output(ExportOutput::Back);
            }
            ExportInput::Refresh => {
                if !self.is_loading && !self.entries.is_empty() {
                    self.rebuild_file_rows(&sender);
                }
            }
        }
    }

    fn update_cmd(
        &mut self,
        msg: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            ExportCmdOutput::ScanFinished { request_id, result } => {
                if request_id != self.request_id {
                    return;
                }
                self.is_loading = false;

                match result {
                    Ok(entries) => {
                        self.selected = entries
                            .iter()
                            .filter(|e| e.default_selected)
                            .map(|e| e.name.clone())
                            .collect();
                        self.entries = entries;
                        self.rebuild_file_rows(&sender);
                    }
                    Err(err) => {
                        error!("Failed to scan instance files for export: {err}");
                        let _ = sender.output(ExportOutput::ShowToast(err));
                    }
                }
            }
        }
    }
}
