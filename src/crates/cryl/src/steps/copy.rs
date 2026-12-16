//! The `copy` step: copy listed files into or out of the working directory

use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::{Access, Direction};
use crate::common::{
  CrylError, CrylResult, DirectoryListing, Format, deserialize, relative_inside,
};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;

/// Copy listed files between the working directory and another directory,
/// overwriting files that exist on the side they go to.
///
/// The listing is read on the side the files come from: `path` on import,
/// the working directory on export. Its keys are the paths the files get on
/// the other side, so a map listing renames them. A single file copy inside
/// the working directory is an import from `.` with a one entry map.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "CopyArguments")]
pub struct Arguments {
  /// Whether files come into the working directory or go out of it
  pub direction: Direction,
  /// The directory on the other side
  pub path: PathBuf,
  /// Files to copy, read deeply on the side they come from
  pub listing: DirectoryListing,
  /// Succeed without copying when the directory or a listed file is missing
  #[serde(default)]
  pub allow_fail: bool,
}

/// Copy listed files between the working directory and another directory,
/// overwriting files that exist on the side they go to. The listing is read
/// from a file or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Whether files come into the working directory or go out of it
  pub direction: Direction,
  /// The directory on the other side
  pub path: PathBuf,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files to copy, `-` for stdin
  pub listing: FileOrStdin,
  /// Succeed without copying when the directory or a listed file is missing
  #[arg(long)]
  pub allow_fail: bool,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      direction: command.direction,
      path: command.path,
      listing: deserialize(&command.listing.contents()?, command.format)?,
      allow_fail: command.allow_fail,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Copy {
  arguments: Arguments,
}

impl Step for Copy {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      direction,
      path,
      listing,
      allow_fail,
    } = &self.arguments;

    let working_directory = PathBuf::from(".");
    let (source, destination) = match direction {
      Direction::Import => (path, &working_directory),
      Direction::Export => (&working_directory, path),
    };

    if !source.is_dir() {
      if *allow_fail {
        return Ok(());
      }
      return Err(CrylError::Validation(format!(
        "Directory to copy from not found: {source:?}"
      )));
    }

    for (key, content) in context.list(source, listing, *allow_fail, "/")? {
      let relative = relative_inside(Path::new(&key))?;
      context.write(
        &destination.join(relative),
        &content,
        Access::Private,
        Renewal::Replace,
      )?;
    }

    Ok(())
  }

  fn exports(&self) -> bool {
    self.arguments.direction == Direction::Export
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::TempCurrentDir;
  use crate::context::DiskContext;
  use serial_test::serial;
  use std::collections::HashMap;
  use std::str::FromStr;

  fn map(entries: &[(&str, &str)]) -> DirectoryListing {
    DirectoryListing::Map(
      entries
        .iter()
        .map(|(to, from)| (to.to_string(), PathBuf::from(from)))
        .collect::<HashMap<_, _>>(),
    )
  }

  fn copy(
    direction: Direction,
    path: &Path,
    listing: DirectoryListing,
  ) -> CrylResult<()> {
    Copy::new(Arguments {
      direction,
      path: path.to_path_buf(),
      listing,
      allow_fail: false,
    })
    .run(&DiskContext::default())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_import() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let source = temp.path().join("source");
    std::fs::create_dir_all(source.join("subdir"))?;
    std::fs::write(source.join("subdir/source.txt"), "test content")?;

    let listing = map(&[("sub/output.txt", "subdir/source.txt")]);
    copy(Direction::Import, &source, listing)?;

    let output = temp.path().join("sub/output.txt");
    assert_eq!(std::fs::read_to_string(output)?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_export() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let destination = temp.path().join("destination");
    std::fs::create_dir_all("subdir")?;
    std::fs::write("subdir/source.txt", "test content")?;

    let listing = map(&[("sub/output.txt", "subdir/source.txt")]);
    copy(Direction::Export, &destination, listing)?;

    let output = destination.join("sub/output.txt");
    assert_eq!(std::fs::read_to_string(output)?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_export_deep() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let destination = temp.path().join("destination");
    std::fs::create_dir_all("work/subdir")?;
    std::fs::write("work/subdir/file.txt", "deep")?;
    std::env::set_current_dir("work")?;

    copy(Direction::Export, &destination, DirectoryListing::Deep)?;

    let output = destination.join("subdir/file.txt");
    assert_eq!(std::fs::read_to_string(output)?, "deep");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_one_file_inside_working_directory() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("from.txt", "test content")?;

    let listing = map(&[("to.txt", "from.txt")]);
    copy(Direction::Import, Path::new("."), listing)?;

    assert_eq!(std::fs::read_to_string("to.txt")?, "test content");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_overwrites() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("from.txt", "new")?;
    std::fs::write("to.txt", "old")?;

    let listing = map(&[("to.txt", "from.txt")]);
    copy(Direction::Import, Path::new("."), listing)?;

    assert_eq!(std::fs::read_to_string("to.txt")?, "new");
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_missing_directory() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let missing = temp.path().join("missing");
    let listing = map(&[("out.txt", "source.txt")]);

    let result = copy(Direction::Import, &missing, listing.clone());
    assert!(result.is_err());

    Copy::new(Arguments {
      direction: Direction::Import,
      path: missing,
      listing,
      allow_fail: true,
    })
    .run(&DiskContext::default())?;
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_missing_file() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    let listing = map(&[("out.txt", "missing.txt")]);

    let result = copy(Direction::Import, Path::new("."), listing);
    assert!(result.is_err());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_refuses_keys_leaving_the_destination() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let destination = temp.path().join("destination");
    std::fs::write("source.txt", "test content")?;

    let listing = map(&[("../escaped.txt", "source.txt")]);
    let result = copy(Direction::Export, &destination, listing);

    assert!(matches!(result, Err(CrylError::Validation(_))));
    assert!(!temp.path().join("escaped.txt").exists());
    Ok(())
  }

  #[test]
  fn test_copy_exports_only_on_export() {
    let step = |direction| {
      Copy::new(Arguments {
        direction,
        path: PathBuf::from("other"),
        listing: DirectoryListing::Flat,
        allow_fail: false,
      })
    };
    assert!(!step(Direction::Import).exports());
    assert!(step(Direction::Export).exports());
  }

  #[test]
  #[serial(working_directory)]
  fn test_copy_command_reads_listing_file() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    let listing_path = temp.path().join("listing.json");
    std::fs::write(&listing_path, r#"{ "type": "flat" }"#)?;

    let arguments = Arguments::try_from(Command {
      direction: Direction::Export,
      path: PathBuf::from("destination"),
      format: Format::Json,
      listing: FileOrStdin::from_str(&listing_path.to_string_lossy())?,
      allow_fail: true,
    })?;

    assert_eq!(arguments.direction, Direction::Export);
    assert!(matches!(arguments.listing, DirectoryListing::Flat));
    assert!(arguments.allow_fail);
    Ok(())
  }
}
