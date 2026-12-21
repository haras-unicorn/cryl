//! The `password` step: generate a random password and its argon2id hash

use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Characters, CrylError, CrylResult};
use crate::steps::Secret;
use crate::tools;

/// Generate a random alphanumeric password and its argon2id hash, with 19 MiB
/// of memory, 2 iterations and 1 thread. The password is kept as long as the
/// state says so, and the hash is made from it, so the two always match. The
/// state keeps track of the password.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "PasswordArguments")]
pub struct Arguments {
  /// Path of the hash, readable by everyone
  pub public: PathBuf,
  /// Path of the password, readable only by the owner
  pub private: PathBuf,
  /// Number of characters in the password
  #[serde(default = "default_characters")]
  #[arg(long, default_value_t = default_characters())]
  pub characters: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Password {
  arguments: Arguments,
}

impl Secret for Password {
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
    let Arguments {
      public,
      private,
      characters,
    } = &self.arguments;
    if *characters == 0 {
      return Err(CrylError::Validation(
        "A password needs at least one character".to_string(),
      ));
    }

    let hash = |password: &[u8]| -> CrylResult<Vec<u8>> {
      let salt = context
        .tool(tools::OPENSSL)
        .arg("rand")
        .arg("-base64")
        .arg("32")
        .run()?;
      context
        .tool(tools::ARGON2)
        .arg(String::from_utf8_lossy(&salt).trim())
        .arg("-e")
        .arg("-id")
        .arg("-k")
        .arg("19456")
        .arg("-t")
        .arg("2")
        .arg("-p")
        .arg("1")
        .stdin(password)
        .run()
    };
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let password =
        context.random(Characters::Alphanumeric, *characters as usize)?;
      let hashed = hash(password.as_bytes())?;
      Ok((password.into_bytes(), hashed))
    };
    context.write_pair(private, public, renewal, generate, hash)
  }
}

fn default_characters() -> u32 {
  16
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn password(
    public: &Path,
    private: &Path,
    characters: u32,
    renewal: Renewal,
  ) -> CrylResult<()> {
    Password::new(Arguments {
      public: public.to_path_buf(),
      private: private.to_path_buf(),
      characters,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  #[test]
  fn test_password_default_characters() -> anyhow::Result<()> {
    let arguments: Arguments =
      serde_json::from_str(r#"{ "public": "hash", "private": "password" }"#)?;
    assert_eq!(arguments.characters, 16);
    Ok(())
  }

  #[test]
  fn test_password() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("subdir1").join("hash");
    let private = temp.path().join("subdir2").join("password");

    password(&public, &private, 24, Renewal::Keep)?;

    let content = std::fs::read_to_string(&private)?;
    assert_eq!(content.len(), 24);
    assert!(content.chars().all(|c| c.is_ascii_alphanumeric()));
    assert!(std::fs::read_to_string(&public)?.starts_with("$argon2id$"));
    assert_eq!(mode(&private)?, 0o600);
    assert_eq!(mode(&public)?, 0o644);
    Ok(())
  }

  #[test]
  fn test_password_no_renew_keeps_and_hashes() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("hash");
    let private = temp.path().join("password");
    std::fs::write(&public, "existing_hash")?;
    std::fs::write(&private, "existing_password")?;

    password(&public, &private, 16, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&public)?, "existing_hash");
    assert_eq!(std::fs::read_to_string(&private)?, "existing_password");

    std::fs::remove_file(&public)?;
    password(&public, &private, 16, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&private)?, "existing_password");
    assert!(std::fs::read_to_string(&public)?.starts_with("$argon2id$"));
    Ok(())
  }

  #[test]
  fn test_password_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("hash");
    let private = temp.path().join("password");
    std::fs::write(&public, "existing_hash")?;
    std::fs::write(&private, "existing_password")?;

    password(&public, &private, 16, Renewal::Replace)?;

    assert_eq!(std::fs::read_to_string(&private)?.len(), 16);
    assert!(std::fs::read_to_string(&public)?.starts_with("$argon2id$"));
    Ok(())
  }
}
