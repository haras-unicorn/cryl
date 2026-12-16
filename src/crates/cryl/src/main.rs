//! The `cryl` command line: reads specifications and runs their steps with
//! the library, in the sandbox unless told otherwise

#![deny(unsafe_code)]
#![deny(
  clippy::unwrap_used,
  clippy::expect_used,
  clippy::panic,
  clippy::unreachable
)]
#![deny(clippy::arithmetic_side_effects)]
#![deny(clippy::todo)]
#![deny(clippy::allow_attributes_without_reason)]

mod cli;
mod logging;
mod run;
mod sandbox;
mod settings;

use std::path::Path;

use clap::{CommandFactory, FromArgMatches};
use cryl::CrylResult;

use crate::cli::{Cli, Commands};
use crate::settings::{Given, Settings};

fn main() -> CrylResult<()> {
  let matches = Cli::command().get_matches();
  let command = Cli::from_arg_matches(&matches)
    .unwrap_or_else(|error| error.exit())
    .command;
  let given = |settings: &Settings| match matches.subcommand() {
    Some((_, matches)) => Given::new(settings, matches),
    None => Ok(Given::default()),
  };
  match command {
    Commands::Schema { pretty } => run::print_schema(pretty),
    Commands::Path { spec, settings } => {
      run::run_from_path(Path::new(&spec), &given(&settings)?)
    }
    Commands::Stdin { format, settings } => {
      run::run_from_stdin(format, &given(&settings)?)
    }
    Commands::Leak {
      state,
      secret,
      format,
    } => run::leak(&state, format, &secret),
    Commands::Step(step) => run::run_commanded(step),
  }
}
