//! The `ssh-key` step: generate an SSH key pair with `ssh-keygen`

use std::path::PathBuf;

use crate::common::Access;
use crate::common::CrylResult;
use crate::common::warn_unapproved;
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::{Inputs, Secret};
use crate::tools;

/// Key algorithm of an SSH key. OpenSSH has no key type of the post-quantum
/// suite of the NSA yet, so the default is the classical one it approves.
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
pub enum SshAlgorithm {
  /// ECDSA with the P-384 curve, which CNSA 1.0 approves and most servers
  /// know
  #[default]
  #[serde(rename = "ecdsa-p384")]
  #[value(name = "ecdsa-p384")]
  EcdsaP384,
  /// Ed25519, which the NSA does not approve, but every server knows
  #[serde(rename = "ed25519")]
  #[value(name = "ed25519")]
  Ed25519,
}

impl SshAlgorithm {
  /// The `ssh-keygen` arguments that choose the algorithm
  fn keygen_arguments(&self) -> &'static [&'static str] {
    match self {
      SshAlgorithm::EcdsaP384 => &["-t", "ecdsa", "-b", "384"],
      SshAlgorithm::Ed25519 => &["-t", "ed25519"],
    }
  }
}

/// Generate an SSH key pair. The private key is kept as long as the state
/// says so, and the public key is derived from it, so the two always match.
/// The state keeps track of the private key, which is made from the
/// passphrase file.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "SshKeyArguments")]
pub struct Arguments {
  /// Comment of the key, for example an email or a host name
  pub comment: String,
  /// Path of the public key, readable by everyone
  pub public: PathBuf,
  /// Path of the private key, readable only by the owner
  pub private: PathBuf,
  /// Path of a file whose content is the passphrase that encrypts the private
  /// key. Without it the key is not encrypted.
  #[serde(default)]
  #[arg(long)]
  pub password: Option<PathBuf>,
  /// Key algorithm
  #[serde(default)]
  #[arg(long, value_enum, default_value_t)]
  pub algorithm: SshAlgorithm,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct SshKey {
  arguments: Arguments,
}

impl Secret for SshKey {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    if arguments.algorithm == SshAlgorithm::Ed25519 {
      warn_unapproved(
        "ssh-key",
        "ed25519",
        "Use ecdsa-p384, and ed25519 only for servers that need it",
      );
    }
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn inputs(&self) -> Inputs {
    Inputs::Files(self.arguments.password.iter().cloned().collect())
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments {
      comment,
      public,
      private,
      password,
      algorithm,
    } = &self.arguments;

    let passphrase = match password {
      Some(path) => String::from_utf8_lossy(&context.read(path)?).to_string(),
      None => String::new(),
    };

    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let scratch = context.scratch()?;
      let key = scratch.path().join("key");
      let mut tool = context
        .tool(tools::SSH_KEYGEN)
        .arg("-q")
        .arg("-a")
        .arg("100");
      for argument in algorithm.keygen_arguments() {
        tool = tool.arg(argument);
      }
      tool
        .arg("-C")
        .arg(comment)
        .arg("-N")
        .arg(&passphrase)
        .arg("-f")
        .arg(&key)
        .run()?;
      Ok((
        context.read(&key)?,
        context.read(&key.with_extension("pub"))?,
      ))
    };
    let derive = |kept: &[u8]| -> CrylResult<Vec<u8>> {
      let scratch = context.scratch()?;
      let key = scratch.path().join("key");
      context.write(&key, kept, Access::Private, Renewal::Replace)?;
      context
        .tool(tools::SSH_KEYGEN)
        .arg("-y")
        .arg("-P")
        .arg(&passphrase)
        .arg("-f")
        .arg(&key)
        .run()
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

  fn ssh_key(
    public: &Path,
    private: &Path,
    password: Option<&Path>,
    renewal: Renewal,
  ) -> CrylResult<()> {
    ssh_key_with(public, private, password, SshAlgorithm::default(), renewal)
  }

  fn ssh_key_with(
    public: &Path,
    private: &Path,
    password: Option<&Path>,
    algorithm: SshAlgorithm,
    renewal: Renewal,
  ) -> CrylResult<()> {
    SshKey::new(Arguments {
      comment: "test@example.com".to_string(),
      public: public.to_path_buf(),
      private: private.to_path_buf(),
      password: password.map(Path::to_path_buf),
      algorithm,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  fn key_part(public: &str) -> String {
    public.split(' ').take(2).collect::<Vec<_>>().join(" ")
  }

  #[test]
  fn test_ssh_key_success() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("subdir1").join("ssh_key.pub");
    let private = temp.path().join("subdir2").join("ssh_key");

    ssh_key(&public, &private, None, Renewal::Keep)?;

    let private_content = std::fs::read_to_string(&private)?;
    assert!(private_content.contains("OPENSSH PRIVATE KEY"));
    assert!(private_content.ends_with('\n'));
    let public_content = std::fs::read_to_string(&public)?;
    assert!(public_content.starts_with("ecdsa-sha2-nistp384 "));
    assert!(public_content.contains("test@example.com"));
    assert!(public_content.ends_with('\n'));
    assert_eq!(mode(&private)?, 0o600);
    assert_eq!(mode(&public)?, 0o644);
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
    Ok(())
  }

  #[test]
  fn test_ssh_key_ed25519() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("ssh_key.pub");
    let private = temp.path().join("ssh_key");

    ssh_key_with(
      &public,
      &private,
      None,
      SshAlgorithm::Ed25519,
      Renewal::Keep,
    )?;

    assert!(std::fs::read_to_string(&public)?.starts_with("ssh-ed25519 "));
    Ok(())
  }

  #[test]
  fn test_ssh_key_with_password() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("ssh_key.pub");
    let private = temp.path().join("ssh_key");
    let password = temp.path().join("password");
    std::fs::write(&password, "my_secret_password")?;

    ssh_key(&public, &private, Some(&password), Renewal::Keep)?;
    let public_before = std::fs::read_to_string(&public)?;

    let unlocked = DiskContext::default()
      .tool(tools::SSH_KEYGEN)
      .arg("-y")
      .arg("-P")
      .arg("my_secret_password")
      .arg("-f")
      .arg(&private)
      .run()?;
    assert_eq!(
      key_part(&String::from_utf8(unlocked)?),
      key_part(&public_before)
    );
    let locked = DiskContext::default()
      .tool(tools::SSH_KEYGEN)
      .arg("-y")
      .arg("-P")
      .arg("")
      .arg("-f")
      .arg(&private)
      .run();
    assert!(locked.is_err());

    std::fs::remove_file(&public)?;
    ssh_key(&public, &private, Some(&password), Renewal::Keep)?;
    assert_eq!(
      key_part(&std::fs::read_to_string(&public)?),
      key_part(&public_before)
    );
    Ok(())
  }

  #[test]
  fn test_ssh_key_missing_password_file() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let result = ssh_key(
      &temp.path().join("ssh_key.pub"),
      &temp.path().join("ssh_key"),
      Some(&temp.path().join("missing")),
      Renewal::Keep,
    );
    assert!(result.is_err());
    Ok(())
  }

