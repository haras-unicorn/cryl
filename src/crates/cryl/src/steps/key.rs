//! The `key` step: generate a random alphanumeric key

use std::path::PathBuf;

use crate::common::Access;
use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Characters, CrylError, CrylResult};
use crate::steps::Secret;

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
  #[serde(default = "default_characters")]
  #[arg(long, default_value_t = default_characters())]
  pub characters: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Key {
  arguments: Arguments,
}

impl Secret for Key {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.name.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments { name, characters } = &self.arguments;
    if *characters == 0 {
      return Err(CrylError::Validation(
        "A key needs at least one character".to_string(),
      ));
    }
    let key = context.random(Characters::Alphanumeric, *characters as usize)?;
    context.write(name, key.as_bytes(), Access::Private, renewal)
  }
}

fn default_characters() -> u32 {
  32
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn key(name: &Path, characters: u32, renewal: Renewal) -> CrylResult<()> {
    Key::new(Arguments {
      name: name.to_path_buf(),
      characters,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn is_alphanumeric(content: &str) -> bool {
    content.chars().all(|c| c.is_ascii_alphanumeric())
  }

  #[test]
  fn test_key_default_characters() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "key" }"#)?;
    assert_eq!(arguments.characters, 32);
    Ok(())
  }

  #[test]
  fn test_key_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_key");

    key(&path, 48, Renewal::Keep)?;

    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 48);
    assert!(is_alphanumeric(&content));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_key_zero_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(key(&temp.path().join("test_key"), 0, Renewal::Keep).is_err());
    Ok(())
  }

  #[test]
  fn test_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_key");
    fs::write(&path, "existing")?;

    key(&path, 32, Renewal::Keep)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    key(&path, 32, Renewal::Replace)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 32);
    assert!(is_alphanumeric(&content));
    Ok(())
  }
}
