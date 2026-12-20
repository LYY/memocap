use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};

use memocap::scope;

mod commands;

#[derive(Parser)]
#[command(name = "memocap", version, about = "Local-first SQLite memory CLI")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    caller_json: Option<memocap::operation::Caller>,
    /// Select a local repository directory; repeat for recall or scope resolve (up to 8).
    #[arg(long, global = true, conflicts_with = "repository_id")]
    repo: Vec<std::path::PathBuf>,
    #[arg(long, global = true)]
    repository_id: Vec<scope::RepositoryId>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Inspect and apply confirmed organization groups across the local database.
    Organize {
        #[command(subcommand)]
        command: commands::organization::Command,
    },
    /// Store an explicit memory.
    Remember {
        content: String,
        #[arg(long, default_value = "context")]
        r#type: String,
        #[arg(long, default_value = "")]
        tags: String,
        /// Insert even if similar memories exist.
        #[arg(long)]
        force: bool,
        /// Overwrite an existing memory by id.
        #[arg(long)]
        id: Option<i64>,
        /// Store in an attached domain.
        #[arg(long, conflicts_with = "universal")]
        domain: Option<scope::DomainId>,
        /// Store in universal memory.
        #[arg(long)]
        universal: bool,
        /// Label memory with a topic.
        #[arg(long)]
        topic: Option<String>,
    },
    /// Search memory using SQLite full-text search.
    Recall {
        query: String,
        #[arg(long, value_enum, default_value_t = memocap::store::MatchMode::All)]
        r#match: memocap::store::MatchMode,
        #[arg(long, default_value_t = memocap::store::DEFAULT_RECALL_LIMIT)]
        limit: usize,
        #[arg(long)]
        r#type: Option<String>,
        #[arg(long)]
        max_chars: Option<usize>,
        /// Search the entire personal memory library (the default).
        #[arg(long, conflicts_with_all = ["placement", "domain", "universal"])]
        library: bool,
        /// Search only these exact origins; repeat for multiple origins.
        #[arg(long, conflicts_with_all = ["domain", "universal"])]
        placement: Vec<scope::PlacementId>,
        /// Search only this exact domain origin.
        #[arg(long, conflicts_with = "universal")]
        domain: Option<scope::DomainId>,
        /// Search only universal memory.
        #[arg(long)]
        universal: bool,
    },
    /// Read one full memory by its exact ID and origin placement.
    Read {
        id: i64,
        #[arg(long)]
        placement: scope::PlacementId,
    },
    /// Show newest memories.
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, conflicts_with_all = ["domain", "universal"])]
        placement: Option<scope::PlacementId>,
        /// Show only an attached domain.
        #[arg(long, conflicts_with = "universal")]
        domain: Option<scope::DomainId>,
        /// Show only universal memory.
        #[arg(long)]
        universal: bool,
    },
    /// Delete one memory by ID.
    Forget {
        id: i64,
        /// Delete only from an attached domain.
        #[arg(long, conflicts_with = "universal")]
        domain: Option<scope::DomainId>,
        /// Delete only from universal memory.
        #[arg(long)]
        universal: bool,
    },
    /// Inspect local memory placement and domains.
    Scope {
        #[command(subcommand)]
        command: ScopeCommand,
    },
    /// Print database and placement status.
    Status {
        #[arg(long)]
        read_only: bool,
    },
    /// Query retained operation metadata.
    Activity {
        #[command(subcommand)]
        command: ActivityCommand,
    },
    /// Serve the local read-only web workbench.
    Web,
}

#[derive(Subcommand)]
pub(crate) enum ScopeCommand {
    /// Resolve selected targets without opening memory or changing Git configuration.
    Resolve,
    /// Inspect every placement using core database counts.
    List {
        #[arg(long, required = true)]
        all: bool,
    },
    /// Show the current repository and its attached domains.
    Show,
    /// Copy one memory between exact local placements.
    Copy {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        from: scope::PlacementId,
        #[arg(long)]
        to: scope::PlacementId,
        #[arg(long)]
        operation_id: Option<scope::OperationId>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Move one memory between exact local placements.
    Move {
        #[arg(long)]
        id: i64,
        #[arg(long)]
        from: scope::PlacementId,
        #[arg(long)]
        to: scope::PlacementId,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        operation_id: Option<scope::OperationId>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Manage the reusable domain registry and this repository's attachments.
    Domain {
        #[command(subcommand)]
        command: DomainCommand,
    },
}

#[derive(Subcommand)]
pub(crate) enum DomainCommand {
    /// Register a reusable domain ID.
    Create { domain: scope::DomainId },
    /// Attach a registered domain to the current repository.
    Attach {
        domain: scope::DomainId,
        /// Insert before an already attached domain.
        #[arg(long)]
        before: Option<scope::DomainId>,
    },
    /// Detach a domain from the current repository.
    Detach { domain: scope::DomainId },
    /// List current repository attachments, or every registered domain.
    List {
        /// List every registered domain instead of current repository attachments.
        #[arg(long)]
        all: bool,
    },
    /// Delete an unused domain from the registry.
    Delete { domain: scope::DomainId },
}

#[derive(Subcommand)]
pub(crate) enum ActivityCommand {
    List {
        #[arg(long)]
        writes: bool,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long)]
        repository: Option<scope::RepositoryId>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        operation: Option<scope::OperationId>,
    },
    Show {
        id: scope::OperationId,
    },
    Prepare,
}

fn main() -> Result<()> {
    let json = std::env::args_os().any(|argument| argument == "--json");
    let mut cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            if json && error.exit_code() != 0 {
                let mut receipt = memocap::receipt::Receipt::new("parse");
                receipt.fail(
                    "invalid_arguments",
                    memocap::credentials::mask(&error.to_string()),
                );
                println!("{}", serde_json::to_string(&receipt)?);
            }
            let rendered = memocap::credentials::mask(&error.render().to_string());
            if error.use_stderr() {
                eprint!("{rendered}");
            } else {
                print!("{rendered}");
            }
            std::process::exit(error.exit_code());
        }
    };
    let Some(command) = cli.command.take() else {
        Cli::command().print_help()?;
        return Ok(());
    };
    commands::run(command, &cli)
}
