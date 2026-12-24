use anyhow::Result;
use memocap::config;

use crate::Command;

mod observable;
pub(crate) mod organization;
mod recall;
mod targets;

pub(crate) fn run(command: Command, options: &crate::Cli) -> Result<()> {
    if matches!(command, Command::Web) {
        return memocap::web::run_blocking(config::resolve_target()?);
    }
    config::reject_legacy_remote_configuration()?;
    if let Command::Organize { command } = command {
        return organization::run(command, options);
    }
    observable::run(command, options)
}
