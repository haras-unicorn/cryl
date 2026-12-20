//! The `sops` step: encrypt a plain file with `sops`, or decrypt such a file
//! and write the plain file

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::TrackedArguments;
use crate::common::{
  Access, Copied, CrylError, CrylResult, Direction, Format, Lifetime,
  StateFile, deserialize, keep_track,
};
use crate::steps::{Secret, Step, Tracked};
use crate::tools;

/// Move a plain file, in `json`, `yaml` or `toml`, to and from a SOPS file, in
/// the `direction` it says. The plain file is made by another step, like a
/// data step with files in it.
///
/// On `export`, the plain file at `private` is encrypted for the age keys in
/// `keys` into the file at `public`. The state keeps track of the encrypted
/// file, which is made from the plain one, and it has a `lifetime`. When the
/// plain file depends on the state file, the plain file has changed by the
/// end of the run, and the encrypted file is made again then, and only then.
/// The encrypted file is also made again when the keys in `keys` are not the
/// recipients it was encrypted for, so adding or removing one takes effect.
///
/// On `import`, the SOPS file at `public` is decrypted with the age keys in
/// `keys`, and written to `private`. The keys are tried one after another, and
/// it is an error only when none of them decrypts the file. The plain file is
/// kept track of as a part of the SOPS file, when the state keeps track of
/// that, so what is made from it follows the file. It has `allow_fail`.
///
/// SOPS does not know `toml`, so a plain `toml` file is encrypted whole, and
/// the SOPS file can only be `json` or `yaml`.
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
  /// Path of the encrypted file, readable by everyone
  pub public: PathBuf,
  /// Format of the encrypted file, `json` or `yaml`. Without it, the extension
  /// of `public` decides.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub public_format: Option<Format>,
  /// Path of the plain file, readable only by the owner: what is encrypted on
  /// `export`, and what is written on `import`
  pub private: PathBuf,
  /// Format of the plain file. Without it, the extension of `private`
  /// decides.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub private_format: Option<Format>,
  /// Succeed without writing when the encrypted file is missing. A file that
  /// no key decrypts is still an error. Only for `import`.
  #[serde(default)]
  pub allow_fail: bool,
  /// The state file the encrypted file is kept track of in on `export`, and
  /// the plain file on `import`. It is the `state` of the specification if it
  /// has one. `export` needs one of the two, and `import` writes nothing down
  /// without either.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// How long the encrypted file lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Only for `export`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lifetime: Option<Lifetime>,
}

/// Move a plain file to and from a SOPS file
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Whether to decrypt a SOPS file (`import`) or to encrypt one (`export`)
  pub direction: Direction,
  /// Path of the encrypted file, readable by everyone
  pub public: PathBuf,
  /// Path of the plain file, readable only by the owner
  pub private: PathBuf,
  /// Paths of the files with the age keys, separated by commas: the public
  /// ones to encrypt for on `export`, the private ones to decrypt with on
  /// `import`
  #[arg(long, required = true, value_delimiter = ',')]
  pub keys: Vec<PathBuf>,
  /// Format of the encrypted file, `json` or `yaml`. Without it, the
  /// extension decides.
  #[arg(long)]
  pub public_format: Option<Format>,
  /// Format of the plain file. Without it, the extension decides.
  #[arg(long)]
  pub private_format: Option<Format>,
  /// Succeed without writing when the encrypted file is missing. Only for
  /// `import`.
  #[arg(long)]
  pub allow_fail: bool,
  /// Path of the state file the encrypted file is kept track of in on
  /// `export`, and the plain file on `import`
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<Format>,
  /// How long the encrypted file lasts before it is made again, like `30d` or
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
      public_format: command.public_format,
      private: command.private,
      private_format: command.private_format,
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
  exporting: OnceCell<Tracked<Encrypt>>,
}

impl Sops {
  /// The export direction, which makes a secret. It is made once, so that it
  /// settles with what it saw when it ran.
  fn exporting(&self) -> CrylResult<&Tracked<Encrypt>> {
    if let Some(exporting) = self.exporting.get() {
      return Ok(exporting);
    }
    let arguments = &self.arguments;
    let exporting = Tracked::<Encrypt>::new(TrackedArguments {
      step: arguments.export()?,
      state: arguments.state.clone(),
      lifetime: arguments.lifetime,
    });
    Ok(self.exporting.get_or_init(|| exporting))
  }
}

