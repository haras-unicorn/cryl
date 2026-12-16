//! The `ceph-key` step: generate a CephFS key with `ceph-authtool`

use std::path::PathBuf;

use crate::common::Access;
use crate::common::Context;
use crate::common::CrylResult;
use crate::common::Renewal;
use crate::common::warn_unapproved;
use crate::steps::Secret;
use crate::tools;

/// Type of a CephFS key. Ceph makes `aes256k` keys by default, and the kernel
/// client refuses them before Linux 7.0.
#[derive(
  Debug,
  Clone,
  Copy,
  Default,
  PartialEq,
  Eq,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::ValueEnum,
)]
pub enum CephKeyType {
  /// A 256 bit AES key, which CNSA 1.0 approves
  #[default]
  #[serde(rename = "aes256k")]
  #[value(name = "aes256k")]
  Aes256k,
  /// A 128 bit AES key, which the NSA does not approve, but every Ceph client
  /// knows
  #[serde(rename = "aes")]
  #[value(name = "aes")]
  Aes,
}

impl CephKeyType {
  /// What `ceph-authtool` calls the type in `--key-type`
  fn authtool_name(&self) -> &'static str {
    match self {
      CephKeyType::Aes256k => "aes256k",
      CephKeyType::Aes => "aes",
    }
  }
}

/// Generate a CephFS key
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "CephKeyArguments")]
pub struct Arguments {
  /// Path of the key
  pub name: PathBuf,
  /// Type of the key
  #[serde(default)]
  #[arg(long, value_enum, default_value_t)]
  pub key_type: CephKeyType,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct CephKey {
  arguments: Arguments,
}

impl Secret for CephKey {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    if arguments.key_type == CephKeyType::Aes {
      warn_unapproved(
        "ceph-key",
        "aes",
        "Use aes256k, and aes only for kernels before Linux 7.0",
      );
    }
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.name.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments { name, key_type } = &self.arguments;
    if context.existing(name, renewal)?.is_some() {
      return Ok(());
    }
    let key = context
      .tool(tools::CEPH_AUTHTOOL)
      .arg("--gen-print-key")
      .arg("--key-type")
      .arg(key_type.authtool_name())
      .run()?;
    context.write(name, &key, Access::Private, Renewal::Replace)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  /// Characters of a base64 key of 12 bytes of header and 16 of key
  const AES_KEY_LENGTH: usize = 40;
  /// Characters of a base64 key of 12 bytes of header and 32 of key
  const AES256K_KEY_LENGTH: usize = 60;

  fn ceph_key(name: &Path, renewal: Renewal) -> CrylResult<()> {
    ceph_key_with(name, CephKeyType::default(), renewal)
  }

  fn ceph_key_with(
    name: &Path,
    key_type: CephKeyType,
    renewal: Renewal,
  ) -> CrylResult<()> {
    CephKey::new(Arguments {
      name: name.to_path_buf(),
      key_type,
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_ceph_key() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("ceph_key");

    ceph_key(&path, Renewal::Keep)?;

    assert_eq!(
      std::fs::read_to_string(&path)?.trim().len(),
      AES256K_KEY_LENGTH
    );
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  fn test_ceph_key_aes() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("ceph_key");

    ceph_key_with(&path, CephKeyType::Aes, Renewal::Keep)?;

    assert_eq!(std::fs::read_to_string(&path)?.trim().len(), AES_KEY_LENGTH);
    Ok(())
  }

  #[test]
  fn test_ceph_key_aes256k() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("ceph_key");

    ceph_key_with(&path, CephKeyType::Aes256k, Renewal::Keep)?;

    assert_eq!(
      std::fs::read_to_string(&path)?.trim().len(),
      AES256K_KEY_LENGTH
    );
    Ok(())
  }

  #[test]
  fn test_ceph_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("ceph_key");
    std::fs::write(&path, "original_key")?;

    ceph_key(&path, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&path)?, "original_key");

    ceph_key(&path, Renewal::Replace)?;
    assert_ne!(std::fs::read_to_string(&path)?, "original_key");
    Ok(())
  }
}
