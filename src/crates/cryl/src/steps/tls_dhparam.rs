//! The `tls-dhparam` step: generate Diffie-Hellman parameters with `openssl`

use std::path::PathBuf;

use crate::common::Access;
use crate::common::CrylResult;
use crate::context::Context;
use crate::steps::Step;

/// Generate 2048 bit Diffie-Hellman parameters. They take a while, so they are
/// only generated when the file is missing or `renew` is on.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "TlsDhparamArguments")]
pub struct Arguments {
  /// Path of the parameters
  pub name: PathBuf,
  /// Overwrite the parameters if they exist
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct TlsDhparam {
  arguments: Arguments,
}

impl Step for TlsDhparam {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments { name, renew } = &self.arguments;
    if context.existing(name, *renew)?.is_some() {
      return Ok(());
    }
    let parameters = context
      .tool("openssl")
      .arg("dhparam")
      .arg("-quiet")
      .arg("2048")
      .run()?;
    context.write(name, &parameters, Access::Private, true)
  }

  fn exports(&self) -> bool {
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn tls_dhparam(name: &Path, renew: bool) -> CrylResult<()> {
    TlsDhparam::new(Arguments {
      name: name.to_path_buf(),
      renew,
    })
    .run(&DiskContext::default())
  }

  #[test]
  fn test_tls_dhparam() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("dhparam.pem");

    tls_dhparam(&path, false)?;

    let content = std::fs::read_to_string(&path)?;
    assert!(content.contains("BEGIN DH PARAMETERS"));
    assert!(content.contains("END DH PARAMETERS"));
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  fn test_tls_dhparam_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("dhparam.pem");
    std::fs::write(&path, "original content")?;

    tls_dhparam(&path, false)?;
    assert_eq!(std::fs::read_to_string(&path)?, "original content");

    tls_dhparam(&path, true)?;
    assert!(std::fs::read_to_string(&path)?.contains("BEGIN DH PARAMETERS"));
    Ok(())
  }
}
