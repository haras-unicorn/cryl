//! The `id` step: generate a random alphanumeric id

use std::path::PathBuf;

use crate::common::Access;
use crate::common::{Characters, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Generate a random alphanumeric id
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "IdArguments")]
pub struct Arguments {
  /// Path of the id
  pub name: PathBuf,
  /// Number of characters
  #[serde(default = "default_length")]
  #[arg(long, default_value_t = default_length())]
  pub length: u32,
  /// Overwrite the id if it exists
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Id {
  arguments: Arguments,
}

impl Step for Id {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      name,
      length,
      renew,
    } = &self.arguments;
    if *length == 0 {
      return Err(CrylError::Validation(
        "An id needs at least one character".to_string(),
      ));
    }
    let id = context.random(Characters::Alphanumeric, *length as usize)?;
    context.write(name, id.as_bytes(), Access::Private, Renewal::from(*renew))
  }

  fn exports(&self) -> bool {
    false
  }
}

fn default_length() -> u32 {
  16
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn id(name: &Path, length: u32, renew: bool) -> CrylResult<()> {
    Id::new(Arguments {
      name: name.to_path_buf(),
      length,
      renew,
    })
    .run(&DiskContext::default())
  }

  fn is_alphanumeric(content: &str) -> bool {
    content.chars().all(|c| c.is_ascii_alphanumeric())
  }

  #[test]
  fn test_id_default_length() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "id" }"#)?;
    assert_eq!(arguments.length, 16);
    Ok(())
  }

  #[test]
  fn test_id_length() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_id");

    id(&path, 24, false)?;

    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 24);
    assert!(is_alphanumeric(&content));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_id_zero_length() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(id(&temp.path().join("test_id"), 0, false).is_err());
    Ok(())
  }

  #[test]
  fn test_id_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_id");
    fs::write(&path, "existing")?;

    id(&path, 16, false)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    id(&path, 16, true)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 16);
    assert!(is_alphanumeric(&content));
    Ok(())
  }
}
