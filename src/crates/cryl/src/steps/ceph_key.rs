//! The `ceph-key` step: generate a CephFS key with `ceph-authtool`

use std::path::PathBuf;

use crate::common::Access;
use crate::common::CrylResult;
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;
use crate::tools;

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
  /// Overwrite the key if it exists
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct CephKey {
  arguments: Arguments,
}

impl Step for CephKey {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments { name, renew } = &self.arguments;
    if context.existing(name, Renewal::from(*renew))?.is_some() {
      return Ok(());
    }
    let key = context
      .tool(tools::CEPH_AUTHTOOL)
      .arg("--gen-print-key")
      .run()?;
    context.write(name, &key, Access::Private, Renewal::Replace)
  }

  fn exports(&self) -> bool {
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn ceph_key(name: &Path, renew: bool) -> CrylResult<()> {
    CephKey::new(Arguments {
      name: name.to_path_buf(),
      renew,
    })
    .run(&DiskContext::default())
  }

  #[test]
  fn test_ceph_key() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("ceph_key");

    ceph_key(&path, false)?;

    assert!(!std::fs::read_to_string(&path)?.trim().is_empty());
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  fn test_ceph_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("ceph_key");
    std::fs::write(&path, "original_key")?;

    ceph_key(&path, false)?;
    assert_eq!(std::fs::read_to_string(&path)?, "original_key");

    ceph_key(&path, true)?;
    assert_ne!(std::fs::read_to_string(&path)?, "original_key");
    Ok(())
  }
}
