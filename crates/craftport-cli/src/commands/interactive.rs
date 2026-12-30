// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::bail;
use craftport_i18n::t;

use crate::{
    cli::launch::LaunchArgs,
    commands::{CliContext, account, instance, launch},
};

pub async fn run(ctx: &CliContext) -> anyhow::Result<()> {
    if !ctx.interactive {
        bail!(t!(
            "cli-interactive-error-tty-required",
            "Interactive mode requires an interactive terminal"
        ));
    }

    cliclack::intro(format!("Craft Port v{}", env!("CARGO_PKG_VERSION")))?;
    ctx.mark_prompt_open();

    let action = cliclack::select(t!("cli-interactive-prompt-action", "Select an action"))
        .item(
            "launch",
            t!("cli-interactive-action-launch", "Launch an instance"),
            "",
        )
        .item(
            "instance",
            t!("cli-interactive-action-instance", "Manage instances"),
            "",
        )
        .item(
            "account",
            t!("cli-interactive-action-account", "Manage accounts"),
            "",
        )
        .item("exit", t!("cli-interactive-action-exit", "Exit"), "")
        .interact();

    match action {
        Ok("launch") => {
            launch::run(ctx, &LaunchArgs::default()).await?;
            Ok(())
        }
        Ok("instance") => {
            instance::run_interactive(ctx).await?;
            Ok(())
        }
        Ok("account") => {
            account::run_interactive(ctx).await?;
            Ok(())
        }
        Ok(_) => Ok(()),

        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::non_interactive_ctx;

    #[tokio::test]
    async fn test_interactive_run_rejects_non_interactive_context() {
        let ctx = non_interactive_ctx();

        let err = run(&ctx)
            .await
            .expect_err("interactive mode must fail when context is non-interactive");
        assert!(
            !err.to_string().is_empty(),
            "error message should describe why interactive mode failed"
        );
    }
}
