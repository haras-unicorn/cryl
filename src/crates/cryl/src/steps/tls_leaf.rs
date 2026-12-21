//! The `tls-leaf` step: generate a TLS certificate that is not a CA

use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{
  Access, CrylResult, TlsAlgorithm, TlsDigest, build_leaf_final_config,
  build_leaf_request_config,
};
use crate::steps::{Secret, tls};

/// Generate a TLS certificate that is not a CA, for servers and clients: a
/// private key, a request for it, and the certificate a CA signs for it.
/// The private key is kept as long as the state says so, and the certificate
/// is made from it, so the two always match. The state keeps track of the
/// private key, which is made from the private key of the CA that signs it.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "TlsLeafArguments")]
pub struct Arguments {
  /// Common name, for example `example.com`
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
  /// Subject alternative names: IP addresses, and DNS names for the rest
  #[serde(default)]
  #[arg(long, value_delimiter = ',')]
  pub sans: Vec<String>,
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
  /// Days the certificate is valid
  #[serde(default = "default_days")]
  #[arg(long, default_value_t = default_days())]
  pub days: u32,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct TlsLeaf {
  arguments: Arguments,
}

impl Secret for TlsLeaf {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const KEEPS_KEY: bool = true;

  fn new(arguments: Arguments) -> Self {
    arguments.algorithm.warn_if_unapproved("tls-leaf");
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
      sans,
      algorithm,
      digest,
      days,
    } = &self.arguments;
    let digest = algorithm.digest(*digest);
    let authority = tls::Authority {
      public: ca_public,
      private: ca_private,
      serial,
    };

