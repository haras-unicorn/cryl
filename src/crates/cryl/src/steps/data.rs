//! The `json`, `yaml` and `toml` steps: write a value as a file in that
//! format

use std::marker::PhantomData;
use std::path::PathBuf;

use clap_stdin::FileOrStdin;

use crate::common::{
  Access, CrylError, CrylResult, Format, deserialize, serialize,
};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Write a value as a file in the format the step is named after
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "DataArguments")]
pub struct Arguments {
  /// Path of the file
  pub name: PathBuf,
  /// The value to write
  pub value: serde_json::Value,
  /// Overwrite the file if it exists
  #[serde(default)]
  pub renew: bool,
}

/// Write a value, read from a file or stdin in any format, as a file in the
/// format the step is named after
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Path of the file
  pub name: PathBuf,
  /// Format the value is read in
  pub format: Format,
  /// The value, `-` for stdin
  pub value: FileOrStdin,
  /// Overwrite the file if it exists
  #[arg(long)]
  pub renew: bool,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      name: command.name,
      value: deserialize(&command.value.contents()?, command.format)?,
      renew: command.renew,
    })
  }
}

/// The format a [`Data`] step writes
pub trait Output {
  /// The format
  const FORMAT: Format;
}

/// Output of the `json` step
#[derive(Debug)]
pub struct Json;

/// Output of the `yaml` step
#[derive(Debug)]
pub struct Yaml;

/// Output of the `toml` step
#[derive(Debug)]
pub struct Toml;

impl Output for Json {
  const FORMAT: Format = Format::Json;
}

impl Output for Yaml {
  const FORMAT: Format = Format::Yaml;
}

impl Output for Toml {
  const FORMAT: Format = Format::Toml;
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Data<O: Output> {
  arguments: Arguments,
  output: PhantomData<O>,
}

impl<O: Output> Step for Data<O> {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self {
      arguments,
      output: PhantomData,
    }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments { name, value, renew } = &self.arguments;
    let content = serialize(value, O::FORMAT)?;
    context.write(
      name,
      content.as_bytes(),
      Access::Public,
      Renewal::from(*renew),
    )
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
  use std::str::FromStr;
  use tempfile::TempDir;

  fn value() -> serde_json::Value {
    serde_json::json!({
      "name": "test",
      "nested": { "list": [1, 2, 3], "flag": true },
    })
  }

  fn data<O: Output>(name: &Path, renew: bool) -> CrylResult<()> {
    Data::<O>::new(Arguments {
      name: name.to_path_buf(),
      value: value(),
      renew,
    })
    .run(&DiskContext::default())
  }

  #[test]
  fn test_data_formats() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let json = temp.path().join("subdir").join("out.json");
    let yaml = temp.path().join("out.yaml");
    let toml = temp.path().join("out.toml");

    data::<Json>(&json, false)?;
    data::<Yaml>(&yaml, false)?;
    data::<Toml>(&toml, false)?;

    let read = |path: &Path, format| -> anyhow::Result<serde_json::Value> {
      Ok(deserialize(&std::fs::read_to_string(path)?, format)?)
    };
    assert_eq!(read(&json, Format::Json)?, value());
    assert_eq!(read(&yaml, Format::Yaml)?, value());
    assert_eq!(read(&toml, Format::Toml)?, value());
    let mode = std::fs::metadata(&json)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
    assert!(!temp.path().join("subdir").join("out.format").exists());
    Ok(())
  }

  #[test]
  fn test_data_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("out.json");
    std::fs::write(&path, "existing")?;

    data::<Json>(&path, false)?;
    assert_eq!(std::fs::read_to_string(&path)?, "existing");

    data::<Json>(&path, true)?;
    assert_ne!(std::fs::read_to_string(&path)?, "existing");
    Ok(())
  }

  #[test]
  fn test_data_command_reads_any_format() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let source = temp.path().join("source.toml");
    std::fs::write(&source, "name = \"test\"\n[nested]\nflag = true\n")?;

    let arguments = Arguments::try_from(Command {
      name: PathBuf::from("out.json"),
      format: Format::Toml,
      value: FileOrStdin::from_str(&source.to_string_lossy())?,
      renew: false,
    })?;

    assert_eq!(
      arguments.value,
      serde_json::json!({ "name": "test", "nested": { "flag": true } })
    );
    Ok(())
  }

  #[test]
  fn test_data_command_missing_source() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let result = Arguments::try_from(Command {
      name: PathBuf::from("out.json"),
      format: Format::Json,
      value: FileOrStdin::from_str(
        &temp.path().join("missing.json").to_string_lossy(),
      )?,
      renew: false,
    });
    assert!(result.is_err());
    Ok(())
  }
}
