//! The `tls-root` step: generate a TLS root CA

use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{
  Access, CrylResult, TlsAlgorithm, TlsDigest, build_basic_constraints,
  build_root_config,
};
use crate::steps::{Secret, tls};

/// Generate a TLS root CA: a private key and a certificate it signs itself.
/// The private key is kept as long as the state says so, and the certificate
/// is made from it, so the two always match. The state keeps track of the
/// private key.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "TlsRootArguments")]
pub struct Arguments {
  /// Common name, for example `Example Root CA`
  pub common_name: String,
  /// Organization, for example `Example`
  pub organization: String,
  /// Path of the OpenSSL configuration of the certificate
  pub config: PathBuf,
  /// Path of the private key, readable only by the owner
  pub private: PathBuf,
  /// Path of the certificate, readable by everyone
  pub public: PathBuf,
  /// Key algorithm
  #[serde(default)]
  #[arg(long, value_enum, default_value_t)]
  pub algorithm: TlsAlgorithm,
  /// Digest of the signature of the certificate. Without it, the one the
  /// algorithm is usually paired with: `sha384` for `ec-p384` and `rsa`,
  /// `sha256` for `ec`, and none for `ml-dsa-87`, which signs without one.
  #[serde(default)]
  #[arg(long, value_enum)]
  pub digest: Option<TlsDigest>,
  /// How many CAs may be below this one, any number when negative
  #[serde(default = "default_pathlen")]
  #[arg(long, default_value_t = default_pathlen(), allow_negative_numbers = true)]
  pub pathlen: i32,
  /// Days the certificate is valid
  #[serde(default = "default_days")]
  #[arg(long, default_value_t = default_days())]
  pub days: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct TlsRoot {
  arguments: Arguments,
}

impl Secret for TlsRoot {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    arguments.algorithm.warn_if_unapproved("tls-root");
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments {
      common_name,
      organization,
      config,
      private,
      public,
      algorithm,
      digest,
      pathlen,
      days,
    } = &self.arguments;
    let digest = algorithm.digest(*digest);

    let certify = |key: &[u8]| -> CrylResult<Vec<u8>> {
      let config_content = build_root_config(
        common_name,
        organization,
        &build_basic_constraints(*pathlen),
        digest,
      );
      context.write(
        config,
        config_content.as_bytes(),
        Access::Public,
        Renewal::Replace,
      )?;
      tls::self_signed(context, key, &config_content, *days)
    };
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let key = tls::private_key(context, *algorithm)?;
      let certificate = certify(&key)?;
      Ok((key, certificate))
    };
    context.write_pair(private, public, renewal, generate, certify)
  }
}

fn default_pathlen() -> i32 {
  1
}

fn default_days() -> u32 {
  3650
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::steps::tls::testing::{certificate_text, matches};
  use clap::ValueEnum;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn tls_root(
    temp: &TempDir,
    algorithm: TlsAlgorithm,
    pathlen: i32,
    renewal: Renewal,
  ) -> CrylResult<()> {
    tls_root_with_digest(temp, algorithm, None, pathlen, renewal)
  }

  fn tls_root_with_digest(
    temp: &TempDir,
    algorithm: TlsAlgorithm,
    digest: Option<TlsDigest>,
    pathlen: i32,
    renewal: Renewal,
  ) -> CrylResult<()> {
    TlsRoot::new(Arguments {
      common_name: "Test Root CA".to_string(),
      organization: "Test Org".to_string(),
      config: temp.path().join("config/ca.conf"),
      private: temp.path().join("private/ca.key"),
      public: temp.path().join("public/ca.crt"),
      algorithm,
      digest,
      pathlen,
      days: 30,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn mode(path: &Path) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  #[test]
  fn test_tls_root() -> anyhow::Result<()> {
    for algorithm in TlsAlgorithm::value_variants().iter().copied() {
      let temp = TempDir::new()?;
      tls_root(&temp, algorithm, 1, Renewal::Keep)?;

      let certificate = temp.path().join("public/ca.crt");
      let key = temp.path().join("private/ca.key");
      let text = certificate_text(&certificate)?;
      assert!(
        text.contains("CN=Test Root CA") || text.contains("CN = Test Root CA")
      );
      assert!(text.contains("CA:TRUE, pathlen:1"));
      match algorithm {
        TlsAlgorithm::MlDsa87 => assert!(text.contains("ML-DSA-87")),
        TlsAlgorithm::EcP384 => {
          assert!(text.contains("secp384r1"));
          assert!(text.contains("ecdsa-with-SHA384"));
        }
        TlsAlgorithm::Ec => {
          assert!(text.contains("prime256v1"));
          assert!(text.contains("ecdsa-with-SHA256"));
        }
        TlsAlgorithm::Rsa => {
          assert!(text.contains("4096 bit"));
          assert!(text.contains("sha384WithRSAEncryption"));
        }
      }
      assert!(matches(&certificate, &key)?);
      assert_eq!(mode(&key)?, 0o600);
      assert_eq!(mode(&certificate)?, 0o644);
      assert_eq!(mode(&temp.path().join("config/ca.conf"))?, 0o644);
    }
    Ok(())
  }

  #[test]
  fn test_tls_root_digest() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    tls_root_with_digest(
      &temp,
      TlsAlgorithm::Rsa,
      Some(TlsDigest::Sha256),
      1,
      Renewal::Keep,
    )?;

    let text = certificate_text(&temp.path().join("public/ca.crt"))?;
    assert!(text.contains("sha256WithRSAEncryption"));
    Ok(())
  }

  #[test]
  fn test_tls_root_digest_does_not_stop_ml_dsa() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    tls_root_with_digest(
      &temp,
      TlsAlgorithm::MlDsa87,
      Some(TlsDigest::Sha256),
      1,
      Renewal::Keep,
    )?;

    let text = certificate_text(&temp.path().join("public/ca.crt"))?;
    assert!(text.contains("ML-DSA-87"));
    Ok(())
  }

  #[test]
  fn test_tls_root_any_pathlen() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    tls_root(&temp, TlsAlgorithm::Ec, -1, Renewal::Keep)?;

    let text = certificate_text(&temp.path().join("public/ca.crt"))?;
    assert!(text.contains("CA:TRUE"));
    assert!(!text.contains("pathlen"));
    Ok(())
  }

  #[test]
  fn test_tls_root_no_renew_keeps_and_certifies() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let certificate = temp.path().join("public/ca.crt");
    let key = temp.path().join("private/ca.key");
    tls_root(&temp, TlsAlgorithm::Ec, 1, Renewal::Keep)?;
    let key_before = std::fs::read(&key)?;
    let certificate_before = std::fs::read(&certificate)?;

    tls_root(&temp, TlsAlgorithm::Ec, 1, Renewal::Keep)?;
    assert_eq!(std::fs::read(&key)?, key_before);
    assert_eq!(std::fs::read(&certificate)?, certificate_before);

    std::fs::remove_file(&certificate)?;
    tls_root(&temp, TlsAlgorithm::Ec, 1, Renewal::Keep)?;
    assert_eq!(std::fs::read(&key)?, key_before);
    assert!(matches(&certificate, &key)?);

    tls_root(&temp, TlsAlgorithm::Ec, 1, Renewal::Replace)?;
    assert_ne!(std::fs::read(&key)?, key_before);
    assert!(matches(&certificate, &key)?);
    Ok(())
  }
}
