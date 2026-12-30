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
