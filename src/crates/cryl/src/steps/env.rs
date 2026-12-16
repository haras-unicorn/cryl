//! The `env` step: write listed files as a `.env` file

use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::{
  Access, CrylError, CrylResult, DirectoryListing, Format, deserialize,
};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Write the listed files of the working directory as a `.env` file, one
/// `NAME="content"` line each. Names are the listed paths with `_` between
/// their parts, or the map keys, upper cased. Backslashes, newlines,
/// carriage returns and double quotes in the content are escaped, and nothing
/// is trimmed.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "EnvArguments")]
pub struct Arguments {
  /// Path of the `.env` file, readable only by the owner
  pub name: PathBuf,
  /// Files whose content become the variables
  pub variables: DirectoryListing,
  /// Overwrite the file if it exists
  #[serde(default)]
  pub renew: bool,
}

/// Write listed files of the working directory as a `.env` file. The listing
/// is read from a file or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Path of the `.env` file, readable only by the owner
  pub name: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files whose content become the variables, `-` for stdin
  pub variables: FileOrStdin,
  /// Overwrite the file if it exists
  #[arg(long)]
  pub renew: bool,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      name: command.name,
      variables: deserialize(&command.variables.contents()?, command.format)?,
      renew: command.renew,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Env {
  arguments: Arguments,
}

impl Step for Env {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      name,
      variables,
      renew,
    } = &self.arguments;
    let mut lines = context
      .list(Path::new("."), variables, false, "_")?
      .into_iter()
      .map(|(key, content)| {
        let escaped = String::from_utf8_lossy(&content)
          .replace('\\', "\\\\")
          .replace('\n', "\\n")
          .replace('\r', "\\r")
          .replace('"', "\\\"");
        format!("{}=\"{escaped}\"", key.to_uppercase())
      })
      .collect::<Vec<_>>();
    lines.sort();
    context.write(
      name,
      lines.join("\n").as_bytes(),
      Access::Private,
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
  use crate::common::TempCurrentDir;
  use crate::context::DiskContext;
  use serial_test::serial;
  use std::collections::HashMap;
  use std::os::unix::fs::PermissionsExt;
  use std::str::FromStr;

  fn env(
    name: &str,
    variables: DirectoryListing,
    renew: bool,
  ) -> CrylResult<()> {
    Env::new(Arguments {
      name: PathBuf::from(name),
      variables,
      renew,
    })
    .run(&DiskContext::default())
  }

  fn map(entries: &[(&str, &str)]) -> DirectoryListing {
    DirectoryListing::Map(
      entries
        .iter()
        .map(|(key, path)| (key.to_string(), PathBuf::from(path)))
        .collect::<HashMap<_, _>>(),
    )
  }

  #[test]
  #[serial(working_directory)]
  fn test_env() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("vars")?;
    std::fs::write("vars/user", "  admin \n")?;
    std::fs::write("vars/quoted", "a \"b\" \\ c\r\nd")?;

    env(
      "out/.env",
      map(&[("db_user", "vars/user"), ("db_quoted", "vars/quoted")]),
      false,
    )?;

    assert_eq!(
      std::fs::read_to_string("out/.env")?,
      "DB_QUOTED=\"a \\\"b\\\" \\\\ c\\r\\nd\"\nDB_USER=\"  admin \\n\""
    );
    let mode = std::fs::metadata("out/.env")?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_env_deep_names() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("db")?;
    std::fs::write("db/user", "admin")?;

    env(".env", DirectoryListing::Deep, false)?;

    assert_eq!(std::fs::read_to_string(".env")?, "DB_USER=\"admin\"");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_env_missing_file() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    assert!(env(".env", map(&[("a", "missing")]), false).is_err());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_env_renew() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "new")?;
    std::fs::write(".env", "existing")?;

    env(".env", map(&[("a", "value")]), false)?;
    assert_eq!(std::fs::read_to_string(".env")?, "existing");

    env(".env", map(&[("a", "value")]), true)?;
    assert_eq!(std::fs::read_to_string(".env")?, "A=\"new\"");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_env_command() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("listing.yaml", "type: map\nvalue:\n  a: value\n")?;

    let arguments = Arguments::try_from(Command {
      name: PathBuf::from(".env"),
      format: Format::Yaml,
      variables: FileOrStdin::from_str("listing.yaml")?,
      renew: false,
    })?;

    assert!(matches!(arguments.variables, DirectoryListing::Map(_)));
    Ok(())
  }
}
