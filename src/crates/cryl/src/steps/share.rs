//! The `share` step: split a key into Shamir shares with `ssss-split`, or
//! rebuild it from them with `ssss-combine`

use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::TrackedArguments;
use crate::common::{
  Access, CrylError, CrylResult, Direction, Lifetime, StateFile,
};
use crate::steps::{Secret, Step, Tracked};
use crate::tools;

/// Move a key to and from Shamir shares, in the `direction` it says.
///
/// On `export`, the key is split into shares, saved as `<prefix>-0`,
/// `<prefix>-1` and so on, and any `threshold` of them rebuild the key. The key
/// is trimmed before it is split, because `ssss` trims only its end. Shares of
/// different splits do not combine, so the shares are kept only when all of
/// them exist, and some missing is an error. The state keeps track of the first
/// share, as `<prefix>-0`, and the shares are made from the key. It needs
/// `prefix` and `count`.
///
/// On `import`, the key is rebuilt from the shares in `shares`, at least
/// `threshold` of them, and it ends with a newline, so SSH keys keep working.
/// The state keeps track of the key, and it is made from the shares. It needs
/// `shares`.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ShareArguments")]
pub struct Arguments {
  /// Whether to rebuild a key from shares (`import`) or to split one into
  /// shares (`export`)
  pub direction: Direction,
  /// Path of the key to split on `export`, and of the rebuilt key, readable
  /// only by the owner, on `import`
  pub key: PathBuf,
  /// Number of shares that rebuild the key
  pub threshold: u32,
  /// Path prefix of the shares. Only for `export`, which needs it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub prefix: Option<String>,
  /// Number of shares. Only for `export`, which needs it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub count: Option<u32>,
  /// Paths of the shares, at least `threshold` of them. Only for `import`,
  /// which needs it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub shares: Option<Vec<PathBuf>>,
  /// The state file the secret is kept track of in, which is the `state` of
  /// the specification if it has one. One of the two is needed.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// How long the secret lasts before it is made again, like `30d` or
  /// `1 year 6 months`
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lifetime: Option<Lifetime>,
}

/// Move a key to and from Shamir shares
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Whether to rebuild a key from shares (`import`) or to split one into
  /// shares (`export`)
  pub direction: Direction,
  /// Path of the key to split on `export`, and of the rebuilt key on `import`
  pub key: PathBuf,
  /// Number of shares that rebuild the key
  #[arg(long)]
  pub threshold: u32,
  /// Path prefix of the shares. Only for `export`, which needs it.
  #[arg(long)]
  pub prefix: Option<String>,
  /// Number of shares. Only for `export`, which needs it.
  #[arg(long)]
  pub count: Option<u32>,
  /// Paths of the shares, separated by commas. Only for `import`, which needs
  /// it.
  #[arg(long, value_delimiter = ',')]
  pub shares: Option<Vec<PathBuf>>,
  /// Path of the state file the secret is kept track of in
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<crate::common::Format>,
  /// How long the secret lasts before it is made again, like `30d` or
  /// `1 year 6 months`
  #[arg(long)]
  pub lifetime: Option<Lifetime>,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    let arguments = Self {
      direction: command.direction,
      key: command.key,
      threshold: command.threshold,
      prefix: command.prefix,
      count: command.count,
      shares: command.shares,
      state: command
        .state
        .map(|path| StateFile::new(path, command.state_format)),
      lifetime: command.lifetime,
    };
    arguments.validate()?;
    Ok(arguments)
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Share {
  arguments: Arguments,
}

impl Share {
  fn tracked<S: Secret>(&self, step: S::Arguments) -> Tracked<S> {
    Tracked::<S>::new(TrackedArguments {
      step,
      state: self.arguments.state.clone(),
      lifetime: self.arguments.lifetime,
    })
  }
}

impl Step for Share {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction {
      Direction::Export => {
        self.tracked::<Split>(self.arguments.split()?).run(context)
      }
      Direction::Import => self
        .tracked::<Combine>(self.arguments.combine()?)
        .run(context),
    }
  }

  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction {
      Direction::Export => self
        .tracked::<Split>(self.arguments.split()?)
        .settle(context),
      Direction::Import => self
        .tracked::<Combine>(self.arguments.combine()?)
        .settle(context),
    }
  }

  fn exports(&self) -> bool {
    false
  }
}