  #[test]
  fn test_ssh_key_no_renew_keeps_and_derives() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("ssh_key.pub");
    let private = temp.path().join("ssh_key");
    ssh_key(&public, &private, None, Renewal::Keep)?;
    let private_before = std::fs::read_to_string(&private)?;
    let public_before = std::fs::read_to_string(&public)?;

    ssh_key(&public, &private, None, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&private)?, private_before);
    assert_eq!(std::fs::read_to_string(&public)?, public_before);

    std::fs::remove_file(&public)?;
    ssh_key(&public, &private, None, Renewal::Keep)?;
    assert_eq!(
      key_part(&std::fs::read_to_string(&public)?),
      key_part(&public_before)
    );
    Ok(())
  }

  #[test]
  fn test_ssh_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("ssh_key.pub");
    let private = temp.path().join("ssh_key");
    std::fs::write(&public, "existing_public")?;
    std::fs::write(&private, "existing_private")?;

    ssh_key(&public, &private, None, Renewal::Replace)?;

    let private_content = std::fs::read_to_string(&private)?;
    assert!(private_content.contains("OPENSSH PRIVATE KEY"));
    assert!(
      std::fs::read_to_string(&public)?.starts_with("ecdsa-sha2-nistp384 ")
    );
    Ok(())
  }
}
