//! The `password` step: generate a random password and its argon2id hash

use std::path::PathBuf;

use crate::common::{Characters, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;
use crate::tools;

/// Generate a random alphanumeric password and its argon2id hash, with 19 MiB
/// of memory, 2 iterations and 1 thread. Without `renew`, an existing password
/// is kept and a missing hash is made from it, so the two always match.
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
  #[serde(default = "default_length")]
  #[arg(long, default_value_t = default_length())]
  pub length: u32,
  /// Overwrite the password and the hash if they exist
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Password {
  arguments: Arguments,
}

impl Step for Password {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      public,
      private,
      length,
      renew,
    } = &self.arguments;
    if *length == 0 {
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
        context.random(Characters::Alphanumeric, *length as usize)?;
      let hashed = hash(password.as_bytes())?;
      Ok((password.into_bytes(), hashed))
    };
    context.write_pair(private, public, Renewal::from(*renew), generate, hash)
  }

  fn exports(&self) -> bool {
    false
  }
}

fn default_length() -> u32 {
  16
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn password(
    public: &Path,
    private: &Path,
    length: u32,
    renew: bool,
  ) -> CrylResult<()> {
    Password::new(Arguments {
      public: public.to_path_buf(),
      private: private.to_path_buf(),
      length,
      renew,
    })
    .run(&DiskContext::default())
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  #[test]
  fn test_password_default_length() -> anyhow::Result<()> {
    let arguments: Arguments =
      serde_json::from_str(r#"{ "public": "hash", "private": "password" }"#)?;
    assert_eq!(arguments.length, 16);
    Ok(())
  }

  #[test]
  fn test_password() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("subdir1").join("hash");
    let private = temp.path().join("subdir2").join("password");

    password(&public, &private, 24, false)?;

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

    password(&public, &private, 16, false)?;
    assert_eq!(std::fs::read_to_string(&public)?, "existing_hash");
    assert_eq!(std::fs::read_to_string(&private)?, "existing_password");

    std::fs::remove_file(&public)?;
    password(&public, &private, 16, false)?;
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

    password(&public, &private, 16, true)?;

    assert_eq!(std::fs::read_to_string(&private)?.len(), 16);
    assert!(std::fs::read_to_string(&public)?.starts_with("$argon2id$"));
    Ok(())
  }
}
