//! The `key-combine` step: rebuild a key from Shamir shares with
//! `ssss-combine`

use std::path::PathBuf;

use crate::common::{Access, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::{Inputs, Secret};
use crate::tools;

/// Rebuild a key from the Shamir shares `key-split` made. The key ends with a
/// newline, see `key-split`.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "KeyCombineArguments")]
pub struct Arguments {
  /// Path of the rebuilt key, readable only by the owner
  pub key: PathBuf,
  /// Number of shares that rebuild the key, as given to `key-split`
  pub threshold: u32,
  /// Paths of the shares, at least `threshold` of them
  #[arg(required = true)]
  pub shares: Vec<PathBuf>,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct KeyCombine {
  arguments: Arguments,
}

impl Secret for KeyCombine {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.key.clone()
  }

  fn inputs(&self) -> Inputs {
    Inputs::Files(self.arguments.shares.clone())
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments {
      key,
      threshold,
      shares,
    } = &self.arguments;
    let given = shares.len();
    if *threshold == 0 || given < *threshold as usize {
      return Err(CrylError::Validation(format!(
        "The threshold ({threshold}) has to be at least 1 and at most the \
         number of shares given ({given})"
      )));
    }
    if context.existing(key, renewal)?.is_some() {
      return Ok(());
    }

    let mut input = String::new();
    for share in shares {
      input.push_str(String::from_utf8_lossy(&context.read(share)?).trim());
      input.push('\n');
    }
    let rebuilt = context
      .tool(tools::SSSS_COMBINE)
      .arg("-t")
      .arg(threshold.to_string())
      .arg("-q")
      .stdin(input)
      .run()?;
    context.write(key, &rebuilt, Access::Private, Renewal::Replace)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use crate::steps::key_split::{self, KeySplit};
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  const KEY: &str = "  my_super_secret_key_12345\n  \n";

  fn split(temp: &TempDir) -> anyhow::Result<()> {
    let key = temp.path().join("original");
    std::fs::write(&key, KEY)?;
    KeySplit::new(key_split::Arguments {
      key,
      prefix: temp
        .path()
        .join("subdir/share")
        .to_string_lossy()
        .to_string(),
      threshold: 2,
      shares: 3,
    })
    .make(&DiskContext::default(), Renewal::Keep)?;
    Ok(())
  }

  fn key_combine(
    temp: &TempDir,
    key: &Path,
    shares: &[u32],
    renewal: Renewal,
  ) -> CrylResult<()> {
    KeyCombine::new(Arguments {
      key: key.to_path_buf(),
      threshold: 2,
      shares: shares
        .iter()
        .map(|index| temp.path().join(format!("subdir/share-{index}")))
        .collect(),
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_key_combine_any_threshold_shares() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;

    for (index, shares) in [[0, 1], [1, 2], [0, 2]].iter().enumerate() {
      let key = temp.path().join(format!("rebuilt/key-{index}"));
      key_combine(&temp, &key, shares, Renewal::Keep)?;

      assert_eq!(std::fs::read_to_string(&key)?, format!("{}\n", KEY.trim()));
      let mode = std::fs::metadata(&key)?.permissions().mode() & 0o777;
      assert_eq!(mode, 0o600);
    }
    Ok(())
  }

  #[test]
  fn test_key_combine_keeps_or_replaces() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;
    let key = temp.path().join("rebuilt");
    std::fs::write(&key, "existing")?;

    key_combine(&temp, &key, &[0, 1], Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&key)?, "existing");

    key_combine(&temp, &key, &[0, 1], Renewal::Replace)?;
    assert_eq!(std::fs::read_to_string(&key)?, format!("{}\n", KEY.trim()));
    Ok(())
  }

  #[test]
  fn test_key_combine_invalid() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;
    let key = temp.path().join("rebuilt");

    assert!(key_combine(&temp, &key, &[0], Renewal::Keep).is_err());
    assert!(key_combine(&temp, &key, &[], Renewal::Keep).is_err());
    assert!(key_combine(&temp, &key, &[0, 7], Renewal::Keep).is_err());
    assert!(!key.exists());
    Ok(())
  }
}
