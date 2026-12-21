//! The `tls-intermediary` step: generate a TLS intermediary CA

use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{
  Access, CrylResult, TlsAlgorithm, TlsDigest, build_basic_constraints,
  build_intermediary_final_config, build_intermediary_request_config,
};
use crate::steps::{Secret, tls};

/// Generate a TLS intermediary CA: a private key, a request for it, and the
/// certificate a CA signs for it. The private key is kept as long as the
/// state says so, and the certificate is made from it, so the two always
/// match. The state keeps track of the private key, which is made from the
/// private key of the CA that signs it.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "TlsIntermediaryArguments")]
pub struct Arguments {
  /// Common name, for example `Example Intermediary CA`
  pub common_name: String,
  /// Organization, for example `Example`
  pub organization: String,
  /// Path of the OpenSSL configuration of the certificate
  pub config: PathBuf,
  /// Path of the OpenSSL configuration of the request
  pub request_config: PathBuf,
  /// Path of the private key, readable only by the owner
  pub private: PathBuf,
  /// Path of the request
  pub request: PathBuf,
  /// Path of the certificate of the CA that signs this one
  pub ca_public: PathBuf,
  /// Path of the private key of the CA that signs this one
  pub ca_private: PathBuf,
  /// Path of the serial number file of the CA that signs this one
  pub serial: PathBuf,
  /// Path of the certificate, readable by everyone
  pub public: PathBuf,
  /// Key algorithm
  #[serde(default)]
  #[arg(long, value_enum, default_value_t)]
  pub algorithm: TlsAlgorithm,
  /// Digest of the signature of the request and of the certificate the CA
  /// signs, whatever the algorithm of the CA is. Without it, the one the
  /// algorithm of this key is usually paired with: `sha384` for `ec-p384` and
  /// `rsa`, `sha256` for `ec`, and none for `ml-dsa-87`. A key that signs
  /// without a digest, like ML-DSA, ignores it.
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
pub struct TlsIntermediary {
  arguments: Arguments,
}

impl Secret for TlsIntermediary {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    arguments.algorithm.warn_if_unapproved("tls-intermediary");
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
      request_config,
      private,
      request,
      ca_public,
      ca_private,
      serial,
      public,
      algorithm,
      digest,
      pathlen,
      days,
    } = &self.arguments;
    let digest = algorithm.digest(*digest);
    let authority = tls::Authority {
      public: ca_public,
      private: ca_private,
      serial,
    };

    let certify = |key: &[u8]| -> CrylResult<Vec<u8>> {
      let request_config_content =
        build_intermediary_request_config(common_name, organization, digest);
      let config_content = build_intermediary_final_config(
        &request_config_content,
        &build_basic_constraints(*pathlen),
      );
      let request_content = tls::request(context, key, &config_content)?;
      context.write(
        request_config,
        request_config_content.as_bytes(),
        Access::Public,
        Renewal::Replace,
      )?;
      context.write(
        config,
        config_content.as_bytes(),
        Access::Public,
        Renewal::Replace,
      )?;
      context.write(
        request,
        &request_content,
        Access::Public,
        Renewal::Replace,
      )?;
      tls::sign(
        context,
        &request_content,
        authority,
        &config_content,
        *days,
        digest,
      )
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
  0
}

fn default_days() -> u32 {
  3650
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::steps::tls::testing::{certificate_text, matches, verifies};
  use crate::steps::tls_root::{self, TlsRoot};
  use clap::ValueEnum;
  use std::path::Path;
  use tempfile::TempDir;

  fn path(temp: &TempDir, name: &str) -> PathBuf {
    temp.path().join(name)
  }

  fn tls_root(temp: &TempDir) -> CrylResult<()> {
    TlsRoot::new(tls_root::Arguments {
      common_name: "Test Root CA".to_string(),
      organization: "Test Org".to_string(),
      config: path(temp, "ca.conf"),
      private: path(temp, "ca.key"),
      public: path(temp, "ca.crt"),
      algorithm: TlsAlgorithm::default(),
      digest: None,
      pathlen: -1,
      days: 30,
    })
    .make(&DiskContext::default(), Renewal::Keep)
  }

  fn tls_intermediary(
    temp: &TempDir,
    algorithm: TlsAlgorithm,
    renewal: Renewal,
  ) -> CrylResult<()> {
    TlsIntermediary::new(Arguments {
      common_name: "Test Intermediary CA".to_string(),
      organization: "Test Org".to_string(),
      config: path(temp, "inter/inter.conf"),
      request_config: path(temp, "inter/inter-request.conf"),
      private: path(temp, "inter/inter.key"),
      request: path(temp, "inter/inter.csr"),
      ca_public: path(temp, "ca.crt"),
      ca_private: path(temp, "ca.key"),
      serial: path(temp, "serial/ca.srl"),
      public: path(temp, "inter/inter.crt"),
      algorithm,
      digest: None,
      pathlen: 0,
      days: 30,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn certificate(temp: &TempDir) -> PathBuf {
    path(temp, "inter/inter.crt")
  }

  fn key(temp: &TempDir) -> PathBuf {
    path(temp, "inter/inter.key")
  }

  #[test]
  fn test_tls_intermediary() -> anyhow::Result<()> {
    for algorithm in TlsAlgorithm::value_variants().iter().copied() {
      let temp = TempDir::new()?;
      tls_root(&temp)?;
      tls_intermediary(&temp, algorithm, Renewal::Keep)?;

      let root: &Path = &path(&temp, "ca.crt");
      assert!(verifies(root, &[], &certificate(&temp))?);
      assert!(matches(&certificate(&temp), &key(&temp))?);
      let text = certificate_text(&certificate(&temp))?;
      assert!(text.contains("CA:TRUE, pathlen:0"));
      assert!(path(&temp, "inter/inter.csr").exists());
      assert!(path(&temp, "inter/inter-request.conf").exists());
      assert!(path(&temp, "serial/ca.srl").exists());
    }
    Ok(())
  }

  #[test]
  fn test_tls_intermediary_no_renew_keeps_and_certifies() -> anyhow::Result<()>
  {
    let temp = TempDir::new()?;
    tls_root(&temp)?;
    tls_intermediary(&temp, TlsAlgorithm::Ec, Renewal::Keep)?;
    let key_before = std::fs::read(key(&temp))?;
    let certificate_before = std::fs::read(certificate(&temp))?;

    tls_intermediary(&temp, TlsAlgorithm::Ec, Renewal::Keep)?;
    assert_eq!(std::fs::read(certificate(&temp))?, certificate_before);

    std::fs::remove_file(certificate(&temp))?;
    tls_intermediary(&temp, TlsAlgorithm::Ec, Renewal::Keep)?;
    assert_eq!(std::fs::read(key(&temp))?, key_before);
    assert!(matches(&certificate(&temp), &key(&temp))?);

    tls_intermediary(&temp, TlsAlgorithm::Ec, Renewal::Replace)?;
    assert_ne!(std::fs::read(key(&temp))?, key_before);
    assert!(matches(&certificate(&temp), &key(&temp))?);
    Ok(())
  }
}
