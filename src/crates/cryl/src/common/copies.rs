//! Keeping track of copies of files the state keeps track of, which the steps
//! that write files into the working directory from somewhere else share

use std::path::{Path, PathBuf};

use crate::common::{
  Context, CrylResult, State, StateFile, key_of, relative_inside,
};

/// A file a step wrote, and the file it is a copy of
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
  /// Where the copy came from. For a step that makes files out of a file, like
  /// `sops` out of an encrypted one, it is that file.
  pub from: PathBuf,
  /// Where the copy is
  pub to: PathBuf,
}

/// Write down the copies of files the state keeps track of that are in the
/// working directory, as parts of the files they are copies of, so that what
/// is made from a copy follows the original. The state is `state`, or else the
/// one of the run, and without either nothing is written down.
///
/// This runs after the files are written, so that a copy of the state file
/// itself is the state that is written to. Copies outside the working
/// directory, copies of files the state does not know and the state file
/// itself, which keeps no track of itself, are left alone.
pub fn keep_track<C: Context>(
  context: &C,
  state: Option<&StateFile>,
  working_directory: &Path,
  copies: &[Copied],
) -> CrylResult<()> {
  let Some(file) = state.or(context.default_state()) else {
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
  let state_file = working_directory.join(file.path());
  for copied in copies {
    if !inside(&copied.to) || copied.to == state_file {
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
