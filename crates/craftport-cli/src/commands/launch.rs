// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::bail;
use craftport_auth::{Account, AccountStore, AccountType, account::authenticate_account};
use craftport_core::{
    Instance, InstanceManager, ModLoader,
    crash::ExitReason,
    launch::{
        self, GameProcess, JavaSelection, LaunchCommand,
        pipeline::{self, LaunchWarning},
    },
    manual,
};
use craftport_i18n::{LocalizedResultExt, t};
use craftport_minecraft::{AssetIndex, VersionMetadata, download};
use indicatif::ProgressBar;
use serde::Serialize;
use tracing::warn;
use uuid::Uuid;

use crate::{cli::LaunchArgs, commands::CliContext, ui};

#[derive(Serialize)]
struct LaunchOutput {
    instance_id: String,
    instance_name: String,
    account: String,
    pid: Option<u32>,
    detached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
}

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

        // This cliclack::select might not be needed; keeping it here for now.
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
    if !instance.config.skip_integrity_check {
        pb.set_message(t!(
            "cli-launch-stage-checking-integrity",
            "Checking file integrity..."
        ));
    }

    let plan = pipeline::plan_asset_sync(
        instance,
        metadata,
        &ctx.client,
        &ctx.dirs,
        ctx.config.download_source,
    )
    .await
    .localize()?;

    if plan.is_empty() {
        return Ok(plan.asset_index);
    }

    let total_bytes = plan.total_bytes();
    let total_files = plan.pending_tasks.len() as u64;
    let has_bytes = total_bytes > 0;

    pb.reset();
    pb.set_length(if has_bytes { total_bytes } else { total_files });
    pb.set_style(ui::download_bar_style(has_bytes));
    pb.set_message(format!("0/{total_files}"));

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
        plan.pending_tasks,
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

    Ok(plan.asset_index)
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

    let auth = authenticate_account(account, &ctx.client)
        .await
        .localize()?;

    if auth.profile_changed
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

    let mut metadata = pipeline::load_version_metadata(
        instance,
        &ctx.client,
        &ctx.dirs,
        ctx.config.download_source,
    )
    .await
    .localize()?;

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

    pipeline::apply_java_native_patch(&mut metadata, &java).localize()?;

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
    let config_clone = ctx.config.clone();
    let is_64bit = java.info.is_64bit;

    let warnings = tokio::task::spawn_blocking(move || {
        pipeline::prepare_runtime_sync(
            &inst_clone,
            &config_clone,
            &dirs_clone,
            &metadata_clone,
            asset_index.as_ref(),
            is_64bit,
        )
    })
    .await?
    .localize()?;

    for warning in warnings {
        match warning {
            LaunchWarning::VulnerableFreeType { .. } => {
                pb.println(ui::format_warn(&t!(
                    "launch-warning-vulnerable-freetype",
                    "This version uses an unpatched FreeType library; avoid untrusted server resource packs"
                )));
            }
        }
    }

    // Build and spawn the game process.
    pb.set_message(t!("cli-launch-stage-launching", "Starting Minecraft..."));
    let cmd = LaunchCommand::build(
        instance,
        &ctx.config,
        &ctx.dirs,
        &metadata,
        account,
        &auth.access_token,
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

    if !args.bypass_manual && manual::exists(instance.game_dir()) {
        let dir = instance.game_dir().to_path_buf();
        let has_required = tokio::task::spawn_blocking(move || manual::reconcile_required(&dir))
            .await?
            .localize()?;

        if has_required {
            if ctx.interactive {
                ctx.mark_prompt_open();
                let confirmed = cliclack::confirm(t!(
                    "cli-launch-confirm-manual-downloads",
                    "This instance has missing required manual downloads. Launch anyway?"
                ))
                .initial_value(false)
                .interact()?;

                if !confirmed {
                    bail!(t!("cli-launch-cancelled", "Launch cancelled"));
                }
            } else {
                bail!(t!(
                    "cli-launch-error-manual-downloads",
                    "This instance has missing required manual downloads (pass --bypass-manual to continue anyway)"
                ));
            }
        }
    }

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
    ctx.print_kv(
        &t!("cli-launch-label-instance", "Instance"),
        &instance.config.name,
        Some(&instance_detail),
    );
    ctx.print_kv(
        &t!("cli-launch-label-account", "Account"),
        &account.username,
        Some(&account_detail),
    );

    let pb = ctx.spinner(t!("cli-launch-stage-preparing", "Preparing launch..."));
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

    ctx.print_ok(&t!(
        "cli-launch-started",
        "Minecraft started (PID {pid})",
        pid = pid_text
    ));

    let mut output = LaunchOutput {
        instance_id: instance.id().to_owned(),
        instance_name: instance.config.name.clone(),
        account: account.username.clone(),
        pid: process.id,
        detached: args.detach,
        exit_code: None,
    };

    if args.detach {
        return ctx.output(&output, || Ok(()));
    }

    let status = process.wait().await?;

    match ExitReason::from_status(status) {
        None => {
            output.exit_code = Some(0);
            ctx.output(&output, || {
                ctx.print_ok(&t!(
                    "cli-launch-exited",
                    "Minecraft exited
                    cleanly"
                ));
                Ok(())
            })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::non_interactive_ctx;
    use craftport_common::fs::TempDirGuard;
    use craftport_core::test_util::make_test_instance;

    fn make_instance(base_dir: &std::path::Path, id: &str, name: &str) -> Instance {
        make_test_instance(id, name, "1.21.4", base_dir)
    }

    #[test]
    fn test_resolve_instance_matching_and_errors() {
        let temp =
            TempDirGuard::create_in_temp("cli_resolve_instance").expect("failed to create tempdir");
        let versions_dir = temp.path().join("versions");

        let inst_by_id = make_instance(&versions_dir, "alpha", "First Pack");
        // Intentionally give a second instance the name "alpha" to verify ID takes precedence.
        let inst_same_name_as_id = make_instance(&versions_dir, "beta", "alpha");
        let inst_dup_a = make_instance(&versions_dir, "dup-1", "Shared Name");
        let inst_dup_b = make_instance(&versions_dir, "dup-2", "shared name");

        let mgr = InstanceManager {
            versions_dir,
            instances: vec![inst_by_id, inst_same_name_as_id, inst_dup_a, inst_dup_b],
            config_dir: temp.path().join("config"),
            ..Default::default()
        };
        let ctx = non_interactive_ctx();

        // Missing query fails in non-interactive mode.
        assert!(resolve_instance(&mgr, None, &ctx).is_err());

        // Exact ID match takes precedence over another instance's name.
        let resolved = resolve_instance(&mgr, Some("alpha"), &ctx).expect("should match by ID");
        assert_eq!(resolved.id(), "alpha");

        // Case-insensitive unique name match succeeds.
        let by_name =
            resolve_instance(&mgr, Some("first pack"), &ctx).expect("should match by name");
        assert_eq!(by_name.id(), "alpha");

        // Ambiguous name returns an error listing all candidate IDs.
        let ambig_err = resolve_instance(&mgr, Some("SHARED NAME"), &ctx)
            .expect_err("ambiguous instance name should fail")
            .to_string();
        assert!(
            ambig_err.contains("dup-1") && ambig_err.contains("dup-2"),
            "ambiguous error should list candidate IDs, got: {ambig_err}"
        );

        // Unknown query fails with the query string in the error.
        let missing_err = resolve_instance(&mgr, Some("nonexistent"), &ctx)
            .expect_err("unknown instance should fail")
            .to_string();
        assert!(
            missing_err.contains("nonexistent"),
            "not-found error should mention query, got: {missing_err}"
        );
    }

    #[test]
    fn test_resolve_account_matching_active_and_errors() {
        let ctx = non_interactive_ctx();

        // Empty store fails when no account is specified.
        let empty_store = AccountStore::new();
        assert!(resolve_account(&empty_store, None, &ctx).is_err());

        // Store with accounts and an active account returns active account when query is None.
        let mut store = AccountStore::new();
        let steve = Account::new_offline("Steve").expect("valid offline account");
        let alex = Account::new_offline("Alex").expect("valid offline account");
        let ms_steve =
            Account::new_microsoft("steve", "550e8400-e29b-41d4-a716-446655440000", None)
                .expect("valid microsoft account");

        let steve_uuid = steve.uuid;
        let alex_uuid = alex.uuid;
        let ms_steve_uuid = ms_steve.uuid;

        store.add_account(steve);
        store.add_account(alex);
        store.add_account(ms_steve);
        store
            .set_active_account(alex_uuid)
            .expect("should set active account");

        let active = resolve_account(&store, None, &ctx).expect("should return active account");
        assert_eq!(active.uuid, alex_uuid);

        // Exact UUID match succeeds even when username is ambiguous.
        let by_uuid = resolve_account(&store, Some(&ms_steve_uuid.to_string()), &ctx)
            .expect("should match by UUID");
        assert_eq!(by_uuid.uuid, ms_steve_uuid);

        // Unique username matches case-insensitively.
        let by_name = resolve_account(&store, Some("ALEX"), &ctx)
            .expect("should match unique username case-insensitively");
        assert_eq!(by_name.uuid, alex_uuid);

        // Ambiguous username returns an error listing both UUIDs.
        let ambig_err = resolve_account(&store, Some("Steve"), &ctx)
            .expect_err("ambiguous username should fail")
            .to_string();
        assert!(
            ambig_err.contains(&steve_uuid.to_string())
                && ambig_err.contains(&ms_steve_uuid.to_string()),
            "ambiguous error should list candidate UUIDs, got: {ambig_err}"
        );

        // Unknown query fails with query included.
        let missing_err = resolve_account(&store, Some("Herobrine"), &ctx)
            .expect_err("unknown account should fail")
            .to_string();
        assert!(
            missing_err.contains("Herobrine"),
            "not-found error should mention query, got: {missing_err}"
        );

        // Store with accounts but no active account fails in non-interactive mode when query is None.
        let temp = TempDirGuard::create_in_temp("cli_resolve_account_no_active")
            .expect("failed to create tempdir");
        let accounts_file = temp.path().join("accounts.json");
        std::fs::write(
            &accounts_file,
            format!(
                r#"{{"accounts":[{{"uuid":"{alex_uuid}","username":"Alex","account_type":"offline"}}],"active_uuid":null}}"#
            ),
        )
        .expect("should write accounts.json");
        let no_active_store =
            AccountStore::load_or_default(&accounts_file).expect("should load accounts.json");
        assert!(no_active_store.active_account().is_none());
        assert!(resolve_account(&no_active_store, None, &ctx).is_err());
    }
}
