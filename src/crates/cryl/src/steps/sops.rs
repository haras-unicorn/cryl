//! The `sops` step: collect listed files into a YAML file and encrypt it with
//! `sops`, or decrypt such a file and write what is in it as files

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{
  Access, Copied, CrylError, CrylResult, Direction, DirectoryListing, Format,
  Lifetime, Listed, StateFile, deserialize, keep_track, key_of, serialize,
};
use crate::steps::tracked::TrackedArguments;
use crate::steps::{Secret, Step, Tracked};
use crate::tools;

/// Move secrets between files and a SOPS file, in the `direction` it says.
///
/// The keys of the SOPS file are the paths of the files with `-` between their
/// parts, or the map keys, in both directions. Nothing is trimmed.
///
/// On `export`, the listed files are collected into a YAML file, which is
/// encrypted for the age keys in `keys`. The plain file is kept as long as the
/// state says so, and a missing encrypted file is made from it, so the two
/// always match. The state keeps track of the plain file, which is made from
/// the files with the keys and the listed files, and with a flat or deep
/// listing also from the files that show up in the listing later. It needs
/// `private`, and has a `lifetime`.
///
/// On `import`, the SOPS file is decrypted with the age keys in `keys`, and
/// the secrets the listing picks are written as files. The keys are tried one
/// after another, and it is an error only when none of them decrypts the file.
/// `flat` and `deep` write all the secrets as files named by their keys, a
/// `list` writes the secrets of the paths in it to those paths, and a `map`
/// writes the secrets of its keys to the paths it has. A secret written to a
/// file is kept track of as a part of the SOPS file, when the state keeps track
/// of that, so what is made from it follows the file. It has `allow_fail`.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "SopsArguments")]
pub struct Arguments {
  /// Whether to decrypt a SOPS file (`import`) or to encrypt one (`export`)
  pub direction: Direction,
  /// Paths of the files with the age keys: the public ones to encrypt for on
  /// `export`, which are the recipients, and the private ones to decrypt with
  /// on `import`. Usually they are the files of `age-key` steps. Every line
  /// of a file that is not empty or a comment is a key.
  pub keys: Vec<PathBuf>,
  /// Path of the encrypted YAML file, readable by everyone
  pub public: PathBuf,
  /// The files whose content become the secrets on `export`, and the files
  /// the secrets are written to on `import`
  pub secrets: DirectoryListing,
  /// Path of the plain YAML file, readable only by the owner. Only for
  /// `export`, which needs it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub private: Option<PathBuf>,
  /// Succeed without writing when the encrypted file is missing, or when a
  /// listed secret is not in it. A file that no key decrypts is still an
  /// error. Only for `import`.
  #[serde(default)]
  pub allow_fail: bool,
  /// The state file the plain file is kept track of in on `export`, and the
  /// files written on `import`. It is the `state` of the specification if it
  /// has one. `export` needs one of the two, and `import` writes nothing down
  /// without either.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// How long the plain file lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Only for `export`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lifetime: Option<Lifetime>,
}

/// Move secrets between files and a SOPS file. The listing is read from a file
/// or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Whether to decrypt a SOPS file (`import`) or to encrypt one (`export`)
  pub direction: Direction,
  /// Path of the encrypted YAML file, readable by everyone
  pub public: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files whose content become the secrets, `-` for stdin
  pub secrets: FileOrStdin,
  /// Paths of the files with the age keys, separated by commas: the public
  /// ones to encrypt for on `export`, the private ones to decrypt with on
  /// `import`
  #[arg(long, required = true, value_delimiter = ',')]
  pub keys: Vec<PathBuf>,
  /// Path of the plain YAML file, readable only by the owner. Only for
  /// `export`, which needs it.
  #[arg(long)]
  pub private: Option<PathBuf>,
  /// Succeed without writing when the encrypted file is missing, or when a
  /// listed secret is not in it. Only for `import`.
  #[arg(long)]
  pub allow_fail: bool,
  /// Path of the state file the plain file is kept track of in on `export`,
  /// and the files written on `import`
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<Format>,
  /// How long the plain file lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Only for `export`.
  #[arg(long)]
  pub lifetime: Option<Lifetime>,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    let arguments = Self {
      direction: command.direction,
      keys: command.keys,
      public: command.public,
      secrets: deserialize(&command.secrets.contents()?, command.format)?,
      private: command.private,
      allow_fail: command.allow_fail,
      state: command
        .state
        .map(|path| StateFile::new(path, command.state_format)),
      lifetime: command.lifetime,
    };
    arguments.validate()?;
    Ok(arguments)
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Sops {
  arguments: Arguments,
}

