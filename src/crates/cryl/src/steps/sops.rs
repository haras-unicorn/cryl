//! The `sops` step: collect listed files into a YAML file and encrypt it
//! with `sops`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::{
  Access, CrylError, CrylResult, DirectoryListing, Format, deserialize,
  serialize,
};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::{Inputs, Secret};
use crate::tools;

/// Collect the listed files of the working directory into a YAML file, and
/// encrypt it with `sops` for an age recipient. Keys are the listed paths with
/// `-` between their parts, or the map keys. Nothing is trimmed.
///
/// The plain file is kept as long as the state says so, and a missing
/// encrypted file is made from it, so the two always match. The state keeps
/// track of the plain file, which is made from the age recipient and the
/// listed files, or from every secret in the state when the listing is flat
/// or deep.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "SopsArguments")]
pub struct Arguments {
  /// Path of the file with the age recipient, a public age key
  pub age: PathBuf,
  /// Path of the encrypted YAML file, readable by everyone
  pub public: PathBuf,
  /// Path of the plain YAML file, readable only by the owner
  pub private: PathBuf,
  /// Files whose content become the secrets
  pub secrets: DirectoryListing,
}

/// Collect listed files of the working directory into a YAML file and encrypt
/// it with `sops`. The listing is read from a file or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Path of the file with the age recipient, a public age key
  pub age: PathBuf,
  /// Path of the encrypted YAML file, readable by everyone
  pub public: PathBuf,
  /// Path of the plain YAML file, readable only by the owner
  pub private: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files whose content become the secrets, `-` for stdin
  pub secrets: FileOrStdin,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      age: command.age,
      public: command.public,
      private: command.private,
      secrets: deserialize(&command.secrets.contents()?, command.format)?,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Sops {
  arguments: Arguments,
}

impl Secret for Sops {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn inputs(&self) -> Inputs {
    match Inputs::of(&self.arguments.secrets) {
      Inputs::Files(mut files) => {
        files.push(self.arguments.age.clone());
        Inputs::Files(files)
      }
      Inputs::Everything => Inputs::Everything,
    }
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments {
      age,
      public,
      private,
      secrets,
    } = &self.arguments;

    let encrypt = |plain: &[u8]| -> CrylResult<Vec<u8>> {
      let recipient = String::from_utf8_lossy(&context.read(age)?)
        .trim()
        .to_string();
      let scratch = context.scratch()?;
      let input = scratch.path().join("secrets.yaml");
      context.write(&input, plain, Access::Private, Renewal::Replace)?;
      context
        .tool(tools::SOPS)
        .arg("encrypt")
        .arg("--input-type")
        .arg("yaml")
        .arg("--output-type")
        .arg("yaml")
        .arg("--age")
        .arg(recipient)
        .arg(&input)
        .run()
    };
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let listed = context
        .list(Path::new("."), secrets, false, "-")?
        .into_iter()
        .map(|(key, content)| {
          (key, String::from_utf8_lossy(&content).to_string())
        })
        .collect::<BTreeMap<_, _>>();
      let plain = serialize(&listed, Format::Yaml)?.into_bytes();
      let encrypted = encrypt(&plain)?;
      Ok((plain, encrypted))
    };
    context.write_pair(private, public, renewal, generate, encrypt)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::TempCurrentDir;
  use crate::context::DiskContext;
  use crate::steps::age_key::{self, AgeKey};
  use serial_test::serial;
  use std::os::unix::fs::PermissionsExt;
  use std::process::Command as Process;
  use std::str::FromStr;

  fn sops(secrets: DirectoryListing, renewal: Renewal) -> CrylResult<()> {
    let context = DiskContext::default();
    AgeKey::new(age_key::Arguments {
      public: PathBuf::from("keys/age.pub"),
      private: PathBuf::from("keys/age"),
    })
    .make(&context, Renewal::Keep)?;
    Sops::new(Arguments {
      age: PathBuf::from("keys/age.pub"),
      public: PathBuf::from("out/secrets.enc.yaml"),
      private: PathBuf::from("out/secrets.yaml"),
      secrets,
    })
    .make(&context, renewal)
  }