impl Step for Sops {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self {
      arguments,
      exporting: OnceCell::new(),
    }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let arguments = &self.arguments;
    match arguments.direction {
      Direction::Import => Decrypt::new(arguments.import()?).run(context),
      Direction::Export => self.exporting()?.run(context),
    }
  }

  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction {
      Direction::Import => Ok(()),
      Direction::Export => self.exporting()?.settle(context),
    }
  }

  fn exports(&self) -> bool {
    false
  }
}

impl Arguments {
  /// Whether the arguments fit the direction: no argument of the other
  /// direction, and formats SOPS knows
  fn validate(&self) -> CrylResult<()> {
    match self.direction {
      Direction::Import => self.import().map(|_| ()),
      Direction::Export => self.export().map(|_| ()),
    }
  }

  fn import(&self) -> CrylResult<ImportArguments> {
    if self.lifetime.is_some() {
      return Err(CrylError::Validation(String::from(
        "Importing from SOPS makes no secret, so it has no `lifetime`",
      )));
    }
    let (public_format, private_format) = self.formats()?;
    Ok(ImportArguments {
      keys: self.keys.clone(),
      public: self.public.clone(),
      public_format,
      private: self.private.clone(),
      private_format,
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
    let (public_format, private_format) = self.formats()?;
    Ok(ExportArguments {
      keys: self.keys.clone(),
      public: self.public.clone(),
      public_format,
      private: self.private.clone(),
      private_format,
    })
  }

  /// The formats of the encrypted and of the plain file
  fn formats(&self) -> CrylResult<(Format, Format)> {
    let public = match self.public_format {
      Some(format) => format,
      None => Format::detect_from_path(&self.public)?,
    };
    encrypted_type(public)?;
    let private = match self.private_format {
      Some(format) => format,
      None => Format::detect_from_path(&self.private)?,
    };
    Ok((public, private))
  }
}

/// The type SOPS calls the format of a plain file. It does not know `toml`, so
/// that is a whole file to it.
fn plain_type(format: Format) -> &'static str {
  match format {
    Format::Json => "json",
    Format::Yaml => "yaml",
    Format::Toml => "binary",
  }
}

/// The type SOPS calls the format of an encrypted file
fn encrypted_type(format: Format) -> CrylResult<&'static str> {
  match format {
    Format::Json => Ok("json"),
    Format::Yaml => Ok("yaml"),
    Format::Toml => Err(CrylError::Validation(String::from(
      "SOPS can not write `toml`, so the encrypted file is `json` or `yaml`",
    ))),
  }
}

/// What the `import` direction of [`Sops`] runs with
#[derive(Debug, Clone)]
pub struct ImportArguments {
  /// Paths of the files with the private age keys
  pub keys: Vec<PathBuf>,
  /// Path of the encrypted file
  pub public: PathBuf,
  /// Format of the encrypted file
  pub public_format: Format,
  /// Path of the plain file to write
  pub private: PathBuf,
  /// Format of the plain file
  pub private_format: Format,
  /// Whether a missing encrypted file is not an error
  pub allow_fail: bool,
  /// The state file the plain file is kept track of in
  pub state: Option<StateFile>,
}

/// The `import` direction of [`Sops`]. It makes no secret, so it is not
/// tracked, but the plain file it writes is a copy of the SOPS file.
#[derive(Debug)]
pub struct Decrypt {
  arguments: ImportArguments,
}

impl Decrypt {
  /// Make the step from its arguments
  pub fn new(arguments: ImportArguments) -> Self {
    Self { arguments }
  }

  /// Decrypt the file, write the plain file, and keep track of it
  pub fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let ImportArguments {
      public,
      private,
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
    context.write(private, &decrypted, Access::Private, Renewal::Replace)?;

    let working_directory = context.current_directory()?;
    let copies = [Copied {
      from: working_directory.join(public),
      to: working_directory.join(private),
    }];
    keep_track(context, state.as_ref(), &working_directory, &copies)
  }

