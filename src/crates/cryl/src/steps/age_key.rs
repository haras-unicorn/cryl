//! The `age-key` step: generate an age key pair with `age-keygen`

use std::path::PathBuf;

use crate::common::CrylResult;
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Secret;
use crate::tools;

/// Generate an age key pair. The private key is kept as long as the state
/// says so, and the public key is derived from it, so the two always match.
/// The state keeps track of the private key.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "AgeKeyArguments")]
pub struct Arguments {
  /// Path of the public key, readable by everyone
  pub public: PathBuf,
  /// Path of the private key, readable only by the owner
  pub private: PathBuf,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct AgeKey {
  arguments: Arguments,
}

impl Secret for AgeKey {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments { public, private } = &self.arguments;

    let derive = |private: &[u8]| {
      context
        .tool(tools::AGE_KEYGEN)
        .arg("-y")
        .stdin(private)
        .run()
    };
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let private = context.tool(tools::AGE_KEYGEN).run()?;
      let public = derive(&private)?;
      Ok((private, public))
    };
    context.write_pair(private, public, renewal, generate, derive)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn age_key(
    public: &Path,
    private: &Path,
    renewal: Renewal,
  ) -> CrylResult<()> {
    AgeKey::new(Arguments {
      public: public.to_path_buf(),
      private: private.to_path_buf(),
    })
    .make(&DiskContext::default(), renewal)
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  #[test]
  fn test_age_key_success() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public_path = temp.path().join("age_public.key");
    let private_path = temp.path().join("age_private.key");

    age_key(&public_path, &private_path, Renewal::Replace)?;

    let private_content = std::fs::read_to_string(&private_path)?;
    assert!(private_content.contains("AGE-SECRET-KEY-"));
    let public_content = std::fs::read_to_string(&public_path)?;
    assert!(public_content.starts_with("age1"));
    assert_eq!(mode(&private_path)?, 0o600);
    assert_eq!(mode(&public_path)?, 0o644);

    Ok(())
  }

  #[test]
  fn test_age_key_no_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public_path = temp.path().join("age_public.key");
    let private_path = temp.path().join("age_private.key");
    age_key(&public_path, &private_path, Renewal::Keep)?;
    let public_before = std::fs::read_to_string(&public_path)?;
    let private_before = std::fs::read_to_string(&private_path)?;

    age_key(&public_path, &private_path, Renewal::Keep)?;

    assert_eq!(std::fs::read_to_string(&public_path)?, public_before);
    assert_eq!(std::fs::read_to_string(&private_path)?, private_before);

    Ok(())
  }

  #[test]
  fn test_age_key_no_renew_derives_missing_public() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public_path = temp.path().join("age_public.key");
    let private_path = temp.path().join("age_private.key");
    age_key(&public_path, &private_path, Renewal::Keep)?;
    let public_before = std::fs::read_to_string(&public_path)?;
    std::fs::remove_file(&public_path)?;

    age_key(&public_path, &private_path, Renewal::Keep)?;

    assert_eq!(std::fs::read_to_string(&public_path)?, public_before);

    Ok(())
  }

  #[test]
  fn test_age_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public_path = temp.path().join("age_public.key");
    let private_path = temp.path().join("age_private.key");
    std::fs::write(&public_path, "existing_public")?;
    std::fs::write(&private_path, "existing_private")?;

    age_key(&public_path, &private_path, Renewal::Replace)?;

    let private_content = std::fs::read_to_string(&private_path)?;
    assert!(private_content.contains("AGE-SECRET-KEY-"));
    let public_content = std::fs::read_to_string(&public_path)?;
    assert!(public_content.starts_with("age1"));

    Ok(())
  }

  #[test]
  fn test_age_key_subdir() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public_path = temp.path().join("subdir1").join("age_public.key");
    let private_path = temp.path().join("subdir2").join("age_private.key");

    age_key(&public_path, &private_path, Renewal::Replace)?;

    let private_content = std::fs::read_to_string(&private_path)?;
    assert!(private_content.contains("AGE-SECRET-KEY-"));
    let public_content = std::fs::read_to_string(&public_path)?;
    assert!(public_content.starts_with("age1"));
    assert_eq!(mode(&private_path)?, 0o600);
    assert_eq!(mode(&public_path)?, 0o644);

    Ok(())
  }
}
