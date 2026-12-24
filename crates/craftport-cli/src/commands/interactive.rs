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
