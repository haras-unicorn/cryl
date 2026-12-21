//! The `pin` step: generate a random numeric PIN

use std::path::PathBuf;

use crate::common::Access;
use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Characters, CrylError, CrylResult};
use crate::steps::Secret;

/// Generate a random numeric PIN
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "PinArguments")]
pub struct Arguments {
  /// Path of the PIN
  pub name: PathBuf,
  /// Number of characters, which are all digits
  #[serde(default = "default_characters")]
  #[arg(long, default_value_t = default_characters())]
  pub characters: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Pin {
  arguments: Arguments,
}

impl Secret for Pin {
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
        "A PIN needs at least one digit".to_string(),
      ));
    }
    let pin = context.random(Characters::Digits, *characters as usize)?;
    context.write(name, pin.as_bytes(), Access::Private, renewal)
  }
}

fn default_characters() -> u32 {
  8
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn pin(name: &Path, characters: u32, renewal: Renewal) -> CrylResult<()> {
    Pin::new(Arguments {
      name: name.to_path_buf(),
      characters,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn is_digits(content: &str) -> bool {
    content.chars().all(|c| c.is_ascii_digit())
  }

  #[test]
  fn test_pin_default_characters() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "pin" }"#)?;
    assert_eq!(arguments.characters, 8);
    Ok(())
  }

  #[test]
  fn test_pin_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    for characters in [4, 6, 10, 20] {
      let path = temp.path().join("subdir").join(format!("pin_{characters}"));
      pin(&path, characters, Renewal::Keep)?;

      let content = fs::read_to_string(&path)?;
      assert_eq!(content.len(), characters as usize);
      assert!(is_digits(&content));
      assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    }
    Ok(())
  }

  #[test]
  fn test_pin_zero_characters() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(pin(&temp.path().join("test_pin"), 0, Renewal::Keep).is_err());
    Ok(())
  }

  #[test]
  fn test_pin_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_pin");
    fs::write(&path, "existing")?;

    pin(&path, 8, Renewal::Keep)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    pin(&path, 8, Renewal::Replace)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 8);
    assert!(is_digits(&content));
    Ok(())
  }
}