impl Arguments {
  /// Whether the arguments fit the direction: no argument of the other
  /// direction, and the ones the direction needs
  fn validate(&self) -> CrylResult<()> {
    match self.direction {
      Direction::Export => self.split().map(|_| ()),
      Direction::Import => self.combine().map(|_| ()),
    }
  }

  fn split(&self) -> CrylResult<SplitArguments> {
    if self.shares.is_some() {
      return Err(CrylError::Validation(String::from(
        "Splitting a key takes no `shares` to rebuild it from, but a `prefix` \
         and a `count`",
      )));
    }
    let (Some(prefix), Some(count)) = (&self.prefix, self.count) else {
      return Err(CrylError::Validation(String::from(
        "Splitting a key needs a `prefix` for the shares and a `count` of them",
      )));
    };
    Ok(SplitArguments {
      key: self.key.clone(),
      prefix: prefix.clone(),
      threshold: self.threshold,
      count,
    })
  }

  fn combine(&self) -> CrylResult<CombineArguments> {
    if self.prefix.is_some() || self.count.is_some() {
      return Err(CrylError::Validation(String::from(
        "Rebuilding a key takes the paths of its `shares`, and no `prefix` or \
         `count`",
      )));
    }
    let Some(shares) = &self.shares else {
      return Err(CrylError::Validation(String::from(
        "Rebuilding a key needs the paths of its `shares`",
      )));
    };
    Ok(CombineArguments {
      key: self.key.clone(),
      threshold: self.threshold,
      shares: shares.clone(),
    })
  }
}

/// What the `export` direction of [`Share`] runs with
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ShareSplitArguments")]
pub struct SplitArguments {
  /// Path of the key to split
  pub key: PathBuf,
  /// Path prefix of the shares
  pub prefix: String,
  /// Number of shares that rebuild the key
  pub threshold: u32,
  /// Number of shares
  pub count: u32,
}

/// The `export` direction of [`Share`]
#[derive(Debug)]
pub struct Split {
  arguments: SplitArguments,
}

impl TryFrom<Command> for SplitArguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Arguments::try_from(command)?.split()
  }
}

impl Secret for Split {
  type Schema = SplitArguments;
  type Command = Command;
  type Arguments = SplitArguments;

  fn new(arguments: SplitArguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    share_path(&self.arguments.prefix, 0)
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let SplitArguments {
      key,
      prefix,
      threshold,
      count,
    } = &self.arguments;
    if *threshold == 0 || *threshold > *count {
      return Err(CrylError::Validation(format!(
        "The threshold ({threshold}) has to be between 1 and the number of \
         shares ({count})"
      )));
    }

    let paths = (0..*count)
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
      .arg(count.to_string())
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
        "ssss-split made {} shares instead of {count}",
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

/// What the `import` direction of [`Share`] runs with
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ShareCombineArguments")]
pub struct CombineArguments {
  /// Path of the rebuilt key
  pub key: PathBuf,
  /// Number of shares that rebuild the key
  pub threshold: u32,
  /// Paths of the shares
  pub shares: Vec<PathBuf>,
}

/// The `import` direction of [`Share`]
#[derive(Debug)]
pub struct Combine {
  arguments: CombineArguments,
}

impl TryFrom<Command> for CombineArguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Arguments::try_from(command)?.combine()
  }
}

impl Secret for Combine {
  type Schema = CombineArguments;
  type Command = Command;
  type Arguments = CombineArguments;

