//! The `copy` step: copy listed files into or out of the working directory

use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::{
  Access, Context, CrylError, CrylResult, Direction, DirectoryListing, Format,
  Renewal, State, StateFile, deserialize, key_of, relative_inside,
};
use crate::steps::Step;

/// Copy listed files between the working directory and another directory,
/// overwriting files that exist on the side they go to.
///
/// The listing is read on the side the files come from: `path` on import,
/// the working directory on export. Its keys are the paths the files get on
/// the other side, so a map listing renames them. A single file copy inside
/// the working directory is an import from `.` with a one entry map.
///
/// A copy into the working directory of a file the state keeps track of is
/// kept track of as part of that file, so what is made from the copy follows
/// the original. Copies of other files, like imports, are not.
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
  /// The state file copies are kept track of in, which is the `state` of
  /// the specification if it has one. Without either, copies are not kept
  /// track of.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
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
  /// Path of the state file copies are kept track of in
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<Format>,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      direction: command.direction,
      path: command.path,
      listing: deserialize(&command.listing.contents()?, command.format)?,
      allow_fail: command.allow_fail,
      state: command
        .state
        .map(|path| StateFile::new(path, command.state_format)),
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
      ..
    } = &self.arguments;

    let working_directory = context.current_directory()?;
    let other_side = working_directory.join(path);
    let (source, destination) = match direction {
      Direction::Import => (&other_side, &working_directory),
      Direction::Export => (&working_directory, &other_side),
    };

    if !context.is_dir(source) {
      if *allow_fail {
        return Ok(());
      }
      return Err(CrylError::Validation(format!(
        "Directory to copy from not found: {source:?}"
      )));
    }

    let mut copies = Vec::new();
    for (listed, content) in context.list_in(source, listing, *allow_fail)? {
      let to = destination.join(listed.name.to_path()?);
      context.write(&to, &content, Access::Private, Renewal::Replace)?;
      copies.push(Copied {
        from: source.join(&listed.path),
        to,
      });
    }

    self.keep_track(context, &working_directory, &copies)
  }

  fn exports(&self) -> bool {
    self.arguments.direction == Direction::Export
  }
}

/// A file a copy wrote, and the file it copied
struct Copied {
  from: PathBuf,
  to: PathBuf,
}

impl Copy {
  /// Write down the copies of files the state keeps track of that went into
  /// the working directory, after the copy, so that a copy of the state file
  /// itself is the state that is written to
  fn keep_track<C: Context>(
    &self,
    context: &C,
    working_directory: &Path,
    copies: &[Copied],
  ) -> CrylResult<()> {
    let file = self.arguments.state.as_ref().or(context.default_state());
    let Some(file) = file else {
      return Ok(());
    };
    let mut state = State::load(context, file)?;
    let key = |path: &Path| key_of(working_directory, file.path(), path);
    let mut changed = false;
    let inside = |path: &Path| {
      path
        .strip_prefix(working_directory)
        .is_ok_and(|relative| relative_inside(relative).is_ok())
    };
    for copied in copies {
      if !inside(&copied.to) {
        continue;
      }
      let from = key(&copied.from);
      if state.entry(&from).is_some() {
        changed |= state.record_copy(&key(&copied.to), &from);
      }
    }
    if changed {
      state.store(context, file)?;
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::TempCurrentDir;
  use serial_test::serial;

  use std::str::FromStr;

  fn map(entries: &[(&str, &str)]) -> DirectoryListing {
    DirectoryListing::Map(
      entries
        .iter()
        .map(|(to, from)| (to.to_string(), PathBuf::from(from)))
        .collect(),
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
      state: None,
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
  fn test_copies_of_tracked_files_are_kept_track_of() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    std::fs::create_dir("work")?;
    std::env::set_current_dir("work")?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    let context = DiskContext::default().with_state(Some(file.clone()));
    let mut state = State::default();
    state.record("key", &[], &[], None, jiff::Timestamp::now())?;
    state.store(&context, &file)?;
    std::fs::write("key", "secret")?;
    std::fs::write("imported", "not kept track of")?;
    let outside = temp.path().join("outside");
    let copy = |direction, path: &Path, listing| {
      Copy::new(Arguments {
        direction,
        path: path.to_path_buf(),
        listing,
        allow_fail: false,
        state: None,
      })
      .run(&context)
    };

    let listing = map(&[("copy", "key"), ("other", "imported")]);
    copy(Direction::Import, Path::new("."), listing.clone())?;
    copy(Direction::Import, Path::new("."), listing)?;
    copy(Direction::Export, &outside, map(&[("exported", "key")]))?;
    copy(
      Direction::Export,
      Path::new("sub"),
      map(&[("inner", "key")]),
    )?;

    let state = State::load(&context, &file)?;
    let copied = state.entry("copy");
    assert_eq!(copied.map(|entry| entry.version), Some(1));
    assert_eq!(state.owner("copy"), "key");
    assert_eq!(state.owner("sub/inner"), "key");
    assert!(state.entry("other").is_none());
    assert!(state.entry("../outside/exported").is_none());
    assert_eq!(std::fs::read_to_string(outside.join("exported"))?, "secret");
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
      state: None,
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
        state: None,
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
      state: None,
      state_format: None,
    })?;

    assert_eq!(arguments.direction, Direction::Export);
    assert!(matches!(arguments.listing, DirectoryListing::Flat));
    assert!(arguments.allow_fail);
    Ok(())
  }
}
