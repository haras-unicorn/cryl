//! The `wireguard-key` step: generate a WireGuard key pair with `wg`

use std::path::PathBuf;

use crate::common::{CrylResult, warn_unapproved};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Secret;
use crate::tools;

/// Generate a WireGuard key pair. The private key is kept as long as the
/// state says so, and the public key is derived from it, so the two always
/// match. The state keeps track of the private key.
///
/// WireGuard only has Curve25519 keys, which the NSA does not approve and a
/// quantum computer breaks, so this step warns on every run. A preshared key
/// on every peer is what protects a tunnel against that for now.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "WireguardKeyArguments")]
pub struct Arguments {
  /// Path of the public key, readable by everyone
  pub public: PathBuf,
  /// Path of the private key, readable only by the owner
  pub private: PathBuf,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct WireguardKey {
  arguments: Arguments,
}

impl Secret for WireguardKey {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    warn_unapproved(
      "wireguard-key",
      "curve25519",
      "WireGuard has no other key type yet. Add a preshared key to every \
       peer, and move to the post-quantum WireGuard when it is released.",
    );
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments { public, private } = &self.arguments;

    let derive = |private: &[u8]| {
      context.tool(tools::WG).arg("pubkey").stdin(private).run()
    };
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let private = context.tool(tools::WG).arg("genkey").run()?;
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

  fn wireguard_key(
    public: &Path,
    private: &Path,
    renewal: Renewal,
  ) -> CrylResult<()> {
    WireguardKey::new(Arguments {
      public: public.to_path_buf(),
      private: private.to_path_buf(),
    })
    .make(&DiskContext::default(), renewal)
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  fn is_key(content: &str) -> bool {
    content.len() == 45
      && content.ends_with('\n')
      && content
        .trim_end()
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=')
  }

  #[test]
  fn test_wireguard_key_success() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("subdir1").join("wg.pub");
    let private = temp.path().join("subdir2").join("wg.key");

    wireguard_key(&public, &private, Renewal::Keep)?;

    assert!(is_key(&std::fs::read_to_string(&private)?));
    assert!(is_key(&std::fs::read_to_string(&public)?));
    assert_eq!(mode(&private)?, 0o600);
    assert_eq!(mode(&public)?, 0o644);
    Ok(())
  }

  #[test]
  fn test_wireguard_key_no_renew_keeps_and_derives() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("wg.pub");
    let private = temp.path().join("wg.key");
    wireguard_key(&public, &private, Renewal::Keep)?;
    let private_before = std::fs::read_to_string(&private)?;
    let public_before = std::fs::read_to_string(&public)?;

    wireguard_key(&public, &private, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&private)?, private_before);
    assert_eq!(std::fs::read_to_string(&public)?, public_before);

    std::fs::remove_file(&public)?;
    wireguard_key(&public, &private, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&public)?, public_before);
    Ok(())
  }

  #[test]
  fn test_wireguard_key_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let public = temp.path().join("wg.pub");
    let private = temp.path().join("wg.key");
    std::fs::write(&public, "existing_public")?;
    std::fs::write(&private, "existing_private")?;

    wireguard_key(&public, &private, Renewal::Replace)?;

    assert!(is_key(&std::fs::read_to_string(&private)?));
    assert!(is_key(&std::fs::read_to_string(&public)?));
    Ok(())
  }
}
