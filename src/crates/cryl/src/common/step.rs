//! What every step is: how its arguments are read, and what it does with them

use crate::common::Context;
use crate::common::{CrylError, CrylResult};

/// One kind of step: how its arguments are read, and what it does with them.
/// A step that makes a secret is a [`Secret`](crate::common::Secret) instead,
/// and runs as a [`Tracked`](crate::common::Tracked) one.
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
  fn run<C: Context>(&self, context: &C) -> CrylResult<()>;

  /// Whether the step sends anything out of the working directory. A dry run
  /// skips the steps that do.
  fn exports(&self) -> bool;

  /// Run after all the steps of a run ran, in the same order and from the
  /// same working directory they started in, so a step that is made from the
  /// state file can have it as it ends. A step that is not does nothing.
  fn settle<C: Context>(&self, _context: &C) -> CrylResult<()> {
    Ok(())
  }
}