impl Step for Sops {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let arguments = &self.arguments;
    match arguments.direction {
      Direction::Import => Decrypt::new(arguments.import()?).run(context),
      Direction::Export => {
        let export = arguments.export()?;
        Tracked::<Encrypt>::new(TrackedArguments {
          step: export.clone(),
          state: arguments.state.clone(),
          lifetime: arguments.lifetime,
        })
        .run(context)?;
        Encrypt::new(export).refresh_state(context, arguments.state.as_ref())
      }
    }
  }

  fn exports(&self) -> bool {
    false
  }
}

/// What the `import` direction of [`Sops`] runs with
#[derive(Debug, Clone)]
pub struct ImportArguments {
  /// Paths of the files with the private age keys
  pub keys: Vec<PathBuf>,
  /// Path of the encrypted YAML file
  pub public: PathBuf,
  /// The secrets to write as files
  pub secrets: DirectoryListing,
  /// Whether a missing file or secret is not an error
  pub allow_fail: bool,
  /// The state file the written files are kept track of in
  pub state: Option<StateFile>,
}

/// The `import` direction of [`Sops`]. It makes no secret, so it is not
/// tracked, but the files it writes are copies of the SOPS file.
#[derive(Debug)]
pub struct Decrypt {
  arguments: ImportArguments,
}

impl Decrypt {
  /// Make the step from its arguments
  pub fn new(arguments: ImportArguments) -> Self {
    Self { arguments }
  }

  /// Decrypt the file, write the secrets in it, and keep track of them
  pub fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let ImportArguments {
      public,
      secrets,
      allow_fail,
      state,
      ..
    } = &self.arguments;

    if !context.is_file(public) {
      if *allow_fail {
        return Ok(());
      }
      return Err(CrylError::Validation(format!(
        "Encrypted SOPS file not found: {public:?}"
      )));
    }

    let decrypted = self.decrypt(context)?;
    let values: BTreeMap<String, String> =
      deserialize(&String::from_utf8_lossy(&decrypted), Format::Yaml)?;
    let walked = values.keys().map(PathBuf::from).collect();
    let walked = secrets.walks().map(|_| walked).unwrap_or_default();

    let working_directory = context.current_directory()?;
    let mut copies = Vec::new();
    for listed in secrets.resolve(walked)? {
      let key = listed.name.joined("-");
      match values.get(&key) {
        Some(value) => {
          context.write(
            &listed.path,
            value.as_bytes(),
            Access::Private,
            Renewal::Replace,
          )?;
          copies.push(Copied {
            from: working_directory.join(public),
            to: working_directory.join(&listed.path),
          });
        }
        None if *allow_fail => {}
        None => {
          return Err(CrylError::Validation(format!(
            "The SOPS file has no secret named {key}"
          )));
        }
      }
    }
    keep_track(context, state.as_ref(), &working_directory, &copies)
  }

  /// The plain YAML of the encrypted file, decrypted by the first key that
  /// fits. `sops` tries all the age keys it is given itself.
  fn decrypt<C: Context>(&self, context: &C) -> CrylResult<Vec<u8>> {
    let ImportArguments { keys, public, .. } = &self.arguments;

    let identities = key_lines(context, keys)?.join("\n");
    let scratch = context.scratch()?;
    let input = scratch.path().join("secrets.yaml");
    let identity_file = scratch.path().join("identities");
    context.write(
      &input,
      &context.read(public)?,
      Access::Public,
      Renewal::Replace,
    )?;
    context.write(
      &identity_file,
      identities.as_bytes(),
      Access::Private,
      Renewal::Replace,
    )?;
    context
      .tool(tools::SOPS)
      .env("SOPS_AGE_KEY_FILE", &identity_file)
      .arg("decrypt")
      .arg("--input-type")
      .arg("yaml")
      .arg("--output-type")
      .arg("yaml")
      .arg(&input)
      .run()
  }
}

