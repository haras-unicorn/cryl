//! The `import-copy` step: copy listed files from a directory into the working
//! directory

use std::path::PathBuf;

use clap_stdin::FileOrStdin;

use crate::common::{
  CrylError, CrylResult, DirectoryListing, Format, deserialize, list_directory,
};
use crate::steps::{Access, Context, Step};

/// Copy listed files from a directory into the working directory
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ImportCopyArguments")]
pub struct Arguments {
  /// Directory to copy from
  pub from: PathBuf,
  /// Files to copy, read deeply: subdirectories of `from` become
  /// subdirectories of the working directory
  pub listing: DirectoryListing,
  /// Succeed without copying when `from` or a listed file is missing
  #[serde(default)]
  pub allow_fail: bool,
}

/// [`Arguments`] on the command line, with the listing in a file or on stdin
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Directory to copy from
  pub from: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files to copy, `-` for stdin
  pub listing: FileOrStdin,
  /// Succeed without copying when `from` or a listed file is missing
  #[arg(long)]
  pub allow_fail: bool,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      from: command.from,
      listing: deserialize(&command.listing.contents()?, command.format)?,
      allow_fail: command.allow_fail,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct ImportCopy {
  arguments: Arguments,
}

impl Step for ImportCopy {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run(&self, context: &Context) -> CrylResult<()> {
    let Arguments {
      from,
      listing,
      allow_fail,
    } = &self.arguments;

    if !from.is_dir() {
      if *allow_fail {
        return Ok(());
      }
      return Err(CrylError::Import {
        importer: "import-copy".to_string(),
        message: format!("Source directory not found: {from:?}"),
      });
    }

    let files = list_directory(from.as_path(), listing, *allow_fail, "/")?;
    for (key, content) in files {
      let path = PathBuf::from_iter(key.split('/'));
      context.write(&path, &content, Access::Private, true)?;
    }

    Ok(())
  }

  fn exports(&self) -> bool {
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::TempCurrentDir;
  use serial_test::serial;
  use std::collections::HashMap;
  use std::path::Path;
  use std::str::FromStr;

  fn import_copy(
    from: &Path,
    listing: &[(&str, &str)],
    allow_fail: bool,
  ) -> CrylResult<()> {
    let listing = listing
      .iter()
      .map(|(to, from)| (to.to_string(), PathBuf::from(from)))
      .collect::<HashMap<_, _>>();
    ImportCopy::new(Arguments {
      from: from.to_path_buf(),
      listing: DirectoryListing::Map(listing),
      allow_fail,
    })
    .run(&Context::default())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_success() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let from_dir = temp.path().join("source_dir");
    std::fs::create_dir_all(&from_dir)?;
    std::fs::write(from_dir.join("source.txt"), "test content")?;

    import_copy(&from_dir, &[("output.txt", "source.txt")], false)?;

    let output = temp.path().join("output.txt");
    assert_eq!(std::fs::read_to_string(output)?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_missing_allow_fail() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let from_dir = temp.path().join("nonexistent_dir");

    import_copy(&from_dir, &[("out.txt", "source.txt")], true)?;
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_missing_no_allow_fail() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let from_dir = temp.path().join("nonexistent_dir");

    let result = import_copy(&from_dir, &[("out.txt", "source.txt")], false);
    assert!(result.is_err());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_from_subdir() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let from_dir = temp.path().join("source_dir");
    std::fs::create_dir_all(from_dir.join("subdir"))?;
    std::fs::write(from_dir.join("subdir/source.txt"), "test content")?;

    import_copy(&from_dir, &[("output.txt", "subdir/source.txt")], false)?;

    let output = temp.path().join("output.txt");
    assert_eq!(std::fs::read_to_string(output)?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_to_subdir() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let from_dir = temp.path().join("source_dir");
    std::fs::create_dir_all(&from_dir)?;
    std::fs::write(from_dir.join("source.txt"), "test content")?;

    import_copy(&from_dir, &[("sub/output.txt", "source.txt")], false)?;

    let output = temp.path().join("sub").join("output.txt");
    assert_eq!(std::fs::read_to_string(output)?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_import_copy_command_reads_listing_file() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let listing_path = temp.path().join("listing.json");
    std::fs::write(&listing_path, r#"{ "type": "flat" }"#)?;

    let arguments = Arguments::try_from(Command {
      from: PathBuf::from("source_dir"),
      format: Format::Json,
      listing: FileOrStdin::from_str(&listing_path.to_string_lossy())?,
      allow_fail: true,
    })?;

    assert!(matches!(arguments.listing, DirectoryListing::Flat));
    assert!(arguments.allow_fail);
    Ok(())
  }
}
