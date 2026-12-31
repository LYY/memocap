use crate::{ActivityCommand, Command};
use anyhow::{bail, Result};
use memocap::{
    activity::ActivityBackend,
    config,
    operation::{self, Caller, Command as Action, Request},
    receipt::Receipt,
    scope::PlacementId,
};
use std::io::Read;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionBody {
    reason: String,
    body: Option<String>,
    evidence: Option<String>,
    target_id: Option<i64>,
    target_revision: Option<i64>,
    restore_revision: Option<i64>,
}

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
    if matches!(
        command,
        Command::Revise { .. }
            | Command::History { .. }
            | Command::Capture { .. }
            | Command::Operation { .. }
            | Command::Forget { preview: true, .. }
            | Command::Forget {
                confirm: Some(_),
                ..
            }
    ) && !options.json
    {
        bail!("this operation requires --json");
    }
    if matches!(
        command,
        Command::Activity {
            command: ActivityCommand::Prepare
        }
    ) && !options.json
    {
        bail!("run `memocap activity prepare --json` to prepare the database");
    }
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
    let mut explicit_id = match &command {
        Command::Revise { operation_id, .. }
        | Command::Operation {
            command: crate::OperationCommand::Result { operation_id },
        } => Some(operation_id.clone()),
        Command::Forget { operation_id, .. } => operation_id.clone(),
        _ => None,
    };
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
        Command::Read {
            id,
            placement,
            state,
        } => Action::Read {
            id,
            placement,
            state,
        },
        Command::History { id, placement } => Action::History { id, placement },
        Command::Operation { .. } => Action::MutationResult,
        Command::Capture { command } => {
            use crate::CaptureCommand;
            use memocap::candidate::Action as Capture;
            let action = match command {
                CaptureCommand::Propose => Capture::Propose {
                    input: Box::new(capture_input()?),
                },
                CaptureCommand::List { state } => Capture::List { state },
                CaptureCommand::Show { id } => Capture::Show { id },
                CaptureCommand::Preview { id } => Capture::Preview {
                    id,
                    input: capture_input()?,
                },
                CaptureCommand::Review { id } => {
                    let input: memocap::candidate::Review = capture_input()?;
                    explicit_id = Some(input.operation_id.clone());
                    Capture::Review { id, input }
                }
                CaptureCommand::Stats { from, to } => Capture::Stats { from, to },
            };
            Action::Capture {
                action: Box::new(action),
            }
        }
        Command::Revise {
            id,
            placement,
            expected_revision,
            expected_hash,
            action,
            ref operation_id,
            ..
        } => {
            let mut input = Vec::new();
            std::io::stdin().take(65_537).read_to_end(&mut input)?;
            anyhow::ensure!(input.len() <= 65_536, "revision input exceeds 65536 bytes");
            let body: RevisionBody = serde_json::from_slice(&input)?;
            Action::Revise {
                change: memocap::revision::RevisionRequest {
                    memory_id: id,
                    placement,
                    expected_revision,
                    expected_hash,
                    operation_id: operation_id.to_string(),
                    action,
                    content: body.body,
                    reason: body.reason,
                    evidence: body.evidence,
                    target_memory_id: body.target_id,
                    target_revision: body.target_revision,
                    restore_revision: body.restore_revision,
                },
            }
        }
        Command::List {
            limit,
            offset,
            placement,
            state,
            domain,
            universal,
        } => Action::List {
            exact: placement.is_some(),
            placement: placement.or_else(|| selected(domain, universal)),
            limit,
            offset,
            state: state.unwrap_or_default(),
        },
        Command::Forget {
            id,
            placement,
            preview,
            confirm,
            expected_revision,
            ..
        } => match (placement, preview, confirm, expected_revision) {
            (Some(placement), true, None, None) => Action::ForgetPreview { id, placement },
            (Some(placement), false, Some(digest), Some(expected_revision)) => {
                Action::ForgetConfirm {
                    id,
                    placement,
                    digest,
                    expected_revision,
                }
            }
            _ => bail!("permanent deletion requires --placement and --preview or --confirm"),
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
        operation_id: explicit_id.unwrap_or(receipt.operation_id.parse()?),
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

fn capture_input<T: serde::de::DeserializeOwned>() -> Result<T> {
    let mut input = Vec::new();
    std::io::stdin().take(65_537).read_to_end(&mut input)?;
    anyhow::ensure!(input.len() <= 65_536, "capture input exceeds 65536 bytes");
    serde_json::from_slice(&input).map_err(|_| anyhow::anyhow!("invalid capture JSON input"))
}