/// What the `export` direction of [`Sops`] runs with
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "SopsExportArguments")]
pub struct ExportArguments {
  /// Paths of the files with the public age keys, the recipients
  pub keys: Vec<PathBuf>,
  /// Path of the encrypted YAML file, readable by everyone
  pub public: PathBuf,
  /// Path of the plain YAML file, readable only by the owner
  pub private: PathBuf,
  /// Files whose content become the secrets
  pub secrets: DirectoryListing,
}

/// The `export` direction of [`Sops`]. It makes a secret, so it runs as a
/// [`Tracked`] one.
#[derive(Debug)]
pub struct Encrypt {
  arguments: ExportArguments,
}

impl Secret for Encrypt {
  type Schema = ExportArguments;
  type Command = Command;
  type Arguments = ExportArguments;

  fn new(arguments: ExportArguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.private.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let ExportArguments {
      public, private, ..
    } = &self.arguments;

    let encrypt = |plain: &[u8]| self.encrypt(context, plain);
    let generate = || -> CrylResult<(Vec<u8>, Vec<u8>)> {
      let plain = self.collect(context)?;
      let encrypted = self.encrypt(context, &plain)?;
      Ok((plain, encrypted))
    };
    context.write_pair(private, public, renewal, generate, encrypt)
  }
}

impl Encrypt {
  /// Write the plain and the encrypted file again when the state file is one
  /// of the files they are made from, and the plain file has an older state
  /// than the one on the disk.
  ///
  /// A tracked step writes itself down in the state after it ran, so the
  /// state it collected is always one step behind. This runs after that, so
  /// the state is final, and it does not change the state, so it is not
  /// behind again. It is also what refreshes the state in the files when
  /// other steps changed it and this one was kept.
  fn refresh_state<C: Context>(
    &self,
    context: &C,
    state: Option<&StateFile>,
  ) -> CrylResult<()> {
    let Some(file) = state.or(context.default_state()) else {
      return Ok(());
    };
    let ExportArguments {
      public,
      private,
      secrets,
      ..
    } = &self.arguments;

    let working_directory = context.current_directory()?;
    let key = |path: &Path| key_of(&working_directory, file.path(), path);
    let own = key(file.path());
    let before: BTreeMap<String, String> = deserialize(
      &String::from_utf8_lossy(&context.read(private)?),
      Format::Yaml,
    )?;
    let behind = context
      .list(secrets)?
      .into_iter()
      .filter(|(Listed { path, .. }, _)| key(path) == own)
      .any(|(Listed { name, .. }, content)| {
        before.get(&name.joined("-")).map(String::as_str)
          != Some(&*String::from_utf8_lossy(&content))
      });
    if !behind {
      return Ok(());
    }

    let plain = self.collect(context)?;
    let encrypted = self.encrypt(context, &plain)?;
    context.write(private, &plain, Access::Private, Renewal::Replace)?;
    context.write(public, &encrypted, Access::Public, Renewal::Replace)
  }

  /// The plain YAML file of the listed files
  fn collect<C: Context>(&self, context: &C) -> CrylResult<Vec<u8>> {
    let listed = context
      .list(&self.arguments.secrets)?
      .into_iter()
      .map(|(Listed { name, .. }, content)| {
        (
          name.joined("-"),
          String::from_utf8_lossy(&content).to_string(),
        )
      })
      .collect::<BTreeMap<_, _>>();
    Ok(serialize(&listed, Format::Yaml)?.into_bytes())
  }

  /// The plain YAML file encrypted for all the keys
  fn encrypt<C: Context>(
    &self,
    context: &C,
    plain: &[u8],
  ) -> CrylResult<Vec<u8>> {
    let recipients = key_lines(context, &self.arguments.keys)?.join(",");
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
      .arg(recipients)
      .arg(&input)
      .run()
  }
}

