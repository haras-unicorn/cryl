//! The `id` step: generate a random alphanumeric id

use std::path::PathBuf;

use crate::common::Access;
use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Characters, CrylError, CrylResult};
use crate::steps::Secret;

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
  #[serde(default = "default_characters")]
  #[arg(long, default_value_t = default_characters())]
  pub characters: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Id {
  arguments: Arguments,
}

impl Secret for Id {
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
        "An id needs at least one character".to_string(),
      ));
    }
    let id = context.random(Characters::Alphanumeric, *characters as usize)?;
    context.write(name, id.as_bytes(), Access::Private, renewal)
  }
}

fn default_characters() -> u32 {
  16
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn id(name: &Path, characters: u32, renewal: Renewal) -> CrylResult<()> {
    Id::new(Arguments {
      name: name.to_path_buf(),
      characters,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn is_alphanumeric(content: &str) -> bool {
    content.chars().all(|c| c.is_ascii_alphanumeric())
  }

  #[test]
  fn test_id_default_characters() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "id" }"#)?;
    assert_eq!(arguments.characters, 16);
    Ok(())
  }

  #[test]
  fn test_id_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_id");

    id(&path, 24, Renewal::Keep)?;

    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 24);
    assert!(is_alphanumeric(&content));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_id_zero_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(id(&temp.path().join("test_id"), 0, Renewal::Keep).is_err());
    Ok(())
  }

  #[test]
  fn test_id_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_id");
    fs::write(&path, "existing")?;

    id(&path, 16, Renewal::Keep)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    id(&path, 16, Renewal::Replace)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 16);
    assert!(is_alphanumeric(&content));
    Ok(())
  }
}