  fn new(arguments: CombineArguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.key.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let CombineArguments {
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
  use crate::common::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  const KEY: &str = "  my_super_secret_key_12345\n  \n";

  fn split_with(
    key: &Path,
    prefix: &Path,
    threshold: u32,
    count: u32,
    renewal: Renewal,
  ) -> CrylResult<()> {
    Split::new(SplitArguments {
      key: key.to_path_buf(),
      prefix: prefix.to_string_lossy().to_string(),
      threshold,
      count,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn share(temp: &TempDir, index: u32) -> PathBuf {
    temp.path().join("subdir").join(format!("share-{index}"))
  }

  fn split(temp: &TempDir) -> anyhow::Result<()> {
    let key = temp.path().join("original");
    std::fs::write(&key, KEY)?;
    split_with(&key, &temp.path().join("subdir/share"), 2, 3, Renewal::Keep)?;
    Ok(())
  }

  fn combine(
    temp: &TempDir,
    key: &Path,
    shares: &[u32],
    renewal: Renewal,
  ) -> CrylResult<()> {
    Combine::new(CombineArguments {
      key: key.to_path_buf(),
      threshold: 2,
      shares: shares.iter().map(|index| share(temp, *index)).collect(),
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_split() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    std::fs::write(&key, "my_secret_key_12345")?;

    split_with(&key, &temp.path().join("subdir/share"), 2, 3, Renewal::Keep)?;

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
  fn test_split_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("subdir/share");
    std::fs::write(&key, "my_secret_key_12345")?;
    split_with(&key, &prefix, 2, 3, Renewal::Keep)?;
    let before = std::fs::read_to_string(share(&temp, 0))?;

    split_with(&key, &prefix, 2, 3, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(share(&temp, 0))?, before);

    split_with(&key, &prefix, 2, 3, Renewal::Replace)?;
    assert_ne!(std::fs::read_to_string(share(&temp, 0))?, before);
    Ok(())
  }

  #[test]
  fn test_split_refuses_some_shares() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("subdir/share");
    std::fs::write(&key, "my_secret_key_12345")?;
    split_with(&key, &prefix, 2, 3, Renewal::Keep)?;
    std::fs::remove_file(share(&temp, 1))?;

    let result = split_with(&key, &prefix, 2, 3, Renewal::Keep);
    assert!(matches!(result, Err(CrylError::Validation(_))));
    Ok(())
  }

  #[test]
  fn test_split_threshold() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let key = temp.path().join("key");
    let prefix = temp.path().join("share");
    std::fs::write(&key, "my_secret_key_12345")?;

    assert!(split_with(&key, &prefix, 0, 3, Renewal::Keep).is_err());
    assert!(split_with(&key, &prefix, 4, 3, Renewal::Keep).is_err());
    assert!(split_with(&key, &prefix, 1, 0, Renewal::Keep).is_err());
    split_with(&key, &prefix, 3, 3, Renewal::Keep)?;
    Ok(())
  }

  #[test]
  fn test_combine_any_threshold_shares() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;

    for (index, shares) in [[0, 1], [1, 2], [0, 2]].iter().enumerate() {
      let key = temp.path().join(format!("rebuilt/key-{index}"));
      combine(&temp, &key, shares, Renewal::Keep)?;

      assert_eq!(std::fs::read_to_string(&key)?, format!("{}\n", KEY.trim()));
      let mode = std::fs::metadata(&key)?.permissions().mode() & 0o777;
      assert_eq!(mode, 0o600);
    }
    Ok(())
  }

  #[test]
  fn test_combine_keeps_or_replaces() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;
    let key = temp.path().join("rebuilt");
    std::fs::write(&key, "existing")?;

    combine(&temp, &key, &[0, 1], Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&key)?, "existing");

    combine(&temp, &key, &[0, 1], Renewal::Replace)?;
    assert_eq!(std::fs::read_to_string(&key)?, format!("{}\n", KEY.trim()));
    Ok(())
  }

  #[test]
  fn test_combine_invalid() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    split(&temp)?;
    let key = temp.path().join("rebuilt");

    assert!(combine(&temp, &key, &[0], Renewal::Keep).is_err());
    assert!(combine(&temp, &key, &[], Renewal::Keep).is_err());
    assert!(combine(&temp, &key, &[0, 7], Renewal::Keep).is_err());
    assert!(!key.exists());
    Ok(())
  }

  fn arguments(direction: Direction) -> Arguments {
    Arguments {
      direction,
      key: PathBuf::from("key"),
      threshold: 2,
      prefix: None,
      count: None,
      shares: None,
      state: None,
      lifetime: None,
    }
  }

  #[test]
  fn test_the_arguments_fit_the_direction() {
    let split = Arguments {
      prefix: Some(String::from("share")),
      count: Some(3),
      ..arguments(Direction::Export)
    };
    let combine = Arguments {
      shares: Some(vec![PathBuf::from("a"), PathBuf::from("b")]),
      ..arguments(Direction::Import)
    };
    assert!(split.validate().is_ok());
    assert!(combine.validate().is_ok());

    let wrong = [
      arguments(Direction::Export),
      arguments(Direction::Import),
      Arguments {
        direction: Direction::Import,
        ..split.clone()
      },
      Arguments {
        direction: Direction::Export,
        ..combine.clone()
      },
      Arguments {
        shares: combine.shares.clone(),
        ..split
      },
    ];
    for arguments in wrong {
      assert!(
        matches!(arguments.validate(), Err(CrylError::Validation(_))),
        "{arguments:?}"
      );
    }
  }
}
