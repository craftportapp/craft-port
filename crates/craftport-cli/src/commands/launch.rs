// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::bail;
use craftport_auth::{Account, AccountStore, AccountType, microsoft::CLIENT_ID};
use craftport_core::{
    Instance, InstanceManager, ModLoader,
    crash::ExitReason,
    launch::{self, GameProcess, JavaSelection, LaunchCommand},
    native_libs::{NativeLibKind, SystemNativeLibs},
};
use craftport_i18n::{LocalizedResultExt, t};
use craftport_minecraft::{AssetIndex, VersionMetadata, download, native_patch::NativePatchTable};
use indicatif::ProgressBar;
use tracing::{info, warn};
use uuid::Uuid;

use crate::{cli::LaunchArgs, commands::CliContext, ui};

fn resolve_instance(
    mgr: &InstanceManager,
    query: Option<&str>,
    ctx: &CliContext,
) -> anyhow::Result<Instance> {
    let Some(query) = query else {
        if !ctx.interactive {
            bail!(t!(
                "cli-launch-error-instance-required",
                "Instance ID or name is required in non-interactive mode"
            ));
        }

        let instances = mgr.sorted_instances();
        if instances.is_empty() {
            bail!(t!("cli-launch-error-no-instances", "No instances found"));
        }

        ctx.mark_prompt_open();
        let mut prompt = cliclack::select(t!("cli-launch-prompt-instance", "Select an instance"))
            .filter_mode()
            .max_rows(10);

        for inst in &instances {
            let hint = match inst.config.mod_loader {
                ModLoader::Vanilla => inst.config.game_version.clone(),
                loader => format!("{} · {}", inst.config.game_version, loader.label()),
            };
            prompt = prompt.item(inst.id().to_owned(), &inst.config.name, hint);
        }

        let selected_id = prompt.interact()?;
        return mgr.instance(&selected_id).cloned().ok_or_else(|| {
            anyhow::anyhow!(t!(
                "cli-launch-error-instance-not-found",
                "Instance '{query}' not found",
                query = selected_id
            ))
        });
    };

    // Return immediately if matched by ID (ID is unique)
    if let Some(inst) = mgr.instance(query) {
        return Ok(inst.clone());
    }

    let matches: Vec<&Instance> = mgr
        .sorted_instances()
        .into_iter()
        .filter(|inst| inst.config.name.eq_ignore_ascii_case(query))
        .collect();

    // Also treat as a direct match if there is a unique name
    match matches.as_slice() {
        [] => bail!(t!(
            "cli-launch-error-instance-not-found",
            "Instance '{query}' not found",
            query = query
        )),
        [single] => Ok((*single).clone()),
        multiple => {
            let ids = multiple
                .iter()
                .map(|inst| inst.id())
                .collect::<Vec<_>>()
                .join(", ");
            bail!(t!(
                "cli-launch-error-instance-ambiguous",
                "Multiple instances match '{query}'; specify one of these IDs: {ids}",
                query = query,
                ids = ids
            ))
        }
    }
}