  /// The plain file of the encrypted one, decrypted by the first key that
  /// fits. `sops` tries all the age keys it is given itself.
  fn decrypt<C: Context>(&self, context: &C) -> CrylResult<Vec<u8>> {
    let ImportArguments {
      keys,
      public,
      public_format,
      private_format,
      ..
    } = &self.arguments;

    let identities = key_lines(context, keys)?.join("\n");
    let scratch = context.scratch()?;
    let input = scratch.path().join("encrypted");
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
      .arg(encrypted_type(*public_format)?)
      .arg("--output-type")
      .arg(plain_type(*private_format))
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
  /// Path of the encrypted file, readable by everyone
  pub public: PathBuf,
  /// Format of the encrypted file
  pub public_format: Format,
  /// Path of the plain file to encrypt
  pub private: PathBuf,
  /// Format of the plain file
  pub private_format: Format,
}

/// The `export` direction of [`Sops`]. It makes a secret, so it runs as a
/// [`Tracked`] one.
#[derive(Debug)]
pub struct Encrypt {
  arguments: ExportArguments,
  /// The plain file as it was when the step ran, which is what the encrypted
  /// file is made from unless it was made later
  seen: RefCell<Option<Vec<u8>>>,
}

impl Secret for Encrypt {
  type Schema = ExportArguments;
  type Command = Command;
  type Arguments = ExportArguments;

  fn new(arguments: ExportArguments) -> Self {
    Self {
      arguments,
      seen: RefCell::new(None),
    }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.public.clone()
  }

  /// The recipients are in the encrypted file, so it is outdated when they
  /// are not the keys the step has now, or when it does not tell them
  fn outdated<C: Context>(&self, context: &C) -> CrylResult<bool> {
    let ExportArguments {
      keys,
      public,
      public_format,
      ..
    } = &self.arguments;

    let wanted = key_lines(context, keys)?
      .into_iter()
      .collect::<BTreeSet<_>>();
    let encrypted = context.read(public)?;
    Ok(recipients_of(&encrypted, *public_format) != Some(wanted))
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let ExportArguments {
      public, private, ..
    } = &self.arguments;

    let plain = context.read(private)?;
    *self.seen.borrow_mut() = Some(plain.clone());
    if context.existing(public, renewal)?.is_some() {
      return Ok(());
    }
    let encrypted = self.encrypt(context, &plain)?;
    context.write(public, &encrypted, Access::Public, Renewal::Replace)
  }

  /// Encrypting makes something else every time, so the file is made again
  /// only when the plain file is not what it was when the step ran
  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    let ExportArguments {
      public, private, ..
    } = &self.arguments;

    let plain = context.read(private)?;
    let seen = self.seen.borrow();
    let unchanged = seen.as_deref().is_some_and(|seen| {
      same_content(seen, &plain, self.arguments.private_format)
    });
    drop(seen);
    if unchanged {
      return Ok(());
    }
    let encrypted = self.encrypt(context, &plain)?;
    context.write(public, &encrypted, Access::Public, Renewal::Replace)?;
    *self.seen.borrow_mut() = Some(plain);
    Ok(())
  }
}