  fn decrypt() -> anyhow::Result<BTreeMap<String, String>> {
    let output = Process::new("sops")
      .args(["decrypt", "out/secrets.enc.yaml"])
      .env("SOPS_AGE_KEY_FILE", "keys/age")
      .output()?;
    if !output.status.success() {
      anyhow::bail!(
        "sops decrypt: {}",
        String::from_utf8_lossy(&output.stderr)
      );
    }
    Ok(serde_yaml::from_slice(&output.stdout)?)
  }

  fn plain() -> anyhow::Result<BTreeMap<String, String>> {
    Ok(serde_yaml::from_str(&std::fs::read_to_string(
      "out/secrets.yaml",
    )?)?)
  }

  fn map(entries: &[(&str, &str)]) -> DirectoryListing {
    DirectoryListing::Map(
      entries
        .iter()
        .map(|(key, path)| (key.to_string(), PathBuf::from(path)))
        .collect(),
    )
  }

  fn mode(path: &str) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("vars")?;
    std::fs::write("vars/api_key", "  secret123  ")?;
    std::fs::write("vars/cert", "line1\nline2\n")?;

    sops(
      map(&[("API_KEY", "vars/api_key"), ("CERT", "./vars/cert")]),
      Renewal::Keep,
    )?;

    let expected = BTreeMap::from([
      ("API_KEY".to_string(), "  secret123  ".to_string()),
      ("CERT".to_string(), "line1\nline2\n".to_string()),
    ]);
    assert_eq!(plain()?, expected);
    assert_eq!(decrypt()?, expected);
    assert_eq!(mode("out/secrets.yaml")?, 0o600);
    assert_eq!(mode("out/secrets.enc.yaml")?, 0o644);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_list_keys() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("dir_a/deep")?;
    std::fs::write("root", "root_content")?;
    std::fs::write("dir_a/deep/file", "deep_content")?;
    std::fs::write("excluded", "should_not_appear")?;

    sops(
      DirectoryListing::List(vec![
        PathBuf::from("root"),
        PathBuf::from("./dir_a/deep/file"),
      ]),
      Renewal::Keep,
    )?;

    assert_eq!(
      plain()?,
      BTreeMap::from([
        ("root".to_string(), "root_content".to_string()),
        ("dir_a-deep-file".to_string(), "deep_content".to_string()),
      ])
    );
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_no_renew_keeps_and_encrypts() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "new")?;
    std::fs::create_dir_all("out")?;
    std::fs::write("out/secrets.yaml", "KEY: kept\n")?;

    sops(map(&[("KEY", "value")]), Renewal::Keep)?;

    let expected = BTreeMap::from([("KEY".to_string(), "kept".to_string())]);
    assert_eq!(plain()?, expected);
    assert_eq!(decrypt()?, expected);

    let encrypted = std::fs::read_to_string("out/secrets.enc.yaml")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string("out/secrets.enc.yaml")?, encrypted);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_renew() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "new")?;
    std::fs::create_dir_all("out")?;
    std::fs::write("out/secrets.yaml", "KEY: kept\n")?;
    std::fs::write("out/secrets.enc.yaml", "stale")?;

    sops(map(&[("KEY", "value")]), Renewal::Replace)?;

    let expected = BTreeMap::from([("KEY".to_string(), "new".to_string())]);
    assert_eq!(plain()?, expected);
    assert_eq!(decrypt()?, expected);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_command() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("listing.json", r#"{ "type": "deep" }"#)?;

    let arguments = Arguments::try_from(Command {
      age: PathBuf::from("age.pub"),
      public: PathBuf::from("secrets.enc.yaml"),
      private: PathBuf::from("secrets.yaml"),
      format: Format::Json,
      secrets: FileOrStdin::from_str("listing.json")?,
    })?;

    assert!(matches!(arguments.secrets, DirectoryListing::Deep));
    Ok(())
  }
}
