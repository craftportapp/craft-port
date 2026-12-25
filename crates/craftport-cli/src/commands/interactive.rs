// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::bail;
use craftport_i18n::t;

use crate::{
    cli::LaunchArgs,
    commands::{CliContext, launch},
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
        .item("exit", t!("cli-interactive-action-exit", "Exit"), "")
        .interact();

    match action {
        Ok("launch") => {
            launch::run(ctx, &LaunchArgs::default()).await?;
            Ok(())
        }
        Ok(_) => Ok(()),

        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_core::{LauncherConfig, LauncherDirs};
    use std::path::PathBuf;

    #[tokio::test]
    async fn test_interactive_run_rejects_non_interactive_context() {
        let dirs = LauncherDirs::with_paths(
            PathBuf::from("/mock/config"),
            PathBuf::from("/mock/data"),
            PathBuf::from("/mock/cache"),
        );
        let ctx = CliContext::new(dirs, LauncherConfig::default(), true);

        let err = run(&ctx)
            .await
            .expect_err("interactive mode must fail when context is non-interactive");
        assert!(
            !err.to_string().is_empty(),
            "error message should describe why interactive mode failed"
        );
    }
}
