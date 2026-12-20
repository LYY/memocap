use crate::{ActivityCommand, Command};
use anyhow::{bail, Result};
use memocap::{
    activity::ActivityBackend,
    config,
    operation::{self, Caller, Command as Action, Request},
    receipt::Receipt,
    scope::PlacementId,
};

mod render;
mod scope;

pub(super) fn run(command: Command, options: &crate::Cli) -> Result<()> {
    let caller = options.caller_json.clone().unwrap_or_default();
    let mut failure = Receipt::new("command");
    failure.caller = caller.clone();
    let execution = prepare(command, options, caller).and_then(|request| {
        failure.operation = request.command.name().into();
        failure.targets = request.targets.clone();
        if matches!(request.command, Action::ScopeResolve) {
            let mut receipt = Receipt::new("scope_resolve");
            receipt.targets = request.targets;
            receipt.caller = request.caller;
            return Ok(receipt);
        }
        let database = config::resolve_target()?;
        Ok(operation::execute(
            &database,
            &request,
            ActivityBackend::Local,
        ))
    });
    let receipt = match execution {
        Ok(receipt) => receipt,
        Err(error) => {
            failure.fail(
                "operation_failed",
                memocap::credentials::mask(&error.to_string()),
            );
            failure
        }
    };
    if options.json {
        println!("{}", serde_json::to_string(&receipt)?);
    } else {
        render::print(&receipt);
    }
    if let Some(warning) = &receipt.warning {
        eprintln!("activity warning: {warning}");
    }
    if !receipt.succeeded() {
        bail!(
            "{}",
            receipt
                .error
                .as_ref()
                .map_or("operation outcome unknown", |error| &error.message)
        );
    }
    Ok(())
}

fn prepare(command: Command, options: &crate::Cli, caller: Caller) -> Result<Request> {
    let targets = super::targets::resolve(&command, options)?;
    if targets.len() > 1
        && !matches!(
            command,
            Command::Recall { .. }
                | Command::Scope {
                    command: crate::ScopeCommand::Resolve
                }
        )
    {
        bail!("multiple targets are supported only by recall and scope resolve");
    }
    let command = match command {
        Command::Remember {
            content,
            r#type,
            tags,
            force,
            id,
            domain,
            universal,
            topic,
        } => Action::Remember {
            content,
            kind: r#type,
            tags,
            force,
            id,
            topic,
            placement: selected(domain, universal),
        },
        Command::Recall {
            query,
            r#match,
            limit,
            r#type,
            max_chars,
            library: _,
            placement,
            domain,
            universal,
        } => Action::Recall {
            query,
            match_mode: r#match,
            limit,
            kind: r#type,
            max_chars,
            discovery: super::recall::discovery(placement, domain, universal)?,
        },
        Command::Read { id, placement } => Action::Read { id, placement },
        Command::List {
            limit,
            offset,
            placement,
            domain,
            universal,
        } => Action::List {
            exact: placement.is_some(),
            placement: placement.or_else(|| selected(domain, universal)),
            limit,
            offset,
        },
        Command::Forget {
            id,
            domain,
            universal,
        } => Action::Forget {
            id,
            placement: selected(domain, universal),
        },
        Command::Status { read_only } => Action::Status { read_only },
        Command::Activity { command } => match command {
            ActivityCommand::List {
                writes,
                limit,
                offset,
                repository,
                session,
                operation,
            } => Action::ActivityList {
                writes,
                limit,
                offset,
                repository,
                session,
                filter_operation: operation,
            },
            ActivityCommand::Show { id } => Action::ActivityShow { id },
            ActivityCommand::Prepare => Action::ActivityPrepare,
        },
        Command::Scope { command } => scope::action(command)?,
        Command::Organize { .. } => {
            bail!("command requires dedicated dispatch")
        }
        Command::Web => bail!("command requires dedicated dispatch"),
    };
    let receipt = Receipt::new(command.name());
    Ok(Request {
        operation_id: receipt.operation_id.parse()?,
        targets,
        command,
        caller,
    })
}

fn selected(domain: Option<memocap::scope::DomainId>, universal: bool) -> Option<PlacementId> {
    domain
        .map(PlacementId::Domain)
        .or_else(|| universal.then_some(PlacementId::Universal))
}