    let certify = |key: &[u8]| -> CrylResult<Vec<u8>> {
      let request_config_content = build_leaf_request_config(
        common_name,
        organization,
        sans,
        algorithm.leaf_key_usage(),
        digest,
      );
      let config_content = build_leaf_final_config(&request_config_content);
      let request_content =
        tls::request(context, key, &request_config_content)?;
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

fn default_days() -> u32 {
  3650
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::steps::tls::testing::{
    certificate_text, matches, serial, verifies,
  };
  use crate::steps::tls_intermediary::{self, TlsIntermediary};
  use crate::steps::tls_root::{self, TlsRoot};
  use clap::ValueEnum;
  use tempfile::TempDir;

  fn path(temp: &TempDir, name: &str) -> PathBuf {
    temp.path().join(name)
  }

  fn chain(temp: &TempDir, algorithm: TlsAlgorithm) -> CrylResult<()> {
    let context = DiskContext::default();
    TlsRoot::new(tls_root::Arguments {
      common_name: "Test Root CA".to_string(),
      organization: "Test Org".to_string(),
      config: path(temp, "ca.conf"),
      private: path(temp, "ca.key"),
      public: path(temp, "ca.crt"),
      algorithm,
      digest: None,
      pathlen: 1,
      days: 30,
    })
    .make(&context, Renewal::Keep)?;
    TlsIntermediary::new(tls_intermediary::Arguments {
      common_name: "Test Intermediary CA".to_string(),
      organization: "Test Org".to_string(),
      config: path(temp, "inter.conf"),
      request_config: path(temp, "inter-request.conf"),
      private: path(temp, "inter.key"),
      request: path(temp, "inter.csr"),
      ca_public: path(temp, "ca.crt"),
      ca_private: path(temp, "ca.key"),
      serial: path(temp, "ca.srl"),
      public: path(temp, "inter.crt"),
      algorithm,
      digest: None,
      pathlen: 0,
      days: 30,
    })
    .make(&context, Renewal::Keep)
  }

  fn tls_leaf(
    temp: &TempDir,
    name: &str,
    algorithm: TlsAlgorithm,
    renewal: Renewal,
  ) -> CrylResult<()> {
    tls_leaf_with_digest(temp, name, algorithm, None, renewal)
  }

  fn tls_leaf_with_digest(
    temp: &TempDir,
    name: &str,
    algorithm: TlsAlgorithm,
    digest: Option<TlsDigest>,
    renewal: Renewal,
  ) -> CrylResult<()> {
    TlsLeaf::new(Arguments {
      common_name: "example.com".to_string(),
      organization: "Test Org".to_string(),
      config: path(temp, &format!("{name}/leaf.conf")),
      request_config: path(temp, &format!("{name}/leaf-request.conf")),
      private: path(temp, &format!("{name}/leaf.key")),
      request: path(temp, &format!("{name}/leaf.csr")),
      ca_public: path(temp, "inter.crt"),
      ca_private: path(temp, "inter.key"),
      serial: path(temp, "inter.srl"),
      public: path(temp, &format!("{name}/leaf.crt")),
      sans: vec![
        "example.com".to_string(),
        "www.example.com".to_string(),
        "10.0.0.1".to_string(),
      ],
      algorithm,
      digest,
      days: 30,
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_tls_leaf_chain() -> anyhow::Result<()> {
    for algorithm in TlsAlgorithm::value_variants().iter().copied() {
      let temp = TempDir::new()?;
      chain(&temp, algorithm)?;
      tls_leaf(&temp, "leaf", algorithm, Renewal::Keep)?;

      let certificate = path(&temp, "leaf/leaf.crt");
      assert!(verifies(
        &path(&temp, "ca.crt"),
        &[&path(&temp, "inter.crt")],
        &certificate
      )?);
      assert!(!verifies(&path(&temp, "ca.crt"), &[], &certificate)?);
      assert!(matches(&certificate, &path(&temp, "leaf/leaf.key"))?);

      let text = certificate_text(&certificate)?;
      assert!(text.contains("DNS:example.com"));
      assert!(text.contains("DNS:www.example.com"));
      assert!(text.contains("IP Address:10.0.0.1"));
      assert!(text.contains("CA:FALSE"));
      assert!(text.contains("TLS Web Server Authentication"));
      assert!(text.contains("TLS Web Client Authentication"));
      assert_eq!(
        text.contains("Key Encipherment"),
        algorithm == TlsAlgorithm::Rsa
      );
      match algorithm {
        TlsAlgorithm::MlDsa87 => assert!(!text.contains("SHA")),
        TlsAlgorithm::EcP384 => assert!(text.contains("ecdsa-with-SHA384")),
        TlsAlgorithm::Ec => assert!(text.contains("ecdsa-with-SHA256")),
        TlsAlgorithm::Rsa => {
          assert!(text.contains("sha384WithRSAEncryption"))
        }
      }
    }
    Ok(())
  }

  #[test]
  fn test_tls_leaf_digest() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    chain(&temp, TlsAlgorithm::Ec)?;

    tls_leaf_with_digest(
      &temp,
      "leaf",
      TlsAlgorithm::Ec,
      Some(TlsDigest::Sha384),
      Renewal::Keep,
    )?;

    let certificate = path(&temp, "leaf/leaf.crt");
    assert!(certificate_text(&certificate)?.contains("ecdsa-with-SHA384"));
    let request =
      std::fs::read_to_string(path(&temp, "leaf/leaf-request.conf"))?;
    assert!(request.contains("default_md = sha384"));
    Ok(())
  }

  #[test]
  fn test_tls_leaf_serials_differ() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    chain(&temp, TlsAlgorithm::Ec)?;

    tls_leaf(&temp, "first", TlsAlgorithm::Ec, Renewal::Keep)?;
    tls_leaf(&temp, "second", TlsAlgorithm::Ec, Renewal::Keep)?;

    assert_ne!(
      serial(&path(&temp, "first/leaf.crt"))?,
      serial(&path(&temp, "second/leaf.crt"))?
    );
    Ok(())
  }

  #[test]
  fn test_tls_leaf_no_renew_keeps_and_certifies() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    chain(&temp, TlsAlgorithm::Ec)?;
    let certificate = path(&temp, "leaf/leaf.crt");
    let key = path(&temp, "leaf/leaf.key");
    tls_leaf(&temp, "leaf", TlsAlgorithm::Ec, Renewal::Keep)?;
    let key_before = std::fs::read(&key)?;
    let certificate_before = std::fs::read(&certificate)?;

    tls_leaf(&temp, "leaf", TlsAlgorithm::Ec, Renewal::Keep)?;
    assert_eq!(std::fs::read(&certificate)?, certificate_before);

    std::fs::remove_file(&certificate)?;
    tls_leaf(&temp, "leaf", TlsAlgorithm::Ec, Renewal::Keep)?;
    assert_eq!(std::fs::read(&key)?, key_before);
    assert!(matches(&certificate, &key)?);

    tls_leaf(&temp, "leaf", TlsAlgorithm::Ec, Renewal::Replace)?;
    assert_ne!(std::fs::read(&key)?, key_before);
    assert!(matches(&certificate, &key)?);
    Ok(())
  }
}
