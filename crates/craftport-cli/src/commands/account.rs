// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::bail;
use craftport_auth::{
    Account, AccountStore, AccountType, AuthError, CredentialStore,
    microsoft::{CLIENT_ID, LoginStage, MicrosoftAuth, session::MicrosoftLoginSession},
};
use craftport_i18n::{LocalizedResultExt, t};
use serde::Serialize;
use tracing::warn;
use uuid::Uuid;

use crate::{
    cli::account::{
        AccountArgs, AccountCommand, ActiveArgs, AddArgs, AddCommand, DeleteArgs, InfoArgs,
        ListArgs, MicrosoftAddArgs, OfflineAddArgs,
    },
    commands::CliContext,
    ui::{self, new_table, table_header},
};

pub(crate) fn resolve_account(
    store: &AccountStore,
    query: Option<&str>,
    ctx: &CliContext,
) -> anyhow::Result<Account> {
    let Some(query) = query else {
        let accounts = store.accounts();
        if accounts.is_empty() {
            bail!(t!(
                "cli-account-error-no-accounts",
                "No accounts configured"
            ));
        }

        if !ctx.interactive {
            bail!(t!(
                "cli-account-error-account-required",
                "Account username or UUID is required in non-interactive mode"
            ));
        }

        ctx.mark_prompt_open();
        let mut prompt = cliclack::select(t!("cli-account-prompt-account", "Select an account"))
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
                "cli-account-error-account-not-found",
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

#[derive(Debug, Serialize)]
struct AccountSummary {
    uuid: Uuid,
    username: String,
    account_type: AccountType,
    active: bool,
    skin_url: Option<String>,
}

fn run_list(ctx: &CliContext, args: &ListArgs) -> anyhow::Result<()> {
    let store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
    let active_uuid = store.active_uuid();

    let items: Vec<AccountSummary> = store
        .accounts()
        .iter()
        .map(|acc| AccountSummary {
            uuid: acc.uuid,
            username: acc.username.clone(),
            account_type: acc.account_type,
            active: active_uuid == Some(acc.uuid),
            skin_url: acc.skin_url.clone(),
        })
        .collect();

    ctx.output(&items, || {
        if args.quiet {
            for item in &items {
                ctx.write_stdout(&item.uuid.to_string())?;
            }
            return Ok(());
        }

        if items.is_empty() {
            ctx.print_warn(&t!("cli-account-list-empty", "No accounts configured"));
            return Ok(());
        }

        let mut table = new_table();
        table.set_header([
            ui::table_cell("", false),
            table_header(&t!("cli-account-col-username", "Username")),
            table_header(&t!("cli-account-col-type", "Type")),
            table_header(&t!("cli-account-col-uuid", "UUID")),
        ]);

        for item in &items {
            let type_label = match item.account_type {
                AccountType::Microsoft => t!("account-type-microsoft", "Microsoft"),
                AccountType::Offline => t!("account-type-offline", "Offline"),
            };
            table.add_row([
                ui::table_active_marker(item.active),
                ui::table_cell(&item.username, item.active),
                ui::table_account_type_cell(item.account_type, &type_label),
                ui::table_muted_cell(&item.uuid.to_string()),
            ]);
        }

        ctx.write_stderr(&table.to_string());
        Ok(())
    })
}

#[derive(Debug, Serialize)]
struct ActiveOutput {
    uuid: Uuid,
    username: String,
}

fn run_active(ctx: &CliContext, args: &ActiveArgs) -> anyhow::Result<()> {
    let mut store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;

    if let Some(query) = args.account.as_deref() {
        let account = resolve_account(&store, Some(query), ctx)?;
        store.set_active_account(account.uuid).localize()?;
        store.save(&ctx.dirs.accounts_file()).localize()?;

        let output = ActiveOutput {
            uuid: account.uuid,
            username: account.username,
        };
        return ctx.output(&output, || {
            let msg = t!(
                "cli-account-active-set",
                "Active account set to {username} ({uuid})",
                username = output.username,
                uuid = output.uuid
            );
            if ctx.has_intro() {
                ctx.finish_outro(msg)?;
            } else {
                ctx.print_ok(&msg);
            }
            Ok(())
        });
    }

    let output = store.active_account().map(|acc| ActiveOutput {
        uuid: acc.uuid,
        username: acc.username.clone(),
    });

    ctx.output(&output, || {
        match &output {
            Some(active) => ctx.print_kv(
                &t!("cli-account-label-active", "Active account"),
                &active.username,
                Some(&active.uuid.to_string()),
            ),
            None => ctx.print_warn(&t!("cli-account-active-none", "No active account selected")),
        }
        Ok(())
    })
}

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum CredentialStatus {
    Valid,
    Expired,
    Missing,
    Unavailable,
}

#[derive(Debug, Serialize)]
struct InfoOutput {
    uuid: Uuid,
    username: String,
    account_type: AccountType,
    active: bool,
    skin_url: Option<String>,
    credential_status: Option<CredentialStatus>,
}

async fn run_info(ctx: &CliContext, args: &InfoArgs) -> anyhow::Result<()> {
    let store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
    let account = resolve_account(&store, args.account.as_deref(), ctx)?;
    let active = store.active_uuid() == Some(account.uuid);

    let credential_status = match account.account_type {
        AccountType::Microsoft => Some(match CredentialStore::get(account.uuid).await {
            Ok(tokens) if !tokens.is_expired() => CredentialStatus::Valid,
            Ok(_) => CredentialStatus::Expired,
            Err(AuthError::CredentialNotFound) => CredentialStatus::Missing,
            Err(err) => {
                warn!(
                    "Failed to inspect credentials for account {}: {err}",
                    account.uuid
                );
                CredentialStatus::Unavailable
            }
        }),
        AccountType::Offline => None,
    };

    let output = InfoOutput {
        uuid: account.uuid,
        username: account.username.clone(),
        account_type: account.account_type,
        active,
        skin_url: account.skin_url.clone(),
        credential_status,
    };

    ctx.output(&output, || {
        let mut title = ui::format_title(&account.username);
        if active {
            title.push(' ');
            title.push_str(&ui::format_active_badge(&t!(
                "cli-account-badge-active",
                "active"
            )));
        }
        ctx.write_stderr(&title);

        ctx.print_kv(
            &t!("cli-account-label-uuid", "UUID"),
            &account.uuid.to_string(),
            None,
        );
        let type_label = match account.account_type {
            AccountType::Microsoft => t!("account-type-microsoft", "Microsoft"),
            AccountType::Offline => t!("account-type-offline", "Offline"),
        };
        ctx.print_kv(&t!("cli-account-label-type", "Type"), &type_label, None);

        if let Some(status) = credential_status {
            let (val, detail) = match status {
                CredentialStatus::Valid => (t!("cli-account-cred-valid", "Valid"), None),
                CredentialStatus::Expired => (
                    t!("cli-account-cred-expired", "Expired"),
                    Some(t!(
                        "cli-account-cred-expired-detail",
                        "will refresh on launch"
                    )),
                ),
                CredentialStatus::Missing => (t!("cli-account-cred-missing", "Missing"), None),
                CredentialStatus::Unavailable => {
                    (t!("cli-account-cred-unavailable", "Unavailable"), None)
                }
            };
            ctx.print_kv(
                &t!("cli-account-label-credentials", "Credentials"),
                &val,
                detail.as_deref(),
            );
            if status == CredentialStatus::Missing {
                ctx.print_warn(&t!(
                    "cli-account-warning-missing-credentials",
                    "Stored credentials are missing; log in again to refresh this account"
                ));
            }
        }

        if let Some(skin_url) = &account.skin_url {
            ctx.print_kv(&t!("cli-account-label-skin", "Skin"), skin_url, None);
        }

        Ok(())
    })
}

#[derive(Serialize)]
struct DeleteOutput {
    deleted_uuid: Uuid,
    deleted_username: String,
    active_uuid: Option<Uuid>,
}

async fn run_delete(ctx: &CliContext, args: &DeleteArgs) -> anyhow::Result<()> {
    let mut store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
    let account = resolve_account(&store, args.account.as_deref(), ctx)?;

    if !args.yes {
        if !ctx.interactive {
            bail!(t!(
                "cli-account-error-delete-confirm",
                "Pass --yes to delete an account in non-interactive mode"
            ));
        }

        ctx.mark_prompt_open();
        let confirmed = cliclack::confirm(t!(
            "cli-account-confirm-delete",
            "Delete account '{username}' ({uuid})?",
            username = account.username,
            uuid = account.uuid,
        ))
        .initial_value(false)
        .interact()?;

        if !confirmed {
            bail!(t!("cli-account-delete-cancelled", "Deletion cancelled"));
        }
    }

    let deleted_uuid = account.uuid;
    let deleted_username = account.username;

    let removed = store.remove_account(deleted_uuid).localize()?;
    store.save(&ctx.dirs.accounts_file()).localize()?;

    if removed.account_type == AccountType::Microsoft
        && let Err(err) = CredentialStore::delete(deleted_uuid).await
    {
        warn!("Failed to remove credentials for account {deleted_uuid}: {err}");
        ctx.print_warn(&t!(
            "cli-account-warning-remove-credentials",
            "Account removed, but failed to delete stored credentials: {err}",
            err = err
        ));
    }

    let output = DeleteOutput {
        deleted_uuid,
        deleted_username,
        active_uuid: store.active_uuid(),
    };

    ctx.output(&output, || {
        let msg = t!(
            "cli-account-deleted",
            "Deleted account '{username}' ({uuid})",
            username = output.deleted_username,
            uuid = output.deleted_uuid
        );
        if ctx.has_intro() {
            ctx.finish_outro(msg)?;
        } else {
            ctx.print_ok(&msg);
        }
        Ok(())
    })
}

#[derive(Debug, Serialize)]
struct AddOutput {
    uuid: Uuid,
    username: String,
    account_type: AccountType,
    active: bool,
}

fn run_add_offline(ctx: &CliContext, args: &OfflineAddArgs) -> anyhow::Result<()> {
    if !ctx.config.enable_offline {
        bail!(t!(
            "offline-disabled-dialog-body",
            "You must launch the game at least once with an official Microsoft account before adding an offline account."
        ));
    }

    let raw_username = match &args.username {
        Some(name) => name.clone(),
        None => {
            if !ctx.interactive {
                bail!(t!(
                    "cli-account-error-username-required",
                    "Username is required in non-interactive mode"
                ));
            }

            ctx.mark_prompt_open();
            cliclack::input(t!("cli-account-prompt-username", "Offline username"))
                .validate(|input: &String| Account::validate_username(input.trim()).localize())
                .interact()?
        }
    };

    let account = Account::new_offline(raw_username.trim()).localize()?;
    let mut store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
    store.add_account(account.clone());
    store.save(&ctx.dirs.accounts_file()).localize()?;

    let output = AddOutput {
        uuid: account.uuid,
        username: account.username,
        account_type: account.account_type,
        active: store.active_uuid() == Some(account.uuid),
    };

    ctx.output(&output, || {
        let msg = t!(
            "cli-account-added",
            "Added account '{username}' ({uuid})",
            username = output.username,
            uuid = output.uuid
        );
        if ctx.has_intro() {
            ctx.finish_outro(msg)?;
        } else {
            ctx.print_ok(&msg);
        }
        Ok(())
    })
}

async fn run_add_microsoft(ctx: &CliContext, args: &MicrosoftAddArgs) -> anyhow::Result<()> {
    if ctx.json && args.no_browser {
        bail!(t!(
            "cli-account-error-ms-login-json-no-browser",
            "--no-browser cannot be used with --json"
        ));
    }

    if let Err(err) = CLIENT_ID.load().await {
        warn!("Failed to load custom Microsoft client ID from keyring: {err}");
    }
    let client_id = CLIENT_ID
        .resolve()
        .ok_or(AuthError::ClientIdNotSet)
        .localize()?;

    let session = MicrosoftLoginSession::start(&client_id).await.localize()?;
    let auth_url = session.auth_url.to_string();

    if !args.no_browser
        && let Err(err) = open::that_detached(&auth_url)
    {
        warn!("Failed to open browser for Microsoft login: {err}");
        if ctx.json {
            bail!(t!(
                "cli-account-error-open-browser",
                "Failed to open browser for Microsoft login: {err}",
                err = err
            ));
        }
        ctx.print_warn(&t!(
            "cli-account-warning-open-browser",
            "Could not open browser automatically; open the link below manually"
        ));
    }
    ctx.print_kv(
        &t!("cli-account-label-login-url", "Login URL"),
        &auth_url,
        None,
    );

    let pb = ctx.spinner(t!(
        "cli-account-stage-waiting-browser",
        "Waiting for Microsoft sign-in in browser..."
    ));

    let login_res = MicrosoftAuth::login_with_progress(session, &ctx.client, |stage| {
        let msg = match stage {
            LoginStage::WaitingCallback => t!(
                "cli-account-stage-waiting-browser",
                "Waiting for Microsoft sign-in in browser..."
            ),
            LoginStage::ExchangingMicrosoftToken => t!(
                "cli-account-stage-ms-token",
                "Exchanging Microsoft authorization code..."
            ),
            LoginStage::AuthenticatingXbox => {
                t!("cli-account-stage-xbox", "Authenticating with Xbox Live...")
            }
            LoginStage::AuthenticatingXsts => {
                t!("cli-account-stage-xsts", "Authenticating with XSTS...")
            }
            LoginStage::AuthenticatingMinecraft => t!(
                "cli-account-stage-minecraft",
                "Authenticating with Minecraft..."
            ),
            LoginStage::FetchingProfile => {
                t!("cli-account-stage-profile", "Fetching Minecraft profile...")
            }
        };
        pb.set_message(msg);
    })
    .await;

    let login_res = match login_res {
        Ok(res) => res,
        Err(err) => {
            pb.finish_and_clear();
            return Err(err).localize()?;
        }
    };

    pb.set_message(t!("cli-account-stage-saving", "Saving credentials..."));

    let save_res = async {
        CredentialStore::set(login_res.account.uuid, &login_res.tokens)
            .await
            .localize()?;
        let mut store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
        store.add_account(login_res.account.clone());
        store.save(&ctx.dirs.accounts_file()).localize()?;
        Ok::<AccountStore, anyhow::Error>(store)
    }
    .await;
    pb.finish_and_clear();
    let store = save_res?;

    let output = AddOutput {
        uuid: login_res.account.uuid,
        username: login_res.account.username,
        account_type: login_res.account.account_type,
        active: store.active_uuid() == Some(login_res.account.uuid),
    };

    ctx.output(&output, || {
        let msg = t!(
            "cli-account-added",
            "Added account '{username}' ({uuid})",
            username = output.username,
            uuid = output.uuid
        );
        if ctx.has_intro() {
            ctx.finish_outro(msg)?;
        } else {
            ctx.print_ok(&msg);
        }
        Ok(())
    })
}

async fn run_add(ctx: &CliContext, args: &AddArgs) -> anyhow::Result<()> {
    match &args.command {
        Some(AddCommand::Microsoft(ms)) => run_add_microsoft(ctx, ms).await,
        Some(AddCommand::Offline(off)) => run_add_offline(ctx, off),
        None => {
            if !ctx.interactive {
                bail!(t!(
                    "cli-account-error-add-type-required",
                    "Account type ('microsoft' or 'offline') is required in non-interactive mode"
                ));
            }

            ctx.mark_prompt_open();
            let offline_hint = if ctx.config.enable_offline {
                String::new()
            } else {
                t!("cli-account-hint-offline-disabled", "disabled")
            };
            let kind =
                cliclack::select(t!("cli-account-prompt-add-type", "Select an account type"))
                    .item("microsoft", t!("account-type-microsoft", "Microsoft"), "")
                    .item(
                        "offline",
                        t!("account-type-offline", "Offline"),
                        offline_hint,
                    )
                    .interact()?;

            match kind {
                "microsoft" => run_add_microsoft(ctx, &MicrosoftAddArgs::default()).await,
                "offline" => run_add_offline(ctx, &OfflineAddArgs::default()),
                _ => Ok(()),
            }
        }
    }
}

pub async fn run(ctx: &CliContext, args: &AccountArgs) -> anyhow::Result<()> {
    match &args.command {
        AccountCommand::Active(args) => run_active(ctx, args),
        AccountCommand::Add(args) => run_add(ctx, args).await,
        AccountCommand::Delete(args) => run_delete(ctx, args).await,
        AccountCommand::Info(args) => run_info(ctx, args).await,
        AccountCommand::List(args) => run_list(ctx, args),
    }
}

pub async fn run_interactive(ctx: &CliContext) -> anyhow::Result<()> {
    if !ctx.interactive {
        bail!(t!(
            "cli-interactive-error-tty-required",
            "Interactive mode requires an interactive terminal"
        ));
    }

    ctx.mark_prompt_open();
    let action = cliclack::select(t!("cli-account-prompt-action", "Select an account action"))
        .item("list", t!("cli-account-action-list", "List accounts"), "")
        .item(
            "info",
            t!("cli-account-action-info", "Show account info"),
            "",
        )
        .item("add", t!("cli-account-action-add", "Add an account"), "")
        .item(
            "active",
            t!("cli-account-action-active", "Switch active account"),
            "",
        )
        .item(
            "delete",
            t!("cli-account-action-delete", "Delete an account"),
            "",
        )
        .interact()?;

    match action {
        "list" => run_list(ctx, &ListArgs::default()),
        "info" => run_info(ctx, &InfoArgs::default()).await,
        "add" => run_add(ctx, &AddArgs::default()).await,
        "delete" => run_delete(ctx, &DeleteArgs::default()).await,
        "active" => {
            let store = AccountStore::load_or_default(&ctx.dirs.accounts_file()).localize()?;
            let account = resolve_account(&store, None, ctx)?;
            run_active(
                ctx,
                &ActiveArgs {
                    account: Some(account.uuid.to_string()),
                },
            )
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cli::ColorChoice, test_util::non_interactive_ctx};
    use craftport_common::{Language, fs::TempDirGuard, test_util::strip_bidi_isolates};
    use craftport_core::{LauncherConfig, test_util::mock_dirs_in};
    use craftport_i18n::apply_language;

    fn ctx_in(temp: &TempDirGuard, config: LauncherConfig, json: bool) -> CliContext {
        CliContext::new(mock_dirs_in(temp.path()), config, true, json)
    }

    fn extract_test_stdout(output: &std::process::Output, test_name: &str) -> String {
        let raw = String::from_utf8_lossy(&output.stdout);
        let start_marker = format!("test {test_name} ... ");
        let after_start = raw
            .split_once(&start_marker)
            .map(|(_, rest)| rest)
            .unwrap_or_else(|| panic!("missing start marker '{start_marker}' in:\n{raw}"));
        let before_result = after_start
            .split_once("\ntest result:")
            .map(|(body, _)| body)
            .unwrap_or_else(|| panic!("missing test result marker in:\n{raw}"));
        before_result
            .strip_suffix("ok\n")
            .or_else(|| before_result.strip_suffix("ok\r\n"))
            .unwrap_or_else(|| panic!("missing trailing 'ok' in:\n{before_result}"))
            .to_owned()
    }

    fn save_accounts(ctx: &CliContext, accounts: &[Account], active_uuid: Option<Uuid>) {
        let mut store = AccountStore::new();
        for acc in accounts {
            store.add_account(acc.clone());
        }
        if let Some(uuid) = active_uuid {
            store
                .set_active_account(uuid)
                .expect("active_uuid should exist in test store");
        }
        store
            .save(&ctx.dirs.accounts_file())
            .expect("failed to save test accounts.json");
    }

    #[test]
    fn test_resolve_account_matching_and_errors() {
        let ctx = non_interactive_ctx();

        // Empty store fails when no query is supplied.
        let empty = AccountStore::new();
        assert!(resolve_account(&empty, None, &ctx).is_err());

        let steve = Account::new_offline("Steve").expect("valid offline account");
        let alex = Account::new_offline("Alex").expect("valid offline account");
        let ms_steve =
            Account::new_microsoft("steve", "550e8400-e29b-41d4-a716-446655440000", None)
                .expect("valid microsoft account");

        let steve_uuid = steve.uuid;
        let alex_uuid = alex.uuid;
        let ms_steve_uuid = ms_steve.uuid;

        let mut store = AccountStore::new();
        store.add_account(steve);
        store.add_account(alex);
        store.add_account(ms_steve);
        store
            .set_active_account(alex_uuid)
            .expect("active account should be set");

        // Unlike launch, resolve_account requires an explicit query in non-interactive mode
        // even when an active account exists.
        assert!(
            resolve_account(&store, None, &ctx).is_err(),
            "missing query in non-interactive mode must fail instead of silently picking active"
        );

        // Exact UUID match succeeds even when multiple accounts share the same username.
        let by_uuid = resolve_account(&store, Some(&ms_steve_uuid.to_string()), &ctx)
            .expect("should match by exact UUID");
        assert_eq!(by_uuid.uuid, ms_steve_uuid);

        // Case-insensitive unique username match succeeds.
        let by_name =
            resolve_account(&store, Some("ALEX"), &ctx).expect("should match unique username");
        assert_eq!(by_name.uuid, alex_uuid);

        // Ambiguous username fails and lists every matching UUID.
        let ambig_err = resolve_account(&store, Some("Steve"), &ctx)
            .expect_err("ambiguous username must fail")
            .to_string();
        assert!(
            ambig_err.contains(&steve_uuid.to_string())
                && ambig_err.contains(&ms_steve_uuid.to_string()),
            "ambiguous error should list candidate UUIDs, got: {ambig_err}"
        );

        // Unknown account fails and mentions the query.
        let missing_err = resolve_account(&store, Some("Herobrine"), &ctx)
            .expect_err("unknown account must fail")
            .to_string();
        assert!(
            missing_err.contains("Herobrine"),
            "not-found error should mention query, got: {missing_err}"
        );
    }

    #[tokio::test]
    async fn test_run_list_empty_quiet_table_and_json() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_ACCOUNT_LIST_TEST_MODE";
        const TEST_NAME: &str =
            "commands::account::tests::test_run_list_empty_quiet_table_and_json";

        let ms_uuid = Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000")
            .expect("static test UUID must parse");
        let skin_url = "https://textures.minecraft.net/texture/testskin";
        let make_accounts = || {
            let ms = Account::new_microsoft("Steve", ms_uuid.to_string(), Some(skin_url.into()))
                .expect("valid ms account");
            let off = Account::new_offline("Alex").expect("valid offline account");
            (ms, off)
        };

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("empty_json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_list_empty_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                run(
                    &ctx,
                    &AccountArgs {
                        command: AccountCommand::List(ListArgs::default()),
                    },
                )
                .await
                .expect("empty list JSON should succeed");
                return;
            }
            Some("empty_human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_list_empty_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                run_list(&ctx, &ListArgs::default()).expect("empty list human should succeed");
                return;
            }
            Some("json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_list_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                let (ms, off) = make_accounts();
                save_accounts(&ctx, &[ms.clone(), off], Some(ms.uuid));
                run_list(&ctx, &ListArgs::default()).expect("list JSON should succeed");
                return;
            }
            Some("quiet") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_list_quiet")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                let (ms, off) = make_accounts();
                save_accounts(&ctx, &[ms.clone(), off], Some(ms.uuid));
                run_list(&ctx, &ListArgs { quiet: true }).expect("list --quiet should succeed");
                return;
            }
            Some("table") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_list_table")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                let (ms, off) = make_accounts();
                save_accounts(&ctx, &[ms.clone(), off], Some(ms.uuid));
                run_list(&ctx, &ListArgs::default()).expect("list table should succeed");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let (ms, off) = make_accounts();

        let empty_json = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "empty_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let empty_body = extract_test_stdout(&empty_json, TEST_NAME);
        let empty_val: serde_json::Value =
            serde_json::from_str(empty_body.trim()).expect("empty list should emit valid JSON");
        assert_eq!(empty_val, serde_json::json!([]));
        assert!(
            String::from_utf8_lossy(&empty_json.stderr)
                .trim()
                .is_empty()
        );

        let empty_human = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "empty_human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let empty_stderr = String::from_utf8_lossy(&empty_human.stderr);
        assert!(
            empty_stderr.contains("No accounts configured"),
            "expected empty warning on stderr, got:\n{empty_stderr}"
        );
        assert!(
            extract_test_stdout(&empty_human, TEST_NAME)
                .trim()
                .is_empty()
        );

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_body = extract_test_stdout(&json_out, TEST_NAME);
        let items: serde_json::Value =
            serde_json::from_str(json_body.trim()).expect("list should emit valid JSON array");
        let arr = items.as_array().expect("list JSON must be an array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["uuid"], ms.uuid.to_string());
        assert_eq!(arr[0]["username"], "Steve");
        assert_eq!(arr[0]["account_type"], "microsoft");
        assert_eq!(arr[0]["active"], true);
        assert_eq!(arr[0]["skin_url"], skin_url);
        assert_eq!(arr[1]["uuid"], off.uuid.to_string());
        assert_eq!(arr[1]["username"], "Alex");
        assert_eq!(arr[1]["account_type"], "offline");
        assert_eq!(arr[1]["active"], false);
        assert!(arr[1]["skin_url"].is_null());
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());

        let quiet_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "quiet")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let quiet_body = extract_test_stdout(&quiet_out, TEST_NAME);
        let lines: Vec<&str> = quiet_body.lines().collect();
        assert_eq!(lines, vec![ms.uuid.to_string(), off.uuid.to_string()]);
        assert!(String::from_utf8_lossy(&quiet_out.stderr).trim().is_empty());

        let table_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "table")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let table_stderr = String::from_utf8_lossy(&table_out.stderr);
        for needle in [
            "Username",
            "Type",
            "UUID",
            "*",
            "Steve",
            "Microsoft",
            &ms.uuid.to_string(),
            "Alex",
            "Offline",
            &off.uuid.to_string(),
        ] {
            assert!(
                table_stderr.contains(needle),
                "expected '{needle}' in table stderr, got:\n{table_stderr}"
            );
        }
        assert!(extract_test_stdout(&table_out, TEST_NAME).trim().is_empty());
    }

    #[tokio::test]
    async fn test_run_active_get_set_and_json() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_ACCOUNT_ACTIVE_TEST_MODE";
        const TEST_NAME: &str = "commands::account::tests::test_run_active_get_set_and_json";

        let steve = Account::new_offline("Steve").expect("valid offline account");
        let alex = Account::new_offline("Alex").expect("valid offline account");

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("none_json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_active_none_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                run_active(&ctx, &ActiveArgs::default()).expect("active query JSON should succeed");
                return;
            }
            Some("none_human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_active_none_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                run_active(&ctx, &ActiveArgs::default())
                    .expect("active query human should succeed");
                return;
            }
            Some("get_json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_active_get_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_accounts(&ctx, &[steve.clone(), alex.clone()], Some(steve.uuid));
                run_active(&ctx, &ActiveArgs::default()).expect("active get JSON should succeed");
                return;
            }
            Some("get_human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_active_get_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_accounts(&ctx, &[steve.clone(), alex.clone()], Some(steve.uuid));
                run_active(&ctx, &ActiveArgs::default()).expect("active get human should succeed");
                return;
            }
            Some("set_json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_active_set_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_accounts(&ctx, &[steve.clone(), alex.clone()], Some(steve.uuid));
                run(
                    &ctx,
                    &AccountArgs {
                        command: AccountCommand::Active(ActiveArgs {
                            account: Some("alex".to_string()),
                        }),
                    },
                )
                .await
                .expect("active set JSON should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert_eq!(reloaded.active_uuid(), Some(alex.uuid));
                return;
            }
            Some("set_human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_active_set_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_accounts(&ctx, &[steve.clone(), alex.clone()], Some(steve.uuid));
                run_active(
                    &ctx,
                    &ActiveArgs {
                        account: Some(alex.uuid.to_string()),
                    },
                )
                .expect("active set human should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert_eq!(reloaded.active_uuid(), Some(alex.uuid));
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let none_json = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "none_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let none_body = extract_test_stdout(&none_json, TEST_NAME);
        let none_val: serde_json::Value =
            serde_json::from_str(none_body.trim()).expect("none active JSON should parse");
        assert!(none_val.is_null());

        let none_human = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "none_human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let none_stderr = String::from_utf8_lossy(&none_human.stderr);
        assert!(
            none_stderr.contains("No active account selected"),
            "expected no-active warning, got:\n{none_stderr}"
        );

        let get_json = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "get_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let get_body = extract_test_stdout(&get_json, TEST_NAME);
        let get_val: serde_json::Value =
            serde_json::from_str(get_body.trim()).expect("get active JSON should parse");
        assert_eq!(get_val["uuid"], steve.uuid.to_string());
        assert_eq!(get_val["username"], "Steve");

        let get_human = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "get_human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let get_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&get_human.stderr));
        assert!(
            get_stderr.contains("Steve") && get_stderr.contains(&steve.uuid.to_string()),
            "expected active account details on stderr, got:\n{get_stderr}"
        );

        let set_json = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "set_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let set_body = extract_test_stdout(&set_json, TEST_NAME);
        let set_val: serde_json::Value =
            serde_json::from_str(set_body.trim()).expect("set active JSON should parse");
        assert_eq!(set_val["uuid"], alex.uuid.to_string());
        assert_eq!(set_val["username"], "Alex");
        assert!(String::from_utf8_lossy(&set_json.stderr).trim().is_empty());

        let set_human = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "set_human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let set_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&set_human.stderr));
        assert!(
            set_stderr.contains("Alex") && set_stderr.contains(&alex.uuid.to_string()),
            "expected active-set confirmation on stderr, got:\n{set_stderr}"
        );
    }

    #[tokio::test]
    async fn test_run_info_offline_json_human_and_credential_status_serde() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_ACCOUNT_INFO_TEST_MODE";
        const TEST_NAME: &str = "commands::account::tests::test_run_info_offline_json_human_and_credential_status_serde";

        let steve = Account::new_offline("Steve").expect("valid offline account");

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_info_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_accounts(&ctx, std::slice::from_ref(&steve), Some(steve.uuid));
                run(
                    &ctx,
                    &AccountArgs {
                        command: AccountCommand::Info(InfoArgs {
                            account: Some("steve".to_string()),
                        }),
                    },
                )
                .await
                .expect("info JSON should succeed");
                return;
            }
            Some("human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_info_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_accounts(&ctx, std::slice::from_ref(&steve), Some(steve.uuid));
                run_info(
                    &ctx,
                    &InfoArgs {
                        account: Some(steve.uuid.to_string()),
                    },
                )
                .await
                .expect("info human should succeed");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        // Verify all CredentialStatus variants serialize in snake_case.
        for (status, expected) in [
            (CredentialStatus::Valid, "\"valid\""),
            (CredentialStatus::Expired, "\"expired\""),
            (CredentialStatus::Missing, "\"missing\""),
            (CredentialStatus::Unavailable, "\"unavailable\""),
        ] {
            assert_eq!(
                serde_json::to_string(&status).expect("CredentialStatus should serialize"),
                expected
            );
        }

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_body = extract_test_stdout(&json_out, TEST_NAME);
        let parsed: serde_json::Value =
            serde_json::from_str(json_body.trim()).expect("info should emit valid JSON");
        assert_eq!(parsed["uuid"], steve.uuid.to_string());
        assert_eq!(parsed["username"], "Steve");
        assert_eq!(parsed["account_type"], "offline");
        assert_eq!(parsed["active"], true);
        assert!(parsed["skin_url"].is_null());
        assert!(parsed["credential_status"].is_null());
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());

        let human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let human_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&human_out.stderr));
        for needle in ["Steve", "(active)", &steve.uuid.to_string(), "Offline"] {
            assert!(
                human_stderr.contains(needle),
                "expected '{needle}' in info stderr, got:\n{human_stderr}"
            );
        }
        assert!(
            !human_stderr.contains("Credentials") && !human_stderr.contains("Skin"),
            "offline account info should omit Credentials and Skin rows, got:\n{human_stderr}"
        );
    }

    #[tokio::test]
    async fn test_run_delete_confirmation_fallback_and_json() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_ACCOUNT_DELETE_TEST_MODE";
        const TEST_NAME: &str =
            "commands::account::tests::test_run_delete_confirmation_fallback_and_json";

        let steve = Account::new_offline("Steve").expect("valid offline account");
        let alex = Account::new_offline("Alex").expect("valid offline account");

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_del_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_accounts(&ctx, &[steve.clone(), alex.clone()], Some(steve.uuid));
                run(
                    &ctx,
                    &AccountArgs {
                        command: AccountCommand::Delete(DeleteArgs {
                            account: Some("Steve".to_string()),
                            yes: true,
                        }),
                    },
                )
                .await
                .expect("delete --yes JSON should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert_eq!(reloaded.accounts().len(), 1);
                assert_eq!(reloaded.active_uuid(), Some(alex.uuid));
                return;
            }
            Some("human") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_del_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_accounts(&ctx, std::slice::from_ref(&steve), Some(steve.uuid));
                run_delete(
                    &ctx,
                    &DeleteArgs {
                        account: Some(steve.uuid.to_string()),
                        yes: true,
                    },
                )
                .await
                .expect("delete --yes human should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert!(reloaded.accounts().is_empty());
                assert_eq!(reloaded.active_uuid(), None);
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        // Without --yes, non-interactive deletion must fail and leave accounts untouched.
        let temp =
            TempDirGuard::create_in_temp("cli_acc_del_no_yes").expect("failed to create tempdir");
        let ctx = ctx_in(&temp, LauncherConfig::default(), true);
        save_accounts(&ctx, std::slice::from_ref(&steve), Some(steve.uuid));
        let err = run_delete(
            &ctx,
            &DeleteArgs {
                account: Some("Steve".to_string()),
                yes: false,
            },
        )
        .await
        .expect_err("non-interactive delete without --yes must fail");
        assert!(err.to_string().contains("--yes"));
        let unchanged =
            AccountStore::load_or_default(&ctx.dirs.accounts_file()).expect("store should reload");
        assert_eq!(unchanged.accounts().len(), 1);

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_body = extract_test_stdout(&json_out, TEST_NAME);
        let parsed: serde_json::Value =
            serde_json::from_str(json_body.trim()).expect("delete should emit valid JSON");
        assert_eq!(parsed["deleted_uuid"], steve.uuid.to_string());
        assert_eq!(parsed["deleted_username"], "Steve");
        assert_eq!(parsed["active_uuid"], alex.uuid.to_string());
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());

        let human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let human_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&human_out.stderr));
        assert!(
            human_stderr.contains("Steve") && human_stderr.contains(&steve.uuid.to_string()),
            "expected deletion confirmation on stderr, got:\n{human_stderr}"
        );
    }

    #[tokio::test]
    async fn test_run_add_offline_microsoft_guards_and_interactive_rejection() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_ACCOUNT_ADD_TEST_MODE";
        const TEST_NAME: &str = "commands::account::tests::test_run_add_offline_microsoft_guards_and_interactive_rejection";

        let offline_enabled_cfg = || LauncherConfig {
            enable_offline: true,
            ..LauncherConfig::default()
        };

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json_first") => {
                let temp = TempDirGuard::create_in_temp("cli_acc_add_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, offline_enabled_cfg(), true);
                run(
                    &ctx,
                    &AccountArgs {
                        command: AccountCommand::Add(AddArgs {
                            command: Some(AddCommand::Offline(OfflineAddArgs {
                                username: Some("  Steve  ".to_string()),
                            })),
                        }),
                    },
                )
                .await
                .expect("add offline JSON should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert_eq!(reloaded.accounts().len(), 1);
                assert_eq!(reloaded.accounts()[0].username, "Steve");
                assert_eq!(reloaded.active_uuid(), Some(reloaded.accounts()[0].uuid));
                return;
            }
            Some("human_second") => {
                ColorChoice::Never.apply();
                apply_language(Language::English);
                let temp = TempDirGuard::create_in_temp("cli_acc_add_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, offline_enabled_cfg(), false);
                let steve = Account::new_offline("Steve").expect("valid offline account");
                save_accounts(&ctx, std::slice::from_ref(&steve), Some(steve.uuid));

                run_add_offline(
                    &ctx,
                    &OfflineAddArgs {
                        username: Some("Alex".to_string()),
                    },
                )
                .expect("adding second offline account should succeed");

                let reloaded = AccountStore::load_or_default(&ctx.dirs.accounts_file())
                    .expect("store should reload");
                assert_eq!(reloaded.accounts().len(), 2);
                // First account must remain active.
                assert_eq!(reloaded.active_uuid(), Some(steve.uuid));
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let temp =
            TempDirGuard::create_in_temp("cli_acc_add_errors").expect("failed to create tempdir");

        // Offline creation is blocked when enable_offline is false.
        let disabled_ctx = ctx_in(&temp, LauncherConfig::default(), true);
        assert!(
            run_add_offline(
                &disabled_ctx,
                &OfflineAddArgs {
                    username: Some("Steve".to_string()),
                },
            )
            .is_err(),
            "add offline must fail when enable_offline is false"
        );
        assert!(!disabled_ctx.dirs.accounts_file().exists());

        let enabled_ctx = ctx_in(&temp, offline_enabled_cfg(), true);

        // Missing username fails in non-interactive mode.
        assert!(run_add_offline(&enabled_ctx, &OfflineAddArgs::default()).is_err());

        // Invalid usernames fail validation.
        for invalid in ["ab", "bad name", "player-1"] {
            assert!(
                run_add_offline(
                    &enabled_ctx,
                    &OfflineAddArgs {
                        username: Some(invalid.to_string()),
                    },
                )
                .is_err(),
                "invalid username '{invalid}' must be rejected"
            );
        }

        // Bare `account add` without subcommand fails in non-interactive mode.
        assert!(run_add(&enabled_ctx, &AddArgs::default()).await.is_err());

        // `--json` combined with `--no-browser` fails immediately before touching keyring/browser.
        let ms_err = run_add_microsoft(&enabled_ctx, &MicrosoftAddArgs { no_browser: true })
            .await
            .expect_err("--json with --no-browser must fail");
        assert!(
            ms_err.to_string().contains("--no-browser") && ms_err.to_string().contains("--json"),
            "unexpected error for --json --no-browser: {ms_err}"
        );

        // Interactive account menu rejects non-interactive contexts.
        assert!(run_interactive(&non_interactive_ctx()).await.is_err());

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json_first")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_body = extract_test_stdout(&json_out, TEST_NAME);
        let parsed: serde_json::Value =
            serde_json::from_str(json_body.trim()).expect("add offline should emit valid JSON");
        let expected_uuid = Account::generate_offline_uuid("Steve");
        assert_eq!(parsed["uuid"], expected_uuid.to_string());
        assert_eq!(parsed["username"], "Steve");
        assert_eq!(parsed["account_type"], "offline");
        assert_eq!(parsed["active"], true);
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());

        let human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "human_second")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let human_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&human_out.stderr));
        let alex_uuid = Account::generate_offline_uuid("Alex");
        assert!(
            human_stderr.contains("Alex") && human_stderr.contains(&alex_uuid.to_string()),
            "expected added confirmation on stderr, got:\n{human_stderr}"
        );
    }
}