impl TryFrom<Command> for ExportArguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Arguments::try_from(command)?.export()
  }
}

impl Arguments {
  /// Whether the arguments fit the direction: no argument of the other
  /// direction, and the ones the direction needs
  fn validate(&self) -> CrylResult<()> {
    match self.direction {
      Direction::Import => self.import().map(|_| ()),
      Direction::Export => self.export().map(|_| ()),
    }
  }

  fn import(&self) -> CrylResult<ImportArguments> {
    if self.private.is_some() {
      return Err(CrylError::Validation(String::from(
        "Importing from SOPS writes no plain YAML file, so it has no `private`",
      )));
    }
    if self.lifetime.is_some() {
      return Err(CrylError::Validation(String::from(
        "Importing from SOPS makes no secret, so it has no `lifetime`",
      )));
    }
    Ok(ImportArguments {
      keys: self.keys.clone(),
      public: self.public.clone(),
      secrets: self.secrets.clone(),
      allow_fail: self.allow_fail,
      state: self.state.clone(),
    })
  }

  fn export(&self) -> CrylResult<ExportArguments> {
    if self.allow_fail {
      return Err(CrylError::Validation(String::from(
        "Exporting to SOPS has nothing to allow to fail, so it has no \
         `allow_fail`",
      )));
    }
    let Some(private) = &self.private else {
      return Err(CrylError::Validation(String::from(
        "Exporting to SOPS needs `private`, the plain YAML file",
      )));
    };
    Ok(ExportArguments {
      keys: self.keys.clone(),
      public: self.public.clone(),
      private: private.clone(),
      secrets: self.secrets.clone(),
    })
  }
}

