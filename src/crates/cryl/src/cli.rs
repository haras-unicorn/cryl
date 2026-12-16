//! CLI argument parsing for cryl

use std::path::PathBuf;

use clap::{ArgAction, Parser, Subcommand};
use cryl::prelude::*;

use crate::settings::Settings;

/// cryl - Secret generation tool
///
/// A high-performance, sandboxed CLI tool for generating, encrypting, and
/// managing infrastructure secrets.
///
/// Every setting that is a flag here can also be set in the environment as
/// `CRYL__` and its name upper cased, for example `CRYL__MAX_STEPS`, with commas
/// between the items of a list. The command line wins over the environment,
/// and `--name=false` turns an on/off setting off.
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
    settings: Settings,
  },

  /// Load specification from stdin
  #[command(name = "stdin", visible_alias = "from-stdin")]
  Stdin {
    /// Format of the specification
    format: Format,
    #[command(flatten)]
    settings: Settings,
  },

  /// Print the JSON Schema of specifications to stdout
  Schema {
    /// Indent the schema
    #[arg(long, default_value_t = true, action = ArgAction::Set)]
    pretty: bool,
  },

  /// Mark a secret as leaked in a state file, so the next run that makes it
  /// replaces it, and what is made from it is made again
  Leak {
    /// Path of the state file
    state: PathBuf,
    /// Path of the secret, as the state file has it: relative to the state
    /// file
    secret: String,
    /// Format of the state file. Without it, the extension decides.
    #[arg(long)]
    format: Option<Format>,
  },

  /// Run one step in the current working directory, without the sandbox
  #[command(subcommand)]
  Step(Commanded),
}
