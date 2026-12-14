//! Steps a specification runs, in the order it lists them, and that the
//! `step` command runs one at a time

mod context;

pub mod age_key;
pub mod import_copy;
pub mod text;

pub use context::*;

use crate::common::{CrylError, CrylResult};

/// One kind of step: how its arguments are read, and what it does with them
pub trait Step: Sized {
  /// Arguments as written in a specification
  type Schema: serde::Serialize
    + serde::de::DeserializeOwned
    + schemars::JsonSchema;

  /// Arguments as given on the command line
  type Command: clap::Args;

  /// Arguments the step runs with. A step whose three kinds of arguments are
  /// the same uses one struct for all of them.
  type Arguments: From<Self::Schema>
    + TryFrom<Self::Command, Error: Into<CrylError>>;

  /// Make the step from its arguments
  fn new(arguments: Self::Arguments) -> Self;

  /// Run the step in the current working directory
  fn run(&self, context: &Context) -> CrylResult<()>;

  /// Whether the step sends anything out of the working directory. A dry run
  /// skips the steps that do.
  fn exports(&self) -> bool;
}

/// Run a step from the arguments a specification gave it, unless it exports
/// and this is a dry run
pub fn run_specified<S: Step>(
  schema: S::Schema,
  context: &Context,
  dry_run: bool,
) -> CrylResult<()> {
  run_step(S::new(schema.into()), context, dry_run)
}

/// Run a step from the arguments the command line gave it
pub fn run_commanded<S: Step>(
  command: S::Command,
  context: &Context,
) -> CrylResult<()> {
  let arguments = S::Arguments::try_from(command).map_err(Into::into)?;
  run_step(S::new(arguments), context, false)
}

fn run_step<S: Step>(
  step: S,
  context: &Context,
  dry_run: bool,
) -> CrylResult<()> {
  if dry_run && step.exports() {
    return Ok(());
  }
  step.run(context)
}
