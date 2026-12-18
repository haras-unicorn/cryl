//! The `working-directory` step: move into another directory for the steps
//! that follow

use std::path::PathBuf;

use crate::common::Context;
use crate::common::CrylResult;
use crate::steps::Step;

/// Make a directory, with its parents, and make it the working directory of
/// the steps that follow. A relative path is relative to the current working
/// directory.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "WorkingDirectoryArguments")]
pub struct Arguments {
  /// The new working directory
  pub path: PathBuf,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct WorkingDirectory {
  arguments: Arguments,
}

impl Step for WorkingDirectory {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    context.enter(&self.arguments.path)
  }

  fn exports(&self) -> bool {
    false
  }

  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    self.run(context)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::Renewal;
  use crate::common::TempCurrentDir;
  use crate::steps::Secret;
  use crate::steps::text::{self, Text};
  use serial_test::serial;
  use std::path::Path;
  use tempfile::TempDir;

  fn working_directory(path: &Path) -> CrylResult<()> {
    WorkingDirectory::new(Arguments {
      path: path.to_path_buf(),
    })
    .run(&DiskContext::default())
  }

  #[test]
  #[serial(working_directory)]
  fn test_working_directory_creates_dir() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let temp = TempDir::new()?;
    let new_dir = temp.path().join("new_workdir");

    working_directory(&new_dir)?;

    assert!(new_dir.is_dir());
    assert_eq!(std::env::current_dir()?, new_dir);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_working_directory_moves_later_steps() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let temp = TempDir::new()?;
    let new_dir = temp.path().join("new_workdir");

    working_directory(&new_dir)?;
    Text::new(text::Arguments {
      name: PathBuf::from("text"),
      text: "my text".to_string(),
    })
    .make(&DiskContext::default(), Renewal::Keep)?;

    assert_eq!(std::fs::read_to_string(new_dir.join("text"))?, "my text");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_working_directory_nested() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let temp = TempDir::new()?;
    let nested_dir = temp.path().join("a").join("b").join("c");

    working_directory(&nested_dir)?;

    assert!(nested_dir.is_dir());
    assert_eq!(std::env::current_dir()?, nested_dir);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_working_directory_already_exists() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let temp = TempDir::new()?;
    let existing_dir = temp.path().join("existing");
    std::fs::create_dir(&existing_dir)?;

    working_directory(&existing_dir)?;

    assert_eq!(std::env::current_dir()?, existing_dir);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_working_directory_relative_and_back() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let start = std::env::current_dir()?;

    working_directory(Path::new("sub"))?;
    assert_eq!(std::env::current_dir()?, start.join("sub"));

    working_directory(Path::new(".."))?;
    assert_eq!(std::env::current_dir()?, start);
    assert!(temp.path().join("sub").is_dir());
    Ok(())
  }
}