/// The age keys in the files: every line that is not empty or a comment
fn key_lines<C: Context>(
  context: &C,
  keys: &[PathBuf],
) -> CrylResult<Vec<String>> {
  let mut lines = Vec::new();
  for key in keys {
    let content = context.read(key)?;
    lines.extend(
      String::from_utf8_lossy(&content)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from),
    );
  }
  if lines.is_empty() {
    return Err(CrylError::Validation(format!("No age keys in {keys:?}")));
  }
  Ok(lines)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::State;
  use crate::common::TempCurrentDir;
  use crate::steps::age_key::{self, AgeKey};
  use serial_test::serial;
  use std::os::unix::fs::PermissionsExt;
  use std::process::Command as Process;
  use std::str::FromStr;

  fn age_pair(name: &str) -> anyhow::Result<()> {
    AgeKey::new(age_key::Arguments {
      public: PathBuf::from(format!("keys/{name}.pub")),
      private: PathBuf::from(format!("keys/{name}")),
    })
    .make(&DiskContext::default(), Renewal::Keep)?;
    Ok(())
  }

  fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
  }

  fn encrypt(
    keys: &[&str],
    secrets: DirectoryListing,
    renewal: Renewal,
  ) -> CrylResult<()> {
    Encrypt::new(ExportArguments {
      keys: paths(keys),
      public: PathBuf::from("out/secrets.enc.yaml"),
      private: PathBuf::from("out/secrets.yaml"),
      secrets,
    })
    .make(&DiskContext::default(), renewal)
  }

  fn sops(secrets: DirectoryListing, renewal: Renewal) -> anyhow::Result<()> {
    age_pair("age")?;
    Ok(encrypt(&["keys/age.pub"], secrets, renewal)?)
  }

  fn import_with(
    keys: &[&str],
    secrets: DirectoryListing,
    allow_fail: bool,
    state: Option<StateFile>,
  ) -> CrylResult<()> {
    Decrypt::new(ImportArguments {
      keys: paths(keys),
      public: PathBuf::from("out/secrets.enc.yaml"),
      secrets,
      allow_fail,
      state,
    })
    .run(&DiskContext::default())
  }

  fn import(
    keys: &[&str],
    secrets: DirectoryListing,
    allow_fail: bool,
  ) -> CrylResult<()> {
    import_with(keys, secrets, allow_fail, None)
  }

  fn decrypted(key: &str) -> anyhow::Result<BTreeMap<String, String>> {
    let output = Process::new("sops")
      .args(["decrypt", "out/secrets.enc.yaml"])
      .env("SOPS_AGE_KEY_FILE", key)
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
    assert_eq!(decrypted("keys/age")?, expected);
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
  fn test_sops_encrypts_for_every_key() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "shared")?;
    age_pair("first")?;
    age_pair("second")?;

    encrypt(
      &["keys/first.pub", "keys/second.pub"],
      map(&[("KEY", "value")]),
      Renewal::Keep,
    )?;

    let expected = BTreeMap::from([("KEY".to_string(), "shared".to_string())]);
    assert_eq!(decrypted("keys/first")?, expected);
    assert_eq!(decrypted("keys/second")?, expected);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_key_file_may_list_keys_and_comments() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "shared")?;
    age_pair("first")?;
    age_pair("second")?;
    let first = std::fs::read_to_string("keys/first.pub")?;
    let second = std::fs::read_to_string("keys/second.pub")?;
    std::fs::write("keys/all", format!("# all\n{first}\n\n  {second}  \n"))?;

    encrypt(&["keys/all"], map(&[("KEY", "value")]), Renewal::Keep)?;

    assert!(decrypted("keys/first").is_ok());
    assert!(decrypted("keys/second").is_ok());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_without_keys_is_an_error() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "shared")?;
    std::fs::create_dir_all("keys")?;
    std::fs::write("keys/empty", "# nobody\n")?;

    let result =
      encrypt(&["keys/empty"], map(&[("KEY", "value")]), Renewal::Keep);

    assert!(matches!(result, Err(CrylError::Validation(_))));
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
    assert_eq!(decrypted("keys/age")?, expected);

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
    assert_eq!(decrypted("keys/age")?, expected);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_gives_back_what_export_took() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("vars")?;
    std::fs::write("vars/api_key", "  secret123  ")?;
    std::fs::write("vars/cert", "line1\nline2\n")?;
    let listing = map(&[("API_KEY", "vars/api_key"), ("CERT", "vars/cert")]);
    sops(listing.clone(), Renewal::Keep)?;
    std::fs::remove_dir_all("vars")?;

    import(&["keys/age"], listing, false)?;

    assert_eq!(std::fs::read_to_string("vars/api_key")?, "  secret123  ");
    assert_eq!(std::fs::read_to_string("vars/cert")?, "line1\nline2\n");
    assert_eq!(mode("vars/api_key")?, 0o600);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_list_restores_the_paths() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("dir_a/deep")?;
    std::fs::write("root", "root_content")?;
    std::fs::write("dir_a/deep/file", "deep_content")?;
    let listing = DirectoryListing::List(paths(&["root", "dir_a/deep/file"]));
    sops(listing.clone(), Renewal::Keep)?;
    std::fs::remove_dir_all("dir_a")?;
    std::fs::remove_file("root")?;

    import(&["keys/age"], listing, false)?;

    assert_eq!(std::fs::read_to_string("root")?, "root_content");
    assert_eq!(std::fs::read_to_string("dir_a/deep/file")?, "deep_content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_deep_writes_every_secret_by_its_key() -> anyhow::Result<()>
  {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("dir_a")?;
    std::fs::write("root", "root_content")?;
    std::fs::write("dir_a/file", "file_content")?;
    sops(
      DirectoryListing::List(paths(&["root", "dir_a/file"])),
      Renewal::Keep,
    )?;
    std::fs::remove_dir_all("dir_a")?;
    std::fs::remove_file("root")?;

    import(&["keys/age"], DirectoryListing::Deep, false)?;

    assert_eq!(std::fs::read_to_string("root")?, "root_content");
    assert_eq!(std::fs::read_to_string("dir_a-file")?, "file_content");
    assert!(!std::path::Path::new("dir_a").exists());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_tries_the_keys_until_one_fits() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    age_pair("other")?;

    import(&["keys/other", "keys/age"], map(&[("KEY", "got")]), false)?;

    assert_eq!(std::fs::read_to_string("got")?, "secret");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_any_recipient_can_decrypt() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    age_pair("first")?;
    age_pair("second")?;
    encrypt(
      &["keys/first.pub", "keys/second.pub"],
      map(&[("KEY", "value")]),
      Renewal::Keep,
    )?;

    import(&["keys/second"], map(&[("KEY", "from_second")]), false)?;

    assert_eq!(std::fs::read_to_string("from_second")?, "secret");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_without_a_fitting_key_is_an_error() -> anyhow::Result<()>
  {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    age_pair("other")?;

    for allow_fail in [false, true] {
      let result = import(&["keys/other"], map(&[("KEY", "got")]), allow_fail);
      assert!(matches!(result, Err(CrylError::ToolExecution { .. })));
    }
    assert!(!std::path::Path::new("got").exists());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_missing_file() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;

    import(&["keys/age"], DirectoryListing::Deep, true)?;

    assert!(matches!(
      import(&["keys/age"], DirectoryListing::Deep, false),
      Err(CrylError::Validation(_))
    ));
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_missing_secret() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    let listing = map(&[("KEY", "got"), ("ABSENT", "absent")]);

    assert!(import(&["keys/age"], listing.clone(), false).is_err());

    import(&["keys/age"], listing, true)?;
    assert_eq!(std::fs::read_to_string("got")?, "secret");
    assert!(!std::path::Path::new("absent").exists());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_keeps_track_of_what_it_writes() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    let context = DiskContext::default();
    let mut state = State::default();
    state.record("out/secrets.yaml", &[], &[], None, jiff::Timestamp::now())?;
    state.record_part("out/secrets.enc.yaml", "out/secrets.yaml");
    state.store(&context, &file)?;

    import_with(
      &["keys/age"],
      map(&[("KEY", "got"), ("OTHER", "sub/other")]),
      true,
      Some(file.clone()),
    )?;

    let state = State::load(&context, &file)?;
    assert_eq!(state.owner("got"), "out/secrets.yaml");
    assert_eq!(state.owner("sub/other"), "sub/other");
    assert_eq!(state.entry("sub/other"), None);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_leaves_alone_a_file_the_state_does_not_know()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    sops(map(&[("KEY", "value")]), Renewal::Keep)?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);

    import_with(&["keys/age"], map(&[("KEY", "got")]), false, Some(file))?;

    assert!(!std::path::Path::new("state.toml").exists());
    Ok(())
  }

  /// An export of `value` and the state file, with the state file in place
  fn export_with_state() -> anyhow::Result<Sops> {
    std::fs::write("value", "secret")?;
    age_pair("age")?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    if !std::path::Path::new("state.toml").exists() {
      State::default().store(&DiskContext::default(), &file)?;
    }
    Ok(Sops::new(Arguments {
      direction: Direction::Export,
      keys: paths(&["keys/age.pub"]),
      public: PathBuf::from("out/secrets.enc.yaml"),
      secrets: map(&[("KEY", "value"), ("STATE", "state.toml")]),
      private: Some(PathBuf::from("out/secrets.yaml")),
      allow_fail: false,
      state: Some(file),
      lifetime: None,
    }))
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_exports_the_state_it_ends_with() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let step = export_with_state()?;

    step.run(&DiskContext::default())?;

    let exported = &decrypted("keys/age")?["STATE"];
    assert_eq!(*exported, std::fs::read_to_string("state.toml")?);
    let state = State::parse(exported, Format::Toml)?;
    assert!(state.entry("out/secrets.yaml").is_some());
    assert_eq!(state.owner("out/secrets.enc.yaml"), "out/secrets.yaml");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_export_with_the_state_is_kept_when_nothing_changed()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let step = export_with_state()?;
    step.run(&DiskContext::default())?;
    let encrypted = std::fs::read("out/secrets.enc.yaml")?;
    let state = std::fs::read("state.toml")?;

    step.run(&DiskContext::default())?;

    assert_eq!(std::fs::read("out/secrets.enc.yaml")?, encrypted);
    assert_eq!(std::fs::read("state.toml")?, state);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_export_follows_the_state_other_steps_changed()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let step = export_with_state()?;
    step.run(&DiskContext::default())?;
    let context = DiskContext::default();
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    let mut state = State::load(&context, &file)?;
    state.record("other", &[], &[], None, jiff::Timestamp::now())?;
    state.store(&context, &file)?;

    step.run(&context)?;

    let exported = &decrypted("keys/age")?["STATE"];
    assert!(
      State::parse(exported, Format::Toml)?
        .entry("other")
        .is_some()
    );
    assert_eq!(*exported, std::fs::read_to_string("state.toml")?);
    Ok(())
  }

  fn step(json: &str) -> anyhow::Result<Sops> {
    Ok(Sops::new(serde_json::from_str(json)?))
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_step_runs_in_the_direction_it_says() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "secret")?;
    age_pair("age")?;

    step(
      r#"{ "direction": "export", "keys": ["keys/age.pub"],
           "public": "out/secrets.enc.yaml", "private": "out/secrets.yaml",
           "secrets": { "type": "map", "value": { "KEY": "value" } },
           "state": "state.toml" }"#,
    )?
    .run(&DiskContext::default())?;
    std::fs::remove_file("value")?;

    step(
      r#"{ "direction": "import", "keys": ["keys/age"],
           "public": "out/secrets.enc.yaml",
           "secrets": { "type": "map", "value": { "KEY": "value" } } }"#,
    )?
    .run(&DiskContext::default())?;

    assert_eq!(std::fs::read_to_string("value")?, "secret");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_step_refuses_what_its_direction_has_no_use_for()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let refused = |json: &str| -> anyhow::Result<bool> {
      Ok(matches!(
        step(json)?.run(&DiskContext::default()),
        Err(CrylError::Validation(_))
      ))
    };
    let secrets = r#""secrets": { "type": "deep" }"#;

    assert!(refused(&format!(
      r#"{{ "direction": "export", "keys": ["k"], "public": "p", {secrets} }}"#
    ))?);
    assert!(refused(&format!(
      r#"{{ "direction": "export", "keys": ["k"], "public": "p",
           "private": "x", "allow_fail": true, {secrets} }}"#
    ))?);
    assert!(refused(&format!(
      r#"{{ "direction": "import", "keys": ["k"], "public": "p",
           "private": "x", {secrets} }}"#
    ))?);
    assert!(refused(&format!(
      r#"{{ "direction": "import", "keys": ["k"], "public": "p",
           "lifetime": "1d", {secrets} }}"#
    ))?);
    Ok(())
  }

  fn command(
    direction: Direction,
    private: Option<&str>,
    allow_fail: bool,
  ) -> anyhow::Result<Command> {
    Ok(Command {
      direction,
      public: PathBuf::from("secrets.enc.yaml"),
      format: Format::Json,
      secrets: FileOrStdin::from_str("listing.json")?,
      keys: paths(&["age.pub"]),
      private: private.map(PathBuf::from),
      allow_fail,
      state: Some(PathBuf::from("state.toml")),
      state_format: None,
      lifetime: None,
    })
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_command() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("listing.json", r#"{ "type": "deep" }"#)?;

    let export = Arguments::try_from(command(
      Direction::Export,
      Some("secrets.yaml"),
      false,
    )?)?;
    assert_eq!(export.direction, Direction::Export);
    assert!(matches!(export.secrets, DirectoryListing::Deep));
    assert_eq!(export.private, Some(PathBuf::from("secrets.yaml")));
    assert_eq!(
      export.state,
      Some(StateFile::new(PathBuf::from("state.toml"), None))
    );

    let import = Arguments::try_from(command(Direction::Import, None, true)?)?;
    assert_eq!(import.direction, Direction::Import);
    assert!(import.allow_fail);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_command_refuses_what_its_direction_has_no_use_for()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("listing.json", r#"{ "type": "deep" }"#)?;
    let refused = |command| {
      matches!(Arguments::try_from(command), Err(CrylError::Validation(_)))
    };

    assert!(refused(command(Direction::Export, None, false)?));
    assert!(refused(command(Direction::Export, Some("plain"), true)?));
    assert!(refused(command(Direction::Import, Some("plain"), false)?));

    let mut with_lifetime = command(Direction::Import, None, false)?;
    with_lifetime.lifetime = Some("1d".parse()?);
    assert!(refused(with_lifetime));
    Ok(())
  }
}
