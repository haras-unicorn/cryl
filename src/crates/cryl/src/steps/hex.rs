//! The `hex` step: generate random bytes written as hexadecimal

use std::path::PathBuf;

use crate::common::Access;
use crate::common::Context;
use crate::common::Renewal;
use crate::common::{CrylError, CrylResult};
use crate::steps::Secret;
use crate::tools;

/// Generate random bytes and write them as lower case hexadecimal, two
/// characters for each byte, made with `openssl rand -hex`
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "HexArguments")]
pub struct Arguments {
  /// Path of the hexadecimal string
  pub name: PathBuf,
  /// Number of random bytes, which are twice as many characters
  #[serde(default = "default_bytes")]
  #[arg(long, default_value_t = default_bytes())]
  pub bytes: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Hex {
  arguments: Arguments,
}

impl Secret for Hex {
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
    let Arguments { name, bytes } = &self.arguments;
    if *bytes == 0 {
      return Err(CrylError::Validation(
        "A hex string needs at least one byte".to_string(),
      ));
    }
    let output = context
      .tool(tools::OPENSSL)
      .arg("rand")
      .arg("-hex")
      .arg(bytes.to_string())
      .run()?;
    let hex = String::from_utf8_lossy(&output);
    context.write(name, hex.trim().as_bytes(), Access::Private, renewal)
  }
}

fn default_bytes() -> u32 {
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

  fn hex(name: &Path, bytes: u32, renewal: Renewal) -> CrylResult<()> {
    Hex::new(Arguments {
      name: name.to_path_buf(),
      bytes,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn is_lower_hex(content: &str) -> bool {
    content
      .chars()
      .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
  }

  #[test]
  fn test_hex_default_bytes() -> anyhow::Result<()> {
    let arguments: Arguments = serde_json::from_str(r#"{ "name": "hex" }"#)?;
    assert_eq!(arguments.bytes, 32);
    Ok(())
  }

  #[test]
  fn test_hex_bytes() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_hex");

    hex(&path, 16, Renewal::Keep)?;

    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 32);
    assert!(is_lower_hex(&content));
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_hex_zero_bytes() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    assert!(hex(&temp.path().join("test_hex"), 0, Renewal::Keep).is_err());
    Ok(())
  }

  #[test]
  fn test_hex_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_hex");
    fs::write(&path, "existing")?;

    hex(&path, 32, Renewal::Keep)?;
    assert_eq!(fs::read_to_string(&path)?, "existing");

    hex(&path, 32, Renewal::Replace)?;
    let content = fs::read_to_string(&path)?;
    assert_eq!(content.len(), 64);
    assert!(is_lower_hex(&content));
    Ok(())
  }
}
