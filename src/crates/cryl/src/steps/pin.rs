//! The `pin` step: generate a random numeric PIN

use std::path::PathBuf;

use crate::common::Access;
use crate::common::{Characters, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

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
  /// Number of digits
  #[serde(default = "default_length")]
  #[arg(long, default_value_t = default_length())]
  pub length: u32,
  /// Overwrite the PIN if it exists
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Pin {
  arguments: Arguments,
}

impl Step for Pin {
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
        "A PIN needs at least one digit".to_string(),
      ));
    }
    let pin = context.random(Characters::Digits, *length as usize)?;
    context.write(name, pin.as_bytes(), Access::Private, Renewal::from(*renew))
  }

  fn exports(&self) -> bool {
    false
  }
}

fn default_length() -> u32 {
  8
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::fs;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn pin(name: &Path, length: u32, renew: bool) -> CrylResult<()> {
    Pin::new(Arguments {
      name: name.to_path_buf(),
      length,
      renew,
    })
    .run(&DiskContext::default())
  }

  fn is_digits(content: &str) -> bool {
    content.chars().all(|c| c.is_ascii_digit())
  }

  #[test]
  fn test_pin_default_length() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "pin" }"#)?;
    assert_eq!(arguments.length, 8);
    Ok(())
  }

  #[test]
  fn test_pin_lengths() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    for length in [4, 6, 10, 20] {
      let path = temp.path().join("subdir").join(format!("pin_{length}"));
      pin(&path, length, false)?;

      let content = fs::read_to_string(&path)?;
      assert_eq!(content.len(), length as usize);
      assert!(is_digits(&content));
      assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    }
    Ok(())
  }

  #[test]
  fn test_pin_zero_length() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(pin(&temp.path().join("test_pin"), 0, false).is_err());
    Ok(())
  }

  #[test]
  fn test_pin_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_pin");
    fs::write(&path, "existing")?;

    pin(&path, 8, false)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    pin(&path, 8, true)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 8);
    assert!(is_digits(&content));
    Ok(())
  }
}
