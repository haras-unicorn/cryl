//! What the TLS steps share: keys, requests and certificates made with
//! `openssl`. Inputs go to a scratch directory through the context, because
//! `openssl` reads them from files.

use std::path::Path;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Access, CrylResult, TlsAlgorithm, TlsDigest};
use crate::tools;

/// A new private key
pub fn private_key<C: Context>(
  context: &C,
  algorithm: TlsAlgorithm,
) -> CrylResult<Vec<u8>> {
  let mut tool = context
    .tool(tools::OPENSSL)
    .arg("genpkey")
    .arg("-algorithm")
    .arg(algorithm.name());
  for option in algorithm.pkeyopts() {
    tool = tool.arg("-pkeyopt").arg(option);
  }
  tool.arg("-quiet").run()
}

/// A certificate for `key`, signed by itself
pub fn self_signed<C: Context>(
  context: &C,
  key: &[u8],
  config: &str,
  days: u32,
) -> CrylResult<Vec<u8>> {
  let scratch = context.scratch()?;
  let key_path = scratch.path().join("key.pem");
  let config_path = scratch.path().join("config.cnf");
  context.write(&key_path, key, Access::Private, Renewal::Replace)?;
  context.write(
    &config_path,
    config.as_bytes(),
    Access::Private,
    Renewal::Replace,
  )?;
  context
    .tool(tools::OPENSSL)
    .arg("req")
    .arg("-x509")
    .arg("-key")
    .arg(&key_path)
    .arg("-config")
    .arg(&config_path)
    .arg("-days")
    .arg(days.to_string())
    .run()
}

/// A certificate signing request for `key`
pub fn request<C: Context>(
  context: &C,
  key: &[u8],
  config: &str,
) -> CrylResult<Vec<u8>> {
  let scratch = context.scratch()?;
  let key_path = scratch.path().join("key.pem");
  let config_path = scratch.path().join("config.cnf");
  context.write(&key_path, key, Access::Private, Renewal::Replace)?;
  context.write(
    &config_path,
    config.as_bytes(),
    Access::Private,
    Renewal::Replace,
  )?;
  context
    .tool(tools::OPENSSL)
    .arg("req")
    .arg("-new")
    .arg("-key")
    .arg(&key_path)
    .arg("-config")
    .arg(&config_path)
    .run()
}

/// The CA that signs a certificate
#[derive(Debug, Clone, Copy)]
pub struct Authority<'a> {
  /// Path of its certificate
  pub public: &'a Path,
  /// Path of its private key
  pub private: &'a Path,
  /// Path of the file with the next serial number it gives out. It is made
  /// when it is missing and always written back, so every certificate of
  /// one CA gets a serial number of its own.
  pub serial: &'a Path,
}

/// A certificate for `request`, signed by `authority` with the `ext`
/// section of `config`, and with `digest`, or the one `openssl` picks for the
/// key of the authority when there is none
pub fn sign<C: Context>(
  context: &C,
  request: &[u8],
  authority: Authority,
  config: &str,
  days: u32,
  digest: Option<TlsDigest>,
) -> CrylResult<Vec<u8>> {
  let scratch = context.scratch()?;
  let request_path = scratch.path().join("request.pem");
  let config_path = scratch.path().join("config.cnf");
  let ca_public = scratch.path().join("ca.pem");
  let ca_private = scratch.path().join("ca-key.pem");
  let serial = scratch.path().join("serial");
  context.write(&request_path, request, Access::Private, Renewal::Replace)?;
  context.write(
    &config_path,
    config.as_bytes(),
    Access::Private,
    Renewal::Replace,
  )?;
  let ca_certificate = context.read(authority.public)?;
  context.write(
    &ca_public,
    &ca_certificate,
    Access::Private,
    Renewal::Replace,
  )?;
  let ca_key = context.read(authority.private)?;
  context.write(&ca_private, &ca_key, Access::Private, Renewal::Replace)?;

  let mut tool = context
    .tool(tools::OPENSSL)
    .arg("x509")
    .arg("-req")
    .arg("-in")
    .arg(&request_path)
    .arg("-CA")
    .arg(&ca_public)
    .arg("-CAkey")
    .arg(&ca_private)
    .arg("-CAserial")
    .arg(&serial)
    .arg("-extfile")
    .arg(&config_path)
    .arg("-extensions")
    .arg("ext")
    .arg("-days")
    .arg(days.to_string());
  if let Some(digest) = digest {
    tool = tool.arg(format!("-{}", digest.name()));
  }
  match context.existing(authority.serial, Renewal::Keep)? {
    Some(next) => {
      context.write(&serial, &next, Access::Private, Renewal::Replace)?
    }
    None => tool = tool.arg("-CAcreateserial"),
  }
  let certificate = tool.run()?;

  let next = context.read(&serial)?;
  context.write(authority.serial, &next, Access::Public, Renewal::Replace)?;
  Ok(certificate)
}

#[cfg(test)]
pub(super) mod testing {
  //! Checks of what the TLS steps make, with `openssl`

  use std::path::Path;
  use std::process::Command;

  fn openssl(arguments: &[&str]) -> anyhow::Result<String> {
    let output = Command::new("openssl").args(arguments).output()?;
    if !output.status.success() {
      anyhow::bail!(
        "openssl {}: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr)
      );
    }
    Ok(String::from_utf8(output.stdout)?)
  }

  fn text(path: &Path) -> String {
    path.to_string_lossy().to_string()
  }

  /// The certificate in readable text
  pub fn certificate_text(certificate: &Path) -> anyhow::Result<String> {
    openssl(&["x509", "-noout", "-text", "-in", &text(certificate)])
  }

  /// Whether the certificate is for the private key
  pub fn matches(certificate: &Path, key: &Path) -> anyhow::Result<bool> {
    let from_certificate =
      openssl(&["x509", "-noout", "-pubkey", "-in", &text(certificate)])?;
    let from_key = openssl(&["pkey", "-pubout", "-in", &text(key)])?;
    Ok(from_certificate == from_key)
  }

  /// Whether `leaf` checks out against `root` through `intermediaries`
  pub fn verifies(
    root: &Path,
    intermediaries: &[&Path],
    leaf: &Path,
  ) -> anyhow::Result<bool> {
    let mut arguments = vec!["verify".to_string(), "-CAfile".to_string()];
    arguments.push(text(root));
    for intermediary in intermediaries {
      arguments.push("-untrusted".to_string());
      arguments.push(text(intermediary));
    }
    arguments.push(text(leaf));
    Ok(
      Command::new("openssl")
        .args(&arguments)
        .output()?
        .status
        .success(),
    )
  }

  /// The serial number of the certificate
  pub fn serial(certificate: &Path) -> anyhow::Result<String> {
    openssl(&["x509", "-noout", "-serial", "-in", &text(certificate)])
  }
}