fn resolve_account(
    store: &AccountStore,
    query: Option<&str>,
    ctx: &CliContext,
) -> anyhow::Result<Account> {
    let Some(query) = query else {
        // Return the default selected account if none is specified.
        if let Some(active) = store.active_account() {
            return Ok(active.clone());
        }

        let accounts = store.accounts();
        if accounts.is_empty() {
            bail!(t!("cli-launch-error-no-accounts", "No accounts configured"));
        }

        if !ctx.interactive {
            bail!(t!(
                "cli-launch-error-account-required",
                "No active account is selected; specify --account in non-interactive mode"
            ));
        }

        ctx.mark_prompt_open();
        let mut prompt = cliclack::select(t!("cli-launch-prompt-account", "Select an account"))
            .filter_mode()
            .max_rows(10);

        for acc in accounts {
            let hint = match acc.account_type {
                AccountType::Microsoft => t!("account-type-microsoft", "Microsoft"),
                AccountType::Offline => t!("account-type-offline", "Offline"),
            };
            prompt = prompt.item(acc.uuid, &acc.username, hint);
        }

        let selected_uuid = prompt.interact()?;
        return store.account(selected_uuid).cloned().ok_or_else(|| {
            anyhow::anyhow!(t!(
                "cli-launch-error-account-not-found",
                "Account '{query}' not found",
                query = selected_uuid
            ))
        });
    };

    if let Ok(uuid) = Uuid::parse_str(query)
        && let Some(account) = store.account(uuid)
    {
        return Ok(account.clone());
    }

    let matches: Vec<&Account> = store
        .accounts()
        .iter()
        .filter(|acc| acc.username.eq_ignore_ascii_case(query))
        .collect();

    match matches.as_slice() {
        [] => bail!(t!(
            "cli-launch-error-account-not-found",
            "Account '{query}' not found",
            query = query
        )),
        [single] => Ok((*single).clone()),
        multiple => {
            let uuids = multiple
                .iter()
                .map(|acc| acc.uuid.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            bail!(t!(
                "cli-launch-error-account-ambiguous",
                "Multiple accounts match '{query}'; specify one of these UUIDs: {uuids}",
                query = query,
                uuids = uuids
            ));
        }
    }
}

async fn verify_and_download_assets(
    ctx: &CliContext,
    instance: &Instance,
    metadata: &VersionMetadata,
    pb: &ProgressBar,
) -> anyhow::Result<Option<AssetIndex>> {
    if instance.config.skip_integrity_check {
        return Ok(
            match AssetIndex::load_local(&metadata.asset_index.id, &ctx.dirs.assets_dir()) {
                Ok(asset_index) => Some(asset_index),
                Err(err) => {
                    warn!("Failed to load local asset index: {err}");
                    None
                }
            },
        );
    }

    pb.set_message(t!(
        "cli-launch-stage-checking-integrity",
        "Checking file integrity..."
    ));

    let asset_index = AssetIndex::fetch_and_verify(
        &ctx.client,
        &metadata.asset_index,
        &ctx.dirs.assets_dir(),
        ctx.config.download_source,
    )
    .await
    .localize()?;

    let tasks = instance.download_tasks(metadata, &asset_index, &ctx.dirs);
    let tasks = instance.check_integrity(tasks);
    if tasks.is_empty() {
        return Ok(Some(asset_index));
    }

    let total_bytes: u64 = tasks.iter().map(|task| task.size).sum();
    let total_files = tasks.len() as u64;
    let has_bytes = total_bytes > 0;

    pb.reset();
    pb.set_length(if has_bytes { total_bytes } else { total_files });
    pb.set_style(ui::download_bar_style(has_bytes));

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<download::DownloadProgress>();

    let pb_clone = pb.clone();
    let progress_task = tokio::spawn(async move {
        while let Some(progress) = rx.recv().await {
            if has_bytes {
                pb_clone.set_length(progress.total_bytes);
                pb_clone.set_position(progress.completed_bytes);
            } else {
                pb_clone.set_length(progress.total_files as u64);
                pb_clone.set_position(progress.completed_files as u64);
            }
            pb_clone.set_message(format!(
                "{}/{}",
                progress.completed_files, progress.total_files
            ));
        }
    });

    let download_result = download::download_all(
        &ctx.client,
        &ctx.bulk_client,
        tasks,
        ctx.config.download_source,
        ctx.config.max_concurrent_downloads,
        Some(tx),
    )
    .await;

    let _ = progress_task.await;

    // Switch back to spinner mode for the following stages.
    pb.reset();
    pb.unset_length();
    pb.set_style(ui::spinner_style());

    download_result.localize()?;

    Ok(Some(asset_index))
}

async fn prepare_and_spawn(
    ctx: &CliContext,
    args: &LaunchArgs,
    instance: &Instance,
    account: &mut Account,
    store: &mut AccountStore,
    pb: &ProgressBar,
) -> anyhow::Result<GameProcess> {
    // Authenticate and refresh Microsoft token if needed.
    pb.set_message(t!(
        "cli-launch-stage-authenticating",
        "Authenticating account..."
    ));

    let old_username = account.username.clone();
    let old_skin_url = account.skin_url.clone();
    let access_token = account
        .access_token(&ctx.client, CLIENT_ID.resolve().as_deref())
        .await
        .localize()?;

    if (old_username != account.username || old_skin_url != account.skin_url)
        && let Some(stored) = store.account_mut(account.uuid)
    {
        stored.username = account.username.clone();
        stored.skin_url = account.skin_url.clone();
        if let Err(err) = store.save(&ctx.dirs.accounts_file()) {
            warn!("Failed to persist updated account profile: {err}");
        }
    }

    // Load or refresh version metadata.
    pb.set_message(t!(
        "cli-launch-stage-loading-metadata",
        "Loading version metadata..."
    ));
    let mut metadata = if instance.config.skip_integrity_check {
        instance.load_metadata().localize()?
    } else {
        instance
            .refresh_and_load_metadata(&ctx.client, &ctx.dirs, ctx.config.download_source)
            .await
            .localize()?
    };

    // Select Java runtime and apply architecture native patches.
    pb.set_message(t!(
        "cli-launch-stage-checking-java",
        "Checking Java runtime..."
    ));

    let java = match launch::select_java(instance, &ctx.config, &metadata) {
        Ok(JavaSelection::Matched(java)) => java,
        Ok(JavaSelection::Fallback {
            required_major,
            java,
        }) if args.allow_java_fallback => {
            pb.println(ui::format_warn(&t!(
                "cli-launch-warning-java-fallback",
                "Required Java {required}, falling back to Java {found}",
                required = required_major,
                found = java.info.major_version
            )));
            java
        }
        Ok(JavaSelection::Fallback {
            required_major,
            java,
        }) if ctx.interactive => {
            let confirmed = pb.suspend(|| {
                cliclack::confirm(t!(
    			"cli-launch-confirm-java-fallback",
    			"Instance requires Java {required}, but only Java {found} was found. Continue anyway?",
    			required = required_major,
    			found = java.info.major_version
                    ))
                    .initial_value(false)
                    .interact()
            })?;

            if !confirmed {
                bail!(t!("cli-launch-cancelled", "Launch cancelled"));
            }

            java
        }
        Ok(JavaSelection::Fallback {
            required_major,
            java,
        }) => {
            bail!(t!(
                "cli-launch-error-java-fallback",
                "Instance requires Java {required}, but only Java {found} was found (pass --allow-java-fallback to continue anyway)",
                required = required_major,
                found = java.info.major_version
            ));
        }
        Err(err) => return Err(err).localize(),
    };

    let java_detail = match (java.info.vendor.as_deref(), java.info.arch) {
        (Some(vendor), Some(arch)) => Some(format!("{vendor} · {}", arch.as_str())),
        (Some(vendor), None) => Some(vendor.to_string()),
        (None, Some(arch)) => Some(arch.as_str().to_string()),
        (None, None) => None,
    };

    pb.println(ui::format_kv(
        "Java",
        &java.info.version,
        java_detail.as_deref(),
    ));

    if let Some(arch) = java.info.arch {
        if let Some(table) = NativePatchTable::for_arch(arch).localize()? {
            info!(
                "Applying native library patch for {}",
                arch.linux_platform_id()
            );
            metadata.apply_native_patch(table);
        }
    } else {
        warn!(
            "Failed to detect architecture for Java runtime at {}",
            java.path.display()
        );
    }

    // Verify integrity and download missing assets/libraries.
    let asset_index = verify_and_download_assets(ctx, instance, &metadata, pb).await?;

    // Extract natives and prepare runtime files.
    pb.set_message(t!(
        "cli-launch-stage-preparing-runtime",
        "Preparing runtime..."
    ));

    let inst_clone = instance.clone();
    let dirs_clone = ctx.dirs.clone();
    let metadata_clone = metadata.clone();
    let language = ctx.config.language;
    let auto_lang = if instance.config.custom_settings {
        instance
            .config
            .auto_game_language
            .unwrap_or(ctx.config.auto_game_language)
    } else {
        ctx.config.auto_game_language
    };
    let is_64bit = java.info.is_64bit;
    let use_system_libs = LaunchCommand::should_use_system_native_libs(instance, &ctx.config);

    let system_libs = tokio::task::spawn_blocking(
        move || -> craftport_core::Result<Option<SystemNativeLibs>> {
            inst_clone.prepare_runtime(&metadata_clone, asset_index.as_ref(), &dirs_clone)?;
            if auto_lang && let Some(asset_index) = asset_index.as_ref() {
                inst_clone.ensure_language(language, asset_index);
            }

            let libs = if use_system_libs {
                let libs = SystemNativeLibs::detect(is_64bit);
                libs.apply_lwjgl2_overrides(&inst_clone.natives_dir(), is_64bit);
                Some(libs)
            } else {
                None
            };

            Ok(libs)
        },
    )
    .await?
    .localize()?;

    let using_system_freetype = system_libs
        .as_ref()
        .is_some_and(|libs| libs.get(NativeLibKind::FreeType).is_some());
    if !instance.config.disable_default_lwjgl
        && !using_system_freetype
        && let Some(version) = metadata.vulnerable_freetype_version()
    {
        warn!(
            "Instance '{}' uses unpatched org.lwjgl:lwjgl-freetype ({version}); avoid untrusted server resource packs",
            instance.id()
        );
        pb.println(ui::format_warn(&t!(
            "launch-warning-vulnerable-freetype",
            "This version uses an unpatched FreeType library; avoid untrusted server resource packs"
        )));
    }

    // Build and spawn the game process.
    pb.set_message(t!("cli-launch-stage-launching", "Starting Minecraft..."));
    let cmd = LaunchCommand::build(
        instance,
        &ctx.config,
        &ctx.dirs,
        &metadata,
        account,
        &access_token,
        &java,
    )
    .localize()?;

    cmd.spawn().await.localize()
}

pub async fn run(ctx: &CliContext, args: &LaunchArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;
    let mut store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;

    let mut instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;
    let mut account = resolve_account(&store, args.account.as_deref(), ctx)?;

    ctx.finish_outro(t!("cli-launch-stage-preparing", "Preparing launch..."))?;

    let instance_detail = match instance.config.mod_loader {
        ModLoader::Vanilla => instance.config.game_version.clone(),
        loader => format!("{} · {}", instance.config.game_version, loader.label()),
    };
    let account_detail = match account.account_type {
        AccountType::Microsoft => t!("account-type-microsoft", "Microsoft"),
        AccountType::Offline => t!("account-type-offline", "Offline"),
    };

    // No progress bar here yet, just print directly.
    eprintln!(
        "{}",
        ui::format_kv(
            &t!("cli-launch-label-instance", "Instance"),
            &instance.config.name,
            Some(&instance_detail),
        )
    );
    eprintln!(
        "{}",
        ui::format_kv(
            &t!("cli-launch-label-account", "Account"),
            &account.username,
            Some(&account_detail),
        )
    );

    let pb = ui::new_spinner(t!("cli-launch-stage-preparing", "Preparing launch..."));
    let result = prepare_and_spawn(ctx, args, &instance, &mut account, &mut store, &pb).await;
    // Clear the progress bar before handling errors.
    pb.finish_and_clear();
    let process = result?;

    if let Err(err) = instance.update_last_play() {
        warn!("Failed to update instance last play time: {err}");
    }

    // Enable offline account creation after launching with an official Microsoft account.
    if matches!(account.account_type, AccountType::Microsoft) && !ctx.config.enable_offline {
        let mut updated_config = ctx.config.clone();
        updated_config.enable_offline = true;
        if let Err(err) = updated_config.save(&ctx.dirs.config_file()) {
            warn!("Failed to save configuration: {err}");
        }
    }

    let pid_text = process
        .id
        .map_or_else(|| "?".to_string(), |pid| pid.to_string());

    ui::print_ok(&t!(
        "cli-launch-started",
        "Minecraft started (PID {pid})",
        pid = pid_text
    ));

    if args.detach {
        return Ok(());
    }

    let status = process.wait().await?;

    match ExitReason::from_status(status) {
        None => {
            ui::print_ok(&t!("cli-launch-exited", "Minecraft exited cleanly"));
            Ok(())
        }
        Some(reason) => {
            let logs_dir = instance.game_dir().join("logs");
            match reason {
                ExitReason::Code(code) => bail!(t!(
                    "cli-launch-crashed-code",
                    "Minecraft exited with code {code} (logs: {logs})",
                    code = code,
                    logs = logs_dir
                )),
                ExitReason::Signal(signal) => bail!(t!(
                    "cli-launch-crashed-signal",
                    "Minecraft was terminated by signal {signal} (logs: {logs})",
                    signal = signal,
                    logs = logs_dir
                )),
                ExitReason::Unknown => bail!(t!(
                    "cli-launch-crashed-unknown",
                    "Minecraft exited abnormally (logs: {logs})",
                    logs = logs_dir
                )),
            }
        }
    }
}
