//! The `key-split` step: split a key into Shamir shares with `ssss-split`

use std::path::PathBuf;

use crate::common::{Access, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::{Inputs, Secret};
use crate::tools;

/// Split a key into Shamir shares, saved as `<prefix>-0`, `<prefix>-1` and so
/// on. Any `threshold` of them rebuild the key with `key-combine`.
///
/// The key is trimmed before it is split, because `ssss` trims only its end,
/// and `key-combine` ends the key with a newline, so SSH keys keep working.
/// Shares of different splits do not combine, so the shares are kept only
/// when all of them exist, and some missing is an error. The state keeps track
/// of the first share, as `<prefix>-0`, and the shares are made from the key.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "KeySplitArguments")]
pub struct Arguments {
  /// Path of the key to split
  pub key: PathBuf,
  /// Path prefix of the shares
  pub prefix: String,
  /// Number of shares that rebuild the key
  pub threshold: u32,
  /// Number of shares
  pub shares: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct KeySplit {
  arguments: Arguments,
}

impl Secret for KeySplit {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    share_path(&self.arguments.prefix, 0)
  }

  fn inputs(&self) -> Inputs {
    Inputs::Files(vec![self.arguments.key.clone()])
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments {
      key,
      prefix,
      threshold,
      shares,
    } = &self.arguments;
    if *threshold == 0 || *threshold > *shares {
      return Err(CrylError::Validation(format!(
        "The threshold ({threshold}) has to be between 1 and the number of \
         shares ({shares})"
      )));
    }

    let paths = (0..*shares)
      .map(|index| share_path(prefix, index))
      .collect::<Vec<_>>();
    let mut kept = 0usize;
    for path in &paths {
      if context.existing(path, renewal)?.is_some() {
        kept = kept.saturating_add(1);
      }
    }
    if kept == paths.len() {
      return Ok(());
    }
    if kept > 0 {
      return Err(CrylError::Validation(format!(
        "Only some shares of {prefix} exist, and shares of different splits \
         do not combine. Remove them all or mark `{prefix}-0` as leaked to \
         split again."
      )));
    }

    let content = context.read(key)?;
    let output = context
      .tool(tools::SSSS_SPLIT)
      .arg("-t")
      .arg(threshold.to_string())
      .arg("-n")
      .arg(shares.to_string())
      .arg("-q")
      .stdin(String::from_utf8_lossy(&content).trim())
      .run()?;
    let output = String::from_utf8_lossy(&output);
    let split = output
      .lines()
      .map(str::trim)
      .filter(|line| !line.is_empty())
      .collect::<Vec<_>>();
    if split.len() != paths.len() {
      return Err(CrylError::Validation(format!(
        "ssss-split made {} shares instead of {shares}",
        split.len()
      )));
    }

    for (path, share) in paths.iter().zip(split) {
      context.write(
        path,
        share.as_bytes(),
        Access::Private,
        Renewal::Replace,
      )?;
    }
    Ok(())
  }
}

fn share_path(prefix: &str, index: u32) -> PathBuf {
  PathBuf::from(format!("{prefix}-{index}"))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn key_split(
    key: &Path,
    prefix: &Path,
    threshold: u32,
    shares: u32,
    renewal: Renewal,
  ) -> CrylResult<()> {
    KeySplit::new(Arguments {
      key: key.to_path_buf(),
      prefix: prefix.to_string_lossy().to_string(),
      threshold,
      shares,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn share(temp: &TempDir, index: u32) -> PathBuf {
    temp.path().join("subdir").join(format!("share-{index}"))
  }

  #[test]
  fn test_key_split() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    std::fs::write(&key, "my_secret_key_12345")?;

    key_split(&key, &temp.path().join("subdir/share"), 2, 3, Renewal::Keep)?;

    for index in 0..3 {
      let path = share(&temp, index);
      assert!(!std::fs::read_to_string(&path)?.is_empty());
      let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
      assert_eq!(mode, 0o600);
    }
    assert!(!share(&temp, 3).exists());
    Ok(())
  }

  #[test]
  fn test_key_split_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("subdir/share");
    std::fs::write(&key, "my_secret_key_12345")?;
    key_split(&key, &prefix, 2, 3, Renewal::Keep)?;
    let before = std::fs::read_to_string(share(&temp, 0))?;

    key_split(&key, &prefix, 2, 3, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(share(&temp, 0))?, before);

    key_split(&key, &prefix, 2, 3, Renewal::Replace)?;
    assert_ne!(std::fs::read_to_string(share(&temp, 0))?, before);
    Ok(())
  }

  #[test]
  fn test_key_split_refuses_some_shares() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("subdir/share");
    std::fs::write(&key, "my_secret_key_12345")?;
    key_split(&key, &prefix, 2, 3, Renewal::Keep)?;
    std::fs::remove_file(share(&temp, 1))?;

    let result = key_split(&key, &prefix, 2, 3, Renewal::Keep);
    assert!(matches!(result, Err(CrylError::Validation(_))));
    Ok(())
  }

  #[test]
  fn test_key_split_threshold() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("share");
    std::fs::write(&key, "my_secret_key_12345")?;

    assert!(key_split(&key, &prefix, 0, 3, Renewal::Keep).is_err());
    assert!(key_split(&key, &prefix, 4, 3, Renewal::Keep).is_err());
    assert!(key_split(&key, &prefix, 1, 0, Renewal::Keep).is_err());
    key_split(&key, &prefix, 3, 3, Renewal::Keep)?;
    Ok(())
  }
}
