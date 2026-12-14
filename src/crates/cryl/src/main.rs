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

use clap::Parser;
use cryl::CrylResult;

use crate::cli::{Cli, Commands};

fn main() -> CrylResult<()> {
  match Cli::parse().command {
    Commands::Schema { pretty } => run::print_schema(pretty),
    Commands::Path { spec, flags } => {
      run::run_from_path(Path::new(&spec), &flags)
    }
    Commands::Stdin { format, flags } => run::run_from_stdin(format, &flags),
    Commands::Step(step) => run::run_commanded(step),
  }
}
