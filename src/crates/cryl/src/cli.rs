//! CLI argument parsing for cryl

use clap::{ArgAction, Args, Parser, Subcommand};
use cryl::prelude::*;

/// cryl - Secret generation tool
///
/// A high-performance, sandboxed CLI tool for generating, encrypting, and
/// managing infrastructure secrets.
#[derive(Parser, Debug)]
#[command(name = "cryl")]
#[command(about = "Secret generation tool")]
#[command(version)]
pub struct Cli {
  #[command(subcommand)]
  pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
  /// Load specification from file path
  #[command(name = "path", visible_alias = "from-path")]
  Path {
    /// Path to specification file
    spec: String,
    #[command(flatten)]
    common: CommonArgs,
    #[command(flatten)]
    sandbox: SandboxArgs,
  },

  /// Load specification from stdin
  #[command(name = "stdin", visible_alias = "from-stdin")]
  Stdin {
    /// Format of the specification
    format: Format,
    #[command(flatten)]
    common: CommonArgs,
    #[command(flatten)]
    sandbox: SandboxArgs,
  },

  /// Print the JSON Schema of specifications to stdout
  Schema {
    /// Indent the schema
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pretty: bool,
  },

  /// Run one step in the current working directory, without the sandbox
  #[command(subcommand)]
  Step(Commanded),
}

#[derive(Args, Debug, Clone)]
pub struct CommonArgs {
  /// Skip the steps that send anything out of the working directory
  #[arg(long)]
  pub dry_run: bool,

  /// Allow the script step
  #[arg(long)]
  pub allow_script: bool,

  /// Maximum allowed steps
  #[arg(long, default_value = "1024")]
  pub max_steps: usize,

  /// Maximum allowed specification size in bytes
  #[arg(long, default_value = "1048576")]
  pub max_specification_size: usize,

  /// Turn on logging from modules
  #[arg(long)]
  pub verbose: bool,

  /// Turn on logging from tools (implies verbose)
  #[arg(long)]
  pub very_verbose: bool,

  /// Stay in current working directory (non-sandboxed only)
  #[arg(long)]
  pub stay: bool,

  /// Don't remove working directory contents (non-sandboxed only)
  #[arg(long)]
  pub keep: bool,

  /// Run envsubst on the specification before running (only in `${foo}` format)
  #[arg(long)]
  pub envsubst: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SandboxArgs {
  /// Don't use sandbox while running
  #[arg(long)]
  pub nosandbox: bool,

  /// Additional read-only bind mounts for bubblewrap
  /// Format: `<target and source>,<target>:<source>,...`
  #[arg(long, value_delimiter = ',')]
  pub ro_binds: Vec<BindMount>,

  /// Additional bind mounts for bubblewrap
  /// Format: `<target and source>,<target>:<source>,...`
  #[arg(long, value_delimiter = ',')]
  pub binds: Vec<BindMount>,

  /// Additional tool binaries for bubblewrap PATH
  #[arg(long, value_delimiter = ',')]
  pub tools: Vec<String>,

  /// Environment variables to pass through
  #[arg(long, value_delimiter = ',')]
  pub env: Vec<String>,

  /// Allow network while running
  #[arg(long)]
  pub allow_net: bool,
}

#[derive(Clone, Debug)]
pub struct BindMount {
  pub source: String,
  pub target: Option<String>,
}

impl std::str::FromStr for BindMount {
  type Err = &'static str;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    let parts = s.split(':').collect::<Vec<_>>();
    match parts.len() {
      1 => Ok(BindMount {
        source: String::from(parts[0]),
        target: None,
      }),
      2 => Ok(BindMount {
        source: String::from(parts[0]),
        target: Some(String::from(parts[1])),
      }),
      _ => Err("Invalid bind mount format. Use 'path' or 'source:target'"),
    }
  }
}
