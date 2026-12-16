//! The `mustache` step: render a Mustache template with listed files

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::{
  Access, CrylError, CrylResult, DirectoryListing, Format, deserialize,
};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Render a Mustache template with the listed files of the working directory
/// as its variables. With a map listing, the variables are the map keys.
/// Otherwise they are the listed paths with `_` between their parts and `.`
/// replaced by `_`, upper cased, so `db/user.txt` is `DB_USER_TXT`. Nothing is
/// trimmed.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "MustacheArguments")]
pub struct Arguments {
  /// Path of the rendered file, readable only by the owner
  pub name: PathBuf,
  /// The template
  pub template: String,
  /// Files whose content become the variables
  pub listing: DirectoryListing,
  /// Overwrite the rendered file if it exists
  #[serde(default)]
  pub renew: bool,
}

/// Render a Mustache template file with listed files of the working directory.
/// The listing is read from a file or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Path of the rendered file, readable only by the owner
  pub name: PathBuf,
  /// Path of the template
  pub template: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files whose content become the variables, `-` for stdin
  pub listing: FileOrStdin,
  /// Overwrite the rendered file if it exists
  #[arg(long)]
  pub renew: bool,
}

/// What the step runs with. The template of a command is only a path until
/// the step runs, so that the context reads it.
#[derive(Debug, Clone)]
pub struct Rendering {
  name: PathBuf,
  template: Template,
  listing: DirectoryListing,
  renew: bool,
}

/// Where the template comes from
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Template {
  /// The text of the template, as a specification has it
  Text(String),
  /// The path of a file with the text, as a command has it
  File(PathBuf),
}

impl From<Arguments> for Rendering {
  fn from(arguments: Arguments) -> Self {
    Self {
      name: arguments.name,
      template: Template::Text(arguments.template),
      listing: arguments.listing,
      renew: arguments.renew,
    }
  }
}

impl TryFrom<Command> for Rendering {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      name: command.name,
      template: Template::File(command.template),
      listing: deserialize(&command.listing.contents()?, command.format)?,
      renew: command.renew,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Mustache {
  rendering: Rendering,
}

impl Step for Mustache {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Rendering;

  fn new(rendering: Rendering) -> Self {
    Self { rendering }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Rendering {
      name,
      template,
      listing,
      renew,
    } = &self.rendering;
    let template = match template {
      Template::Text(text) => text.clone(),
      Template::File(path) => {
        String::from_utf8(context.read(path)?).map_err(|error| {
          CrylError::Validation(format!(
            "The template {} is not UTF-8: {error}",
            path.display()
          ))
        })?
      }
    };
    let keep_keys = matches!(listing, DirectoryListing::Map(_));
    let variables = context
      .list(Path::new("."), listing, false, "_")?
      .into_iter()
      .map(|(key, content)| {
        let key = if keep_keys {
          key
        } else {
          key.replace('.', "_").to_uppercase()
        };
        (key, String::from_utf8_lossy(&content).to_string())
      })
      .collect::<HashMap<_, _>>();

    let rendered =
      mustache::compile_str(&template)?.render_to_string(&variables)?;
    context.write(
      name,
      rendered.as_bytes(),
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
  use std::os::unix::fs::PermissionsExt;
  use std::str::FromStr;

  fn mustache(
    template: &str,
    listing: DirectoryListing,
    renew: bool,
  ) -> CrylResult<()> {
    Mustache::new(
      Arguments {
        name: PathBuf::from("out/rendered"),
        template: template.to_string(),
        listing,
        renew,
      }
      .into(),
    )
    .run(&DiskContext::default())
  }

  fn map(entries: &[(&str, &str)]) -> DirectoryListing {
    DirectoryListing::Map(
      entries
        .iter()
        .map(|(key, path)| (key.to_string(), PathBuf::from(path)))
        .collect(),
    )
  }

  fn rendered() -> anyhow::Result<String> {
    Ok(std::fs::read_to_string("out/rendered")?)
  }

  #[test]
  #[serial(working_directory)]
  fn test_mustache_map() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("vars")?;
    std::fs::write("vars/user", "  admin\n")?;
    std::fs::write("vars/host", "db\nlocal")?;

    let listing = map(&[("user", "vars/user"), ("host", "vars/host")]);
    mustache("{{{user}}}@{{{host}}}{{missing}}", listing, false)?;

    assert_eq!(rendered()?, "  admin\n@db\nlocal");
    let mode = std::fs::metadata("out/rendered")?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_mustache_deep_names() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("db")?;
    std::fs::write("db/user.txt", "admin")?;

    mustache(
      "{{#DB_USER_TXT}}user: {{DB_USER_TXT}}{{/DB_USER_TXT}}",
      DirectoryListing::List(vec![PathBuf::from("db/user.txt")]),
      false,
    )?;

    assert_eq!(rendered()?, "user: admin");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_mustache_missing_file() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    assert!(mustache("{{a}}", map(&[("a", "missing")]), false).is_err());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_mustache_renew() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("value", "new")?;
    std::fs::create_dir_all("out")?;
    std::fs::write("out/rendered", "existing")?;

    mustache("{{a}}", map(&[("a", "value")]), false)?;
    assert_eq!(rendered()?, "existing");

    mustache("{{a}}", map(&[("a", "value")]), true)?;
    assert_eq!(rendered()?, "new");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_mustache_command() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("template.mustache", "{{a}}")?;
    std::fs::write("listing.toml", "type = \"flat\"\n")?;

    let rendering = Rendering::try_from(Command {
      name: PathBuf::from("rendered"),
      template: PathBuf::from("template.mustache"),
      format: Format::Toml,
      listing: FileOrStdin::from_str("listing.toml")?,
      renew: false,
    })?;

    assert_eq!(
      rendering.template,
      Template::File(PathBuf::from("template.mustache"))
    );
    assert!(matches!(rendering.listing, DirectoryListing::Flat));

    Mustache::new(rendering).run(&DiskContext::default())?;
    assert_eq!(std::fs::read_to_string("rendered")?, "");
    Ok(())
  }
}
