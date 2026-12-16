//! The `key` step: generate a random alphanumeric key

use std::path::PathBuf;

use crate::common::Access;
use crate::common::{Characters, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Generate a random alphanumeric key
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "KeyArguments")]
pub struct Arguments {
  /// Path of the key
  pub name: PathBuf,
  /// Number of characters
  #[serde(default = "default_length")]
  #[arg(long, default_value_t = default_length())]
  pub length: u32,
  /// Overwrite the key if it exists
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Key {
  arguments: Arguments,
}

impl Step for Key {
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
        "A key needs at least one character".to_string(),
      ));
    }
    let key = context.random(Characters::Alphanumeric, *length as usize)?;
    context.write(name, key.as_bytes(), Access::Private, Renewal::from(*renew))
  }

  fn exports(&self) -> bool {
    false
  }
}

fn default_length() -> u32 {
  32
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn key(name: &Path, length: u32, renew: bool) -> CrylResult<()> {
    Key::new(Arguments {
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
  fn test_key_default_length() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "key" }"#)?;
    assert_eq!(arguments.length, 32);
    Ok(())
  }

  #[test]
  fn test_key_length() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_key");

    key(&path, 48, false)?;

    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 48);
    assert!(is_alphanumeric(&content));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_key_zero_length() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(key(&temp.path().join("test_key"), 0, false).is_err());
    Ok(())
  }

  #[test]
  fn test_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_key");
    fs::write(&path, "existing")?;

    key(&path, 32, false)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    key(&path, 32, true)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 32);
    assert!(is_alphanumeric(&content));
    Ok(())
  }
}