impl Encrypt {
  /// The plain file encrypted for all the keys
  fn encrypt<C: Context>(
    &self,
    context: &C,
    plain: &[u8],
  ) -> CrylResult<Vec<u8>> {
    let ExportArguments {
      keys,
      public_format,
      private_format,
      ..
    } = &self.arguments;

    let recipients = key_lines(context, keys)?.join(",");
    let scratch = context.scratch()?;
    let input = scratch.path().join("plain");
    context.write(&input, plain, Access::Private, Renewal::Replace)?;
    context
      .tool(tools::SOPS)
      .arg("encrypt")
      .arg("--input-type")
      .arg(plain_type(*private_format))
      .arg("--output-type")
      .arg(encrypted_type(*public_format)?)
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

/// Whether two versions of a plain file in `format` hold the same value, so
/// that a file written again in another style, like what `sops` gives back,
/// is not a change. Files that are not in the format are the same only when
/// they are the same bytes.
fn same_content(left: &[u8], right: &[u8], format: Format) -> bool {
  if left == right {
    return true;
  }
  let value = |bytes: &[u8]| {
    deserialize::<serde_json::Value>(&String::from_utf8_lossy(bytes), format)
      .ok()
  };
  match (value(left), value(right)) {
    (Some(left), Some(right)) => left == right,
    _ => false,
  }
}

/// The age recipients an encrypted file says it was encrypted for, which
/// SOPS writes in its own part of the file, or nothing when the file does not
/// say
fn recipients_of(encrypted: &[u8], format: Format) -> Option<BTreeSet<String>> {
  let file = deserialize::<serde_json::Value>(
    &String::from_utf8_lossy(encrypted),
    format,
  )
  .ok()?;
  file
    .get("sops")?
    .get("age")?
    .as_array()?
    .iter()
    .map(|age| age.get("recipient")?.as_str().map(String::from))
    .collect()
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

  fn exporting(keys: &[&str], private: &str) -> Encrypt {
    Encrypt::new(ExportArguments {
      keys: paths(keys),
      public: PathBuf::from("out/secrets.enc.yaml"),
      public_format: Format::Yaml,
      private: PathBuf::from(private),
      private_format: Format::Yaml,
    })
  }

  fn encrypt(keys: &[&str], plain: &str, renewal: Renewal) -> CrylResult<()> {
    std::fs::write("plain.yaml", plain)?;
    exporting(keys, "plain.yaml").make(&DiskContext::default(), renewal)
  }

  fn sops(plain: &str, renewal: Renewal) -> anyhow::Result<()> {
    age_pair("age")?;
    Ok(encrypt(&["keys/age.pub"], plain, renewal)?)
  }

  fn import_with(
    keys: &[&str],
    allow_fail: bool,
    state: Option<StateFile>,
  ) -> CrylResult<()> {
    Decrypt::new(ImportArguments {
      keys: paths(keys),
      public: PathBuf::from("out/secrets.enc.yaml"),
      public_format: Format::Yaml,
      private: PathBuf::from("restored.yaml"),
      private_format: Format::Yaml,
      allow_fail,
      state,
    })
    .run(&DiskContext::default())
  }

  fn import(keys: &[&str], allow_fail: bool) -> CrylResult<()> {
    import_with(keys, allow_fail, None)
  }

  fn decrypted(key: &str) -> anyhow::Result<String> {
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
    Ok(String::from_utf8(output.stdout)?)
  }

  fn mode(path: &str) -> anyhow::Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
  }

  const PLAIN: &str = "API_KEY: '  secret123  '\nCERT: |\n  line1\n  line2\n";

  #[test]
  #[serial(working_directory)]
  fn test_sops() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;

    sops(PLAIN, Renewal::Keep)?;

    let encrypted = std::fs::read_to_string("out/secrets.enc.yaml")?;
    assert!(encrypted.contains("sops:"));
    assert!(!encrypted.contains("secret123"));
    let decrypted: serde_yaml::Value =
      serde_yaml::from_str(&decrypted("keys/age")?)?;
    let plain: serde_yaml::Value = serde_yaml::from_str(PLAIN)?;
    assert_eq!(decrypted, plain);
    assert_eq!(mode("out/secrets.enc.yaml")?, 0o644);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_encrypts_for_every_key() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("first")?;
    age_pair("second")?;

    encrypt(
      &["keys/first.pub", "keys/second.pub"],
      "KEY: shared\n",
      Renewal::Keep,
    )?;

    assert_eq!(decrypted("keys/first")?, "KEY: shared\n");
    assert_eq!(decrypted("keys/second")?, "KEY: shared\n");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_key_file_may_list_keys_and_comments() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("first")?;
    age_pair("second")?;
    let first = std::fs::read_to_string("keys/first.pub")?;
    let second = std::fs::read_to_string("keys/second.pub")?;
    std::fs::write("keys/all", format!("# all\n{first}\n\n  {second}  \n"))?;

    encrypt(&["keys/all"], "KEY: shared\n", Renewal::Keep)?;

    assert!(decrypted("keys/first").is_ok());
    assert!(decrypted("keys/second").is_ok());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_without_keys_is_an_error() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("keys")?;
    std::fs::write("keys/empty", "# nobody\n")?;

    let result = encrypt(&["keys/empty"], "KEY: shared\n", Renewal::Keep);

    assert!(matches!(result, Err(CrylError::Validation(_))));
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_keeps_and_renews() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    sops("KEY: old\n", Renewal::Keep)?;
    let encrypted = std::fs::read_to_string("out/secrets.enc.yaml")?;

    sops("KEY: new\n", Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string("out/secrets.enc.yaml")?, encrypted);
    assert_eq!(decrypted("keys/age")?, "KEY: old\n");

    sops("KEY: new\n", Renewal::Replace)?;
    assert_eq!(decrypted("keys/age")?, "KEY: new\n");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_settles_only_when_the_plain_file_changed() -> anyhow::Result<()>
  {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;
    std::fs::write("plain.yaml", "KEY: first\n")?;
    let step = exporting(&["keys/age.pub"], "plain.yaml");
    let context = DiskContext::default();
    step.make(&context, Renewal::Replace)?;
    let encrypted = std::fs::read("out/secrets.enc.yaml")?;

    step.settle(&context)?;
    assert_eq!(std::fs::read("out/secrets.enc.yaml")?, encrypted);

    std::fs::write("plain.yaml", "KEY: second\n")?;
    step.settle(&context)?;
    assert_ne!(std::fs::read("out/secrets.enc.yaml")?, encrypted);
    assert_eq!(decrypted("keys/age")?, "KEY: second\n");

    let settled = std::fs::read("out/secrets.enc.yaml")?;
    step.settle(&context)?;
    assert_eq!(std::fs::read("out/secrets.enc.yaml")?, settled);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_settles_a_kept_file_with_what_it_saw_when_it_ran()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;
    std::fs::write("plain.yaml", "KEY: first\n")?;
    exporting(&["keys/age.pub"], "plain.yaml")
      .make(&DiskContext::default(), Renewal::Replace)?;
    let encrypted = std::fs::read("out/secrets.enc.yaml")?;

    let later = exporting(&["keys/age.pub"], "plain.yaml");
    later.make(&DiskContext::default(), Renewal::Keep)?;
    later.settle(&DiskContext::default())?;
    assert_eq!(std::fs::read("out/secrets.enc.yaml")?, encrypted);

    std::fs::write("plain.yaml", "KEY: second\n")?;
    later.settle(&DiskContext::default())?;
    assert_eq!(decrypted("keys/age")?, "KEY: second\n");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_is_outdated_when_the_recipients_are_not_the_keys()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("first")?;
    age_pair("second")?;
    let context = DiskContext::default();
    std::fs::write("plain.yaml", "KEY: shared\n")?;
    exporting(&["keys/first.pub"], "plain.yaml")
      .make(&context, Renewal::Replace)?;

    let outdated =
      |keys: &[&str]| exporting(keys, "plain.yaml").outdated(&context);
    assert!(!outdated(&["keys/first.pub"])?);
    assert!(outdated(&["keys/first.pub", "keys/second.pub"])?);
    assert!(outdated(&["keys/second.pub"])?);

    exporting(&["keys/first.pub", "keys/second.pub"], "plain.yaml")
      .make(&context, Renewal::Replace)?;
    assert!(!outdated(&["keys/second.pub", "keys/first.pub"])?);
    assert!(outdated(&["keys/first.pub"])?);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_is_outdated_when_the_file_does_not_say_its_recipients()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;
    std::fs::create_dir_all("out")?;
    std::fs::write("out/secrets.enc.yaml", "KEY: not encrypted\n")?;

    let step = exporting(&["keys/age.pub"], "plain.yaml");

    assert!(step.outdated(&DiskContext::default())?);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_formats() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;
    let context = DiskContext::default();
    let formats = [
      (Format::Json, Format::Json, "{\"KEY\": \"json\"}"),
      (Format::Yaml, Format::Json, "KEY: yaml\n"),
      (Format::Toml, Format::Yaml, "KEY = \"toml\"\n"),
    ];
    for (private_format, public_format, plain) in formats {
      std::fs::write("plain", plain)?;
      Encrypt::new(ExportArguments {
        keys: paths(&["keys/age.pub"]),
        public: PathBuf::from("encrypted"),
        public_format,
        private: PathBuf::from("plain"),
        private_format,
      })
      .make(&context, Renewal::Replace)?;
      std::fs::remove_file("plain")?;

      Decrypt::new(ImportArguments {
        keys: paths(&["keys/age"]),
        public: PathBuf::from("encrypted"),
        public_format,
        private: PathBuf::from("plain"),
        private_format,
        allow_fail: false,
        state: None,
      })
      .run(&context)?;

      let restored = std::fs::read_to_string("plain")?;
      match private_format {
        Format::Toml => assert_eq!(restored, plain),
        format => assert_eq!(
          deserialize::<serde_json::Value>(&restored, format)?,
          deserialize::<serde_json::Value>(plain, format)?
        ),
      }
      std::fs::remove_file("encrypted")?;
    }
    Ok(())
  }

  #[test]
  fn test_sops_can_not_write_toml() {
    let arguments = Arguments {
      direction: Direction::Export,
      keys: paths(&["age.pub"]),
      public: PathBuf::from("secrets.toml"),
      public_format: None,
      private: PathBuf::from("secrets.yaml"),
      private_format: None,
      allow_fail: false,
      state: None,
      lifetime: None,
    };
    assert!(matches!(
      arguments.validate(),
      Err(CrylError::Validation(_))
    ));
    let arguments = Arguments {
      public: PathBuf::from("secrets.enc"),
      public_format: Some(Format::Yaml),
      ..arguments
    };
    assert!(arguments.validate().is_ok());
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_gives_back_what_export_took() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    sops(PLAIN, Renewal::Keep)?;

    import(&["keys/age"], false)?;

    let restored: serde_yaml::Value =
      serde_yaml::from_str(&std::fs::read_to_string("restored.yaml")?)?;
    assert_eq!(restored, serde_yaml::from_str::<serde_yaml::Value>(PLAIN)?);
    assert_eq!(mode("restored.yaml")?, 0o600);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_tries_the_keys_until_one_fits() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    sops("KEY: secret\n", Renewal::Keep)?;
    age_pair("other")?;

    import(&["keys/other", "keys/age"], false)?;

    assert_eq!(std::fs::read_to_string("restored.yaml")?, "KEY: secret\n");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_any_recipient_can_decrypt() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("first")?;
    age_pair("second")?;
    encrypt(
      &["keys/first.pub", "keys/second.pub"],
      "KEY: secret\n",
      Renewal::Keep,
    )?;

    import(&["keys/second"], false)?;

    assert_eq!(std::fs::read_to_string("restored.yaml")?, "KEY: secret\n");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_without_a_fitting_key_is_an_error() -> anyhow::Result<()>
  {
    let _temp = TempCurrentDir::new()?;
    sops("KEY: secret\n", Renewal::Keep)?;
    age_pair("other")?;

    for allow_fail in [false, true] {
      let result = import(&["keys/other"], allow_fail);
      assert!(matches!(result, Err(CrylError::ToolExecution { .. })));
    }
    assert!(!std::path::Path::new("restored.yaml").exists());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_missing_file() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    age_pair("age")?;

    import(&["keys/age"], true)?;

    assert!(matches!(
      import(&["keys/age"], false),
      Err(CrylError::Validation(_))
    ));
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_keeps_track_of_what_it_writes() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    sops("KEY: secret\n", Renewal::Keep)?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    let context = DiskContext::default();
    let mut state = State::default();
    state.record(
      "out/secrets.enc.yaml",
      &[],
      &[],
      None,
      jiff::Timestamp::now(),
    )?;
    state.store(&context, &file)?;

    import_with(&["keys/age"], false, Some(file.clone()))?;

    let state = State::load(&context, &file)?;
    assert_eq!(state.owner("restored.yaml"), "out/secrets.enc.yaml");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_sops_import_leaves_alone_a_file_the_state_does_not_know()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    sops("KEY: secret\n", Renewal::Keep)?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);

    import_with(&["keys/age"], false, Some(file))?;

    assert!(!std::path::Path::new("state.toml").exists());
    Ok(())
  }

  fn arguments(direction: Direction) -> Arguments {
    Arguments {
      direction,
      keys: paths(&["age"]),
      public: PathBuf::from("secrets.enc.yaml"),
      public_format: None,
      private: PathBuf::from("secrets.yaml"),
      private_format: None,
      allow_fail: false,
      state: None,
      lifetime: None,
    }
  }

  #[test]
  fn test_the_arguments_fit_the_direction() {
    let lifetime = "1d".parse().ok();
    let fits = [
      arguments(Direction::Export),
      Arguments {
        lifetime,
        ..arguments(Direction::Export)
      },
      Arguments {
        allow_fail: true,
        ..arguments(Direction::Import)
      },
    ];
    for arguments in fits {
      assert!(arguments.validate().is_ok(), "{arguments:?}");
    }
    let wrong = [
      Arguments {
        allow_fail: true,
        ..arguments(Direction::Export)
      },
      Arguments {
        lifetime,
        ..arguments(Direction::Import)
      },
    ];
    for arguments in wrong {
      assert!(
        matches!(arguments.validate(), Err(CrylError::Validation(_))),
        "{arguments:?}"
      );
    }
  }
}
